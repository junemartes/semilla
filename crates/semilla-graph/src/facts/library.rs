//! The library items that the project uses, and the names in their text.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use anyhow::{Context, Result};

use super::hover::Hover;
use super::items::{ItemNumber, Syntax};
use super::sources::{Questions, Target, Word};
use super::text::on_all_cores;
use super::tool::Tool;
use super::{Home, Library, LibraryFile, Local, Meaning, Place, Symbol};

/// The reader of the library items.
pub(super) struct Reader<'a, T> {
    questions: Questions<'a, T>,
    /// The symbols of the facts. The reader adds the symbols that only a library uses.
    symbols: &'a mut Vec<Symbol>,
    /// The symbol of each definition.
    by_place: HashMap<Place, u32>,
    syntax: HashMap<String, Syntax>,
    /// The variables of the library functions, by their definition. The numbers count from 0.
    variables: HashMap<Place, u32>,
    library: Library,
}

/// True for a file that is not in the tree.
pub(super) fn is_library(path: &str) -> bool {
    Path::new(path).is_absolute()
}

impl Place {
    pub(super) fn in_library(&self) -> bool {
        is_library(&self.path)
    }
}

impl Symbol {
    /// Adds the signature of a hover text to a symbol with no signature.
    pub(super) fn add_signature<T: Tool>(&mut self, hover: Option<&Hover>) {
        if self.signature.is_empty() {
            self.signature = hover.map_or_default(|hover| T::signature(hover, self.name()));
        }
    }

    /// Replaces the signature and the documentation with the ones of a better hover text.
    pub(super) fn add_texts<T: Tool>(&mut self, hover: &Hover) {
        self.docs = T::documentation(hover).map(str::to_string).or(self.docs.take());
        let signature = T::signature(hover, self.name());
        if !signature.is_empty() {
            self.signature = signature;
        }
    }

    /// Changes the place of a definition.
    pub(super) fn move_to(&mut self, to: &Place) {
        if let Home::At { place, .. } = &mut self.home {
            place.clone_from(to);
        }
    }

    /// The name of a symbol with a definition outside the index.
    fn name(&self) -> &str {
        match &self.home {
            Home::At { name, .. } | Home::Nowhere { name } => name,
            Home::Index => "",
        }
    }

    /// The place of the definition outside the index.
    pub(super) fn place(&self) -> Option<&Place> {
        match &self.home {
            Home::At { place, .. } => Some(place),
            Home::Index | Home::Nowhere { .. } => None,
        }
    }
}

