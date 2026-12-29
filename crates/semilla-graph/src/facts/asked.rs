//! The index of files whose server writes none: the collector asks the server about each name.
//!
//! The syntax tree tells which words define something. The server gives the definition of each
//! other word, and the syntax tree at that place tells what it is. The result has the form of the
//! index of rust-analyzer.

mod choice;
mod guesses;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result};

use super::hover::Hover;
use super::items::Syntax;
use super::library::is_library;
use super::old::OldNames;
use super::outline::{Defined, Outline};
use super::scip::Index;
use super::sources::{Questions, Shared, Sources, Target, Uri, Word};
use super::text::on_all_cores;
use super::tool::Tool;
use super::{FileNames, Home, Local, Meaning, Place, Symbol};

/// What the server did not say.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Gaps {
    /// True when an import leads to no file: the server does not have its package.
    pub(super) unknown_import: bool,
    /// The count of the files with no question.
    pub(super) files: usize,
}

/// The answers so far.
#[derive(Default)]
pub(super) struct Asked {
    pub(super) index: Index,
    /// The symbol of each definition.
    by_place: HashMap<Place, u32>,
    /// Each file that has a word or a definition.
    outlines: HashMap<String, Outline>,
    /// The place with the text about each symbol that has no signature so far.
    texts: BTreeMap<u32, Place>,
    /// The kind of the name that gave the text about each shared symbol.
    origins: HashMap<u32, Origin>,
    /// The definitions of each symbol that has a declaration in a different place.
    bodies: BTreeMap<u32, BTreeSet<Place>>,
    pub(super) gaps: Gaps,
    /// The library files that only the server has, with their address.
    pub(super) addresses: HashMap<String, Uri>,
    /// The count of the words that the server can still get a question about.
    left: usize,
}

/// One word of a file.
struct Asking {
    word: Word,
    /// The definition that the syntax tree gives it.
    defined: Option<Defined>,
    /// The definitions that the server gives it.
    targets: Vec<Target>,
}

/// A name whose text tells about a shared symbol. A later variant has a better text: the text at a
/// use can have the types of that use, and the text at a declaration can have no parameter names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    Use,
    Declaration,
    Body,
}

impl Origin {
    /// The kind of the name at `name`, for a symbol with these places. A definition with no
    /// declaration counts as a declaration.
    fn of(name: &Place, definition: &Place, declaration: &Place) -> Origin {
        if name == declaration {
            Origin::Declaration
        } else if name == definition {
            Origin::Body
        } else {
            Origin::Use
        }
    }
}

/// The imports that give a name to a whole file, by the file of the import, the name, and the file
/// that it leads to. For a use of such a name, the server gives only the last one.
struct Modules<'w>(HashMap<[&'w str; 3], u32>);

impl Asking {
    /// True when the server has to tell the meaning. The syntax tree knows the symbol of a definition
    /// only in a language where each item has one place.
    fn is_open<T: Tool>(&self) -> bool {
        T::SYMBOLS.is_some() || !matches!(self.defined, Some(Defined::Item(_) | Defined::Variable))
    }

    /// True for an import whose answer leads to no other place than the import.
    fn is_unknown_import(&self) -> bool {
        self.is_import() && self.targets.iter().all(|target| target.place == self.word.place)
    }

    fn is_import(&self) -> bool {
        matches!(self.defined, Some(Defined::Import(_)))
    }

    /// The keys of the word in [`Modules`].
    fn modules(&self) -> impl Iterator<Item = [&str; 3]> {
        let files = self.targets.iter().filter(|target| target.is_file);
        files.map(|target| [&self.word.place.path, &self.word.name, &target.place.path].map(String::as_str))
    }

    /// The word as a definition of itself. A use of a field is none.
    fn own(&self) -> Option<Target> {
        let defined = self.defined.as_ref()?;
        (!matches!(defined, Defined::Field(_))).then(|| Target {
            place: self.word.place.clone(),
            name: self.word.name.clone(),
            is_file: false,
            shared: None,
        })
    }
}

/// The definition of one word.
enum Found {
    Item {
        id: String,
        target: Target,
    },
    /// The offset of the definition in the file of the word.
    Variable(u32),
}

