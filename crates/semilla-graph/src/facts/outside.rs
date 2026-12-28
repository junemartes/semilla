//! The symbols that the project uses and that the index does not define.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::num::NonZeroUsize;

use anyhow::Result;
use semilla_syntax::rs::{Edition, SyntaxKind};

use super::scip::Index;
use super::sources::{Questions, Sources, Target};
use super::text::in_name;
use super::tool::Tool;
use super::{Home, Meaning, Name, Place};

/// One use of a symbol: its place, and the word there.
type Use = (Place, String);

/// The uses of one symbol, in the order of the index.
#[derive(Default)]
struct Uses(Vec<Use>);

impl Uses {
    /// The count of the uses that the collector keeps.
    const KEPT: usize = 61;
    /// The count of the uses that get a question about the definition.
    const TRIED: usize = 4;

    /// The uses of each symbol that is not in `known`, by the number of the symbol. Each list has
    /// a use. A module is not a part of the result.
    fn all(index: &Index, known: &HashSet<Meaning>, sources: &mut Sources) -> Result<BTreeMap<u32, Uses>> {
        let mut uses: BTreeMap<u32, Uses> = BTreeMap::new();
        index
            .all_names()
            .filter(|(_, name)| !known.contains(&name.meaning))
            .filter_map(|(path, name)| Some((index.outside(name)?, path, name)))
            .try_for_each(|(symbol, path, name)| uses.entry(symbol).or_default().add(path, name, sources))?;
        uses.retain(|_, uses| !uses.0.is_empty());
        Ok(uses)
    }

    /// Adds a use whose text is one word. The name of a macro can have its `!`. A keyword such as
    /// `Self` names no item of its own. A keyword of a later edition only, such as `try`, is a name
    /// in the text of an old edition.
    fn add(&mut self, path: &str, name: &Name, sources: &mut Sources) -> Result<()> {
        if self.0.len() >= Uses::KEPT {
            return Ok(());
        }
        let place = name.place(path);
        let text = sources.text(path)?.part((&place).into(), name.last).unwrap_or_default();
        let word = text.trim_matches('!');
        let keyword = SyntaxKind::from_keyword(word, Edition::Edition2015);
        if !word.is_empty() && word.chars().all(in_name) && keyword.is_none() {
            self.0.push((place, word.to_string()));
        }
        Ok(())
    }

    /// Some uses, from the full list. The definition can depend on the place: `x.into()` goes to
    /// the `from` of its own types.
    fn tries(&self) -> impl Iterator<Item = &Use> {
        let step = NonZeroUsize::new(self.0.len() / Uses::TRIED).map_or(1, NonZeroUsize::get);
        self.0.iter().step_by(step).take(Uses::TRIED)
    }
}

impl Index {
    /// The names of all files, each one with the path of its file.
    pub(super) fn all_names(&self) -> impl Iterator<Item = (&str, &Name)> {
        let names = |path: &String| self.files.get_key_value(path);
        let files = self.order.iter().filter_map(names);
        files.flat_map(|(path, file)| file.names.iter().map(move |name| (path.as_str(), name)))
    }

    /// The meanings that the index defines.
    pub(super) fn definitions(&self) -> HashSet<Meaning> {
        let names = self.all_names().filter(|(_, name)| name.definition);
        names.map(|(_, name)| name.meaning).collect()
    }

    /// The number of the symbol of a name, when the name can have a definition in a library.
    fn outside(&self, name: &Name) -> Option<u32> {
        let Meaning::Item(number) = name.meaning else {
            return None;
        };
        let symbol = &self.symbols[usize::try_from(number).ok()?];
        (!symbol.id.ends_with('/')).then_some(number)
    }
}

/// The answers about the definition of one symbol.
struct Definitions {
    /// The first definition with the name of its use.
    same: Option<Target>,
    /// The definitions with a different name.
    other: BTreeSet<Place>,
}

impl Definitions {
    /// The definitions of all tries of one symbol.
    fn of<'a>(tries: impl Iterator<Item = (&'a Use, Vec<Target>)>) -> Definitions {
        let targets = tries.flat_map(|((_, word), targets)| targets.into_iter().map(move |target| (target.name == *word, target)));
        let (same, other): (Vec<_>, Vec<_>) = targets.partition(|(same, _)| *same);
        Definitions {
            same: same.into_iter().map(|(_, target)| target).next(),
            other: other.into_iter().map(|(_, target)| target.place).collect(),
        }
    }

    /// The home of the symbol. A method that a `derive` makes has one definition with a different
    /// name: the `derive`.
    fn home(self, name: &str) -> Home {
        let name = name.to_string();
        let mut other = self.other.into_iter();
        match (self.same, other.next(), other.next()) {
            (Some(Target { place, name, .. }), _, _) => Home::At { place, name },
            (None, Some(place), None) => Home::At { place, name },
            _ => Home::Nowhere { name },
        }
    }
}

impl<T: Tool> Questions<'_, T> {
    /// Adds the definition, the signature, and the documentation of each symbol that is not in
    /// `known`. The result is the symbol of each definition with the name of its use.
    pub(super) fn add_definitions(&mut self, index: &mut Index, known: &HashSet<Meaning>) -> Result<HashMap<Place, u32>> {
        let uses = Uses::all(index, known, &mut self.sources)?;
        let mut targets = self.definitions(uses.values().flat_map(Uses::tries).map(|(place, _)| place))?.into_iter();
        let hovers = self.hovers(uses.values().map(|uses| &uses.0[0].0))?;
        let mut by_place = HashMap::new();
        uses.iter().zip(hovers).for_each(|((number, uses), hover)| {
            let found = Definitions::of(uses.tries().zip(targets.by_ref()));
            if let Some(target) = &found.same {
                by_place.entry(target.place.clone()).or_insert(*number);
            }
            let symbol = &mut index.symbols[*number as usize];
            symbol.home = found.home(&uses.0[0].1);
            symbol.docs = hover.as_ref().and_then(T::documentation).map(str::to_string);
            symbol.add_signature::<T>(hover.as_ref());
        });
        Ok(by_place)
    }
}