impl<'a, T: Tool> Reader<'a, T> {
    /// `by_place` has the symbol of each library definition that the project uses. `syntax` has
    /// the library files that the collector read before.
    pub(super) fn new(
        questions: Questions<'a, T>,
        symbols: &'a mut Vec<Symbol>,
        by_place: HashMap<Place, u32>,
        syntax: HashMap<String, Syntax>,
    ) -> Reader<'a, T> {
        Reader {
            questions,
            symbols,
            by_place,
            syntax,
            variables: HashMap::new(),
            library: Library::default(),
        }
    }

    /// Reads the items at the definitions of all symbols and at the `types` of the variables.
    /// The names in the text of an item get a symbol, and a new symbol gets its own item.
    pub(super) fn read(mut self, types: BTreeSet<Place>) -> Result<Library> {
        let mut places = types;
        places.retain(Place::in_library);
        places.extend(self.homes());
        self.parse(places.iter().map(|place| place.path.as_str()))?;
        let words = self.words(&places)?;
        let targets = self.questions.definitions(words.iter().map(|word| &word.place))?;
        let files = targets.iter().flatten().map(|target| target.place.path.as_str());
        self.parse(files.filter(|path| is_library(path)))?;
        words.iter().zip(&targets).try_for_each(|(word, targets)| self.add_name(word, targets))?;
        self.add_variables()?;
        self.add_signatures()?;
        places.extend(self.homes());
        self.add_items(&places)?;
        Ok(self.library)
    }

    /// The definitions of the symbols in the libraries.
    fn homes(&self) -> Vec<Place> {
        let homes = self.symbols.iter().filter_map(Symbol::place);
        homes.filter(|place| place.in_library()).cloned().collect()
    }

    /// Reads the syntax of each file that has none.
    fn parse<'p>(&mut self, paths: impl Iterator<Item = &'p str>) -> Result<()> {
        let new: BTreeSet<&str> = paths.filter(|path| !self.syntax.contains_key(*path)).collect();
        let new: Vec<&str> = new.into_iter().collect();
        let sources = &self.questions.sources;
        let read = on_all_cores(&new, |path| Syntax::read(&sources.file(path)));
        new.iter().zip(read).try_for_each(|(path, syntax)| {
            self.syntax.insert((*path).to_string(), syntax?);
            Ok(())
        })
    }

    /// The syntax of a file that [`Reader::parse`] read.
    fn syntax(&self, path: &str) -> Result<&Syntax> {
        self.syntax.get(path).with_context(|| format!("the library file {path} has no syntax"))
    }

    /// The identifiers in the innermost item of each place, in the order of the text.
    fn words(&self, places: &BTreeSet<Place>) -> Result<Vec<Word>> {
        let mut items: BTreeSet<(&str, ItemNumber)> = BTreeSet::new();
        places.iter().try_for_each(|place| {
            let item = self.syntax(&place.path)?.around(place);
            items.extend(item.map(|item| (place.path.as_str(), item)));
            anyhow::Ok(())
        })?;
        let words = items.into_iter().flat_map(|(path, item)| {
            let syntax = &self.syntax[path];
            syntax.words(item).map(move |range| Word::of(path, &syntax.text, range))
        });
        // An item and an item in it have the same words.
        Ok(words.collect::<BTreeSet<Word>>().into_iter().collect())
    }

    /// Adds one name to its file. The name of a definition that is not a variable is not in the
    /// list: the item itself has it.
    fn add_name(&mut self, word: &Word, targets: &[Target]) -> Result<()> {
        let Some(target) = word.definition(targets) else {
            return Ok(());
        };
        let definition = target.place == word.place;
        let meaning = if self.is_variable(word, &target.place)? {
            let next = u32::try_from(self.variables.len()).context("the libraries have too many variables")?;
            Meaning::Local(*self.variables.entry(target.place.clone()).or_insert(next))
        } else {
            Meaning::Item(self.symbol(target)?)
        };
        if definition && matches!(meaning, Meaning::Item(_)) {
            return Ok(());
        }
        let file = self.library.files.entry(word.place.path.clone()).or_default();
        file.names.names.push(word.to_name(meaning, definition));
        Ok(())
    }

    /// True when a definition is a variable or a parameter of the function that has the word.
    fn is_variable(&self, word: &Word, place: &Place) -> Result<bool> {
        let syntax = self.syntax(&word.place.path)?;
        let function = syntax.around(&word.place).filter(|item| syntax.is_function(*item));
        Ok(function.is_some_and(|item| {
            let same = place.path == word.place.path && syntax.around(place) == Some(item);
            same && !syntax.is_name_of(place, item) && syntax.suffix(place) == "."
        }))
    }

    /// The symbol of a definition. A definition that the project does not use gets a new symbol
    /// with the place in its text.
    fn symbol(&mut self, target: &Target) -> Result<u32> {
        let Target { place, name, .. } = target;
        if let Some(symbol) = self.by_place.get(place) {
            return Ok(*symbol);
        }
        let suffix = if place.in_library() {
            self.syntax(&place.path)?.suffix(place)
        } else {
            "."
        };
        let number = u32::try_from(self.symbols.len()).context("the libraries have too many symbols")?;
        self.symbols.push(Symbol {
            id: format!("library {}/{}/{} {name}{suffix}", place.path, place.line, place.column),
            home: Home::At {
                place: place.clone(),
                name: name.clone(),
            },
            ..Symbol::default()
        });
        self.by_place.insert(place.clone(), number);
        Ok(number)
    }

    /// Adds the type of each variable.
    fn add_variables(&mut self) -> Result<()> {
        let variables: Vec<(Place, u32)> = self.variables.drain().collect();
        let hovers = self.questions.hovers(variables.iter().map(|(place, _)| place))?;
        variables.into_iter().zip(hovers).for_each(|((place, number), hover)| {
            let name = self.syntax[&place.path].word(&place);
            let text = hover.as_ref().map_or_default(|hover| T::signature(hover, name));
            let file = self.library.files.entry(place.path).or_default();
            file.names.locals.insert(number, Local { text, types: Vec::new() });
        });
        Ok(())
    }

    /// Adds the signature of each symbol that has a place and no signature.
    fn add_signatures(&mut self) -> Result<()> {
        let empty = self
            .symbols
            .iter_mut()
            .filter(|symbol| symbol.signature.is_empty() && symbol.place().is_some());
        let mut empty: Vec<&mut Symbol> = empty.collect();
        let hovers = self.questions.hovers(empty.iter().filter_map(|symbol| symbol.place()))?;
        empty
            .iter_mut()
            .zip(hovers)
            .for_each(|(symbol, hover)| symbol.add_signature::<T>(hover.as_ref()));
        Ok(())
    }

    /// Adds the innermost item of each place, and the type or the trait of each function. Each
    /// file with an item or with a name gets its text.
    fn add_items(&mut self, places: &BTreeSet<Place>) -> Result<()> {
        let mut items: BTreeSet<(&str, ItemNumber)> = BTreeSet::new();
        places.iter().try_for_each(|place| {
            let syntax = self.syntax(&place.path)?;
            let all = std::iter::successors(syntax.around(place), |item| syntax.owner(*item));
            all.take_while(|item| items.insert((&place.path, *item))).for_each(drop);
            anyhow::Ok(())
        })?;
        let read = items.iter().map(|(path, item)| self.syntax[*path].library_item(path, *item));
        self.library.items = read.collect::<Result<_>>()?;
        for (path, _) in &items {
            self.library.files.entry((*path).to_string()).or_default();
        }
        self.library.files.iter_mut().for_each(|(path, file): (&String, &mut LibraryFile)| {
            file.text.clone_from(&self.syntax[path].text.text);
        });
        Ok(())
    }
}