impl Asked {
    /// No answer. The server gets questions about at most `words` words.
    pub(super) fn new(words: usize) -> Asked {
        Asked {
            left: words,
            ..Asked::default()
        }
    }

    /// Adds the names of `files`. The server has the text of each of them.
    pub(super) fn add<T: Tool>(&mut self, questions: &mut Questions<'_, T>, files: &[String]) -> Result<()> {
        self.read(&questions.sources, files.iter().map(String::as_str))?;
        let mut words: Vec<Asking> = files.iter().flat_map(|path| self.words(path)).collect();
        let open = words.iter().filter(|word| word.is_open::<T>()).map(|word| &word.word.place);
        let targets = questions.definitions(open)?;
        let open = words.iter_mut().filter(|word| word.is_open::<T>());
        open.zip(targets).for_each(|(word, targets)| word.targets = targets);
        Target::join(words.iter_mut().flat_map(|word| &mut word.targets));
        let targets = || words.iter().flat_map(|word| &word.targets);
        let declarations = targets().filter_map(|target| Some(&target.shared.as_ref()?.declaration));
        let places = targets().map(|target| &target.place).chain(declarations);
        self.read(&questions.sources, places.map(|place| place.path.as_str()))?;
        if T::GUESSES {
            self.drop_guesses(questions, &mut words)?;
        }

        let modules = self.modules(&words);
        let mut names: BTreeMap<String, FileNames> = BTreeMap::new();
        words.iter().try_for_each(|asking| {
            let file = names.entry(asking.word.place.path.clone()).or_default();
            self.add_name::<T>(asking, &modules, file)
        })?;
        self.add_variables(questions, &mut names)?;
        self.gaps.unknown_import |= words.iter().any(|asking| {
            let at = self.offset(&asking.word.place);
            let local = at.and_then(|at| names[&asking.word.place.path].locals.get(&at));
            asking.is_unknown_import() && local.is_some_and(|local| !T::knows_import(&local.text))
        });
        self.add_signatures(questions)?;
        questions.add_types(&mut names)?;
        self.index.order.extend(names.keys().cloned());
        self.index.files.append(&mut names);
        Ok(())
    }

    /// Reads the outline of each file that has none.
    fn read<'p>(&mut self, sources: &Sources, paths: impl Iterator<Item = &'p str>) -> Result<()> {
        let new: BTreeSet<&str> = paths.filter(|path| !self.outlines.contains_key(*path)).collect();
        let new: Vec<&str> = new.into_iter().collect();
        let read = on_all_cores(&new, |path| Outline::read(&sources.file(path)));
        new.iter().zip(read).try_for_each(|(path, outline)| {
            self.outlines.insert((*path).to_string(), outline?);
            Ok(())
        })
    }

    /// The words of a file in the order of the text.
    fn words(&self, path: &str) -> Vec<Asking> {
        let outline = &self.outlines[path];
        let words = outline.syntax.all_words().iter().map(|range| Asking {
            word: Word::of(path, &outline.syntax.text, *range),
            defined: outline.defined(range.start().into()).cloned(),
            targets: Vec::new(),
        });
        words.collect()
    }

    /// The first import of each name counts: `import a.b` and `import a.c` give one name `a`.
    fn modules<'w>(&self, words: &'w [Asking]) -> Modules<'w> {
        let imports = words.iter().rev().filter(|word| word.is_import());
        let imports = imports.filter_map(|word| Some((word, self.offset(&word.word.place)?)));
        Modules(imports.flat_map(|(word, at)| word.modules().map(move |key| (key, at))).collect())
    }

    /// Adds one word to the names of its file. The first definition with the same name comes before
    /// each other one: a name can have a definition for each of its meanings. The word itself comes
    /// last: the server knows more about an import than the text of the import.
    fn add_name<T: Tool>(&mut self, asking: &Asking, modules: &Modules<'_>, file: &mut FileNames) -> Result<()> {
        let word = &asking.word;
        let targets = asking.targets.iter().cloned();
        let (same, other): (Vec<Target>, Vec<Target>) = targets.partition(|target| target.name == word.name);
        let mut all = same.into_iter().chain(other).chain(asking.own());
        let found = all.find_map(|target| self.found::<T>(word, target));
        let module = || asking.modules().find_map(|key| modules.0.get(&key)).copied().map(Found::Variable);
        let Some(found) = found.or_else(module) else {
            return Ok(());
        };
        let (meaning, definition) = match found {
            Found::Variable(at) => (Meaning::Local(at), self.offset(&word.place) == Some(at)),
            Found::Item { id, target } => (Meaning::Item(self.symbol(&id, &target, word)?), target.place == word.place),
        };
        file.names.push(word.to_name(meaning, definition));
        Ok(())
    }

    fn offset(&self, place: &Place) -> Option<u32> {
        self.outlines[&place.path].syntax.offset(place)
    }

    /// The meaning of a definition for a word. A variable has no meaning in a different file.
    fn found<T: Tool>(&self, word: &Word, mut target: Target) -> Option<Found> {
        let whole = self.offset(&target.place).filter(|_| !target.is_file)?;
        let outline = &self.outlines[&target.place.path];
        let at = outline.name_at(whole);
        if at != whole {
            target.place = outline.syntax.text.point(at).of(&target.place.path);
            target.name = outline.syntax.word(&target.place).to_string();
        }
        let path = &target.place.path;
        let end = match (&target.shared, outline.defined(at)) {
            (None, None) => return None,
            (None, Some(Defined::Item(end) | Defined::Field(end))) => Some((path.clone(), end.as_str())),
            (Some(shared), defined) if !matches!(defined, Some(Defined::Import(_) | Defined::Alias(_))) => self.shared_text(shared, defined),
            _ => None,
        };
        match end {
            Some((key, end)) => Some(Found::Item {
                id: format!("{} {key} {end}", T::NAME),
                target,
            }),
            None => (*path == word.place.path).then_some(Found::Variable(at)),
        }
    }

    /// The two parts of the symbol text of an item that the server knows, or `None` for a variable. The
    /// syntax tree at the declaration has the full path to the item.
    fn shared_text<'s>(&'s self, shared: &'s Shared, defined: Option<&'s Defined>) -> Option<(String, &'s str)> {
        let own = match defined {
            Some(Defined::Item(end)) => Some(end),
            _ => shared.end.as_ref(),
        };
        let end = self.item(&shared.declaration).or(own.map(String::as_str))?;
        Some((shared.key(), end))
    }

    /// The end of the symbol text of the item at a place, by the syntax tree.
    fn item(&self, place: &Place) -> Option<&str> {
        match self.outlines[&place.path].defined(self.offset(place)?)? {
            Defined::Item(end) => Some(end),
            _ => None,
        }
    }

    /// The number of the symbol with a definition. `word` is a name of it.
    fn symbol(&mut self, id: &str, target: &Target, word: &Word) -> Result<u32> {
        let Target { place, name, shared, .. } = target;
        let is_new = !self.index.has(id);
        let number = self.index.number(id, |id| Symbol {
            id,
            home: Home::At {
                place: place.clone(),
                name: name.clone(),
            },
            ..Symbol::default()
        })?;
        self.by_place.entry(place.clone()).or_insert(number);
        let Some(Shared { declaration, .. }) = shared else {
            if is_new {
                self.texts.insert(number, place.clone());
            }
            return Ok(number);
        };
        if place != declaration {
            self.bodies.entry(number).or_default().insert(place.clone());
        }
        let origin = Origin::of(&word.place, place, declaration);
        if self.origins.get(&number).is_none_or(|known| *known < origin) {
            self.origins.insert(number, origin);
            self.texts.insert(number, word.place.clone());
        }
        Ok(number)
    }

    /// Gives each symbol the place of its definition. A name at a declaration is then a use.
    pub(super) fn settle(&mut self) {
        let first = self.bodies.iter().filter_map(|(number, places)| Some((number, places.first()?)));
        first.for_each(|(number, place)| self.index.symbols[*number as usize].move_to(place));
        let files = self.index.files.iter_mut();
        let names = files.flat_map(|(path, file)| file.names.iter_mut().map(move |name| (path, name)));
        let moved = names.filter_map(|(path, name)| match name.meaning {
            Meaning::Item(number) => Some((self.bodies.get(&number)?, path, name)),
            Meaning::Local(_) => None,
        });
        moved.for_each(|(places, path, name)| name.definition = places.contains(&name.place(path)));
    }

    /// Adds the text of each variable of `files`.
    fn add_variables<T: Tool>(&self, questions: &mut Questions<'_, T>, files: &mut BTreeMap<String, FileNames>) -> Result<()> {
        let variables: Vec<(Place, u32)> = files
            .iter()
            .flat_map(|(path, file)| file.names.iter().filter(|name| name.definition).map(move |name| (path, name)))
            .filter_map(|(path, name)| match name.meaning {
                Meaning::Local(number) => Some((name.place(path), number)),
                Meaning::Item(_) => None,
            })
            .collect();
        let hovers = questions.hovers(variables.iter().map(|(place, _)| place))?;
        variables.iter().zip(hovers).try_for_each(|((place, number), hover)| {
            let text = self.variable::<T>(place, *number, hover.as_ref());
            let file = files.get_mut(&place.path).context("a variable has no file")?;
            file.locals.insert(*number, Local { text, types: Vec::new() });
            Ok(())
        })
    }

    /// The text of a variable: its type, or the import that gives it when the server knows nothing.
    fn variable<T: Tool>(&self, place: &Place, at: u32, hover: Option<&Hover>) -> String {
        let outline = &self.outlines[&place.path];
        let text = hover.map_or_default(|hover| T::signature(hover, outline.syntax.word(place)));
        match outline.defined(at) {
            Some(Defined::Import(import) | Defined::Alias(import)) if text.is_empty() => import.clone(),
            _ => text,
        }
    }

    /// Adds the signature and the documentation of each symbol with a place in `texts`. A later text
    /// replaces an earlier one.
    fn add_signatures<T: Tool>(&mut self, questions: &mut Questions<'_, T>) -> Result<()> {
        let texts = std::mem::take(&mut self.texts);
        let hovers = questions.hovers(texts.values())?;
        let texts = texts.keys().zip(hovers).filter_map(|(number, hover)| Some((number, hover?)));
        texts.for_each(|(number, hover)| self.index.symbols[*number as usize].add_texts::<T>(&hover));
        Ok(())
    }

    /// The result for the new tree. The index has the definition of each symbol that is not in a
    /// library.
    pub(super) fn into_new(mut self) -> NewNames {
        self.add_skipped();
        let own = self
            .index
            .symbols
            .iter_mut()
            .filter(|symbol| symbol.place().is_some_and(|place| !place.in_library()));
        own.for_each(|symbol| symbol.home = Home::Index);
        let library = self.outlines.into_iter().filter(|(path, _)| is_library(path));
        NewNames {
            index: self.index,
            by_place: self.by_place.into_iter().filter(|(place, _)| place.in_library()).collect(),
            syntax: library.map(|(path, outline)| (path, outline.syntax)).collect(),
            addresses: self.addresses,
        }
    }

    /// Forgets the place of each definition in a file that `is_gone` accepts.
    pub(super) fn leave(&mut self, is_gone: impl Fn(&str) -> bool) {
        let symbols = self.index.symbols.iter_mut();
        symbols
            .filter(|symbol| symbol.place().is_some_and(|place| is_gone(&place.path)))
            .for_each(Symbol::leave);
        self.by_place.retain(|place, _| !is_gone(&place.path));
    }

    /// Adds the names of the old tree to the index of the new tree.
    pub(super) fn merge_into(self, index: &mut Index) -> Result<OldNames> {
        index.merge(self.index, self.by_place)
    }
}

/// The names of the new tree.
pub(super) struct NewNames {
    pub(super) index: Index,
    /// The symbol of each definition in a library.
    pub(super) by_place: HashMap<Place, u32>,
    /// The library files that a name leads to.
    pub(super) syntax: HashMap<String, Syntax>,
    pub(super) addresses: HashMap<String, Uri>,
}
