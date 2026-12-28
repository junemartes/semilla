//! The names in the old tree.
//!
//! A removed line follows the same rules as an added line, so its names need the same symbols. The
//! index of the old tree gives them: the symbol text of an item does not depend on its line. The
//! facts keep only the files that have a removed line.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Result;

use super::scip::Index;
use super::sources::Questions;
use super::tool::Tool;
use super::{FileNames, Home, Meaning, Place, Symbol};

/// The part of the facts that the old tree gives.
#[derive(Default)]
pub(super) struct OldNames {
    pub(super) files: BTreeMap<String, FileNames>,
    /// The symbol of each library definition that only the old tree uses.
    pub(super) by_place: HashMap<Place, u32>,
}

impl Index {
    /// Adds the names of `files` in the index of the old tree, and the symbols that this index does
    /// not have. `questions` asks about the old tree.
    pub(super) fn add_old<T: Tool>(&mut self, mut old: Index, files: &[String], mut questions: Questions<'_, T>) -> Result<OldNames> {
        old.files.retain(|path, _| files.contains(path));
        let known = old.common(self);
        let places = questions.add_definitions(&mut old, &known)?;
        self.merge(old, places)
    }

    /// Adds the names of the index `old`, whose symbols all have their definition. `places` has
    /// the symbol of each definition.
    pub(super) fn merge(&mut self, mut old: Index, places: HashMap<Place, u32>) -> Result<OldNames> {
        let numbers = self.add_symbols(&old)?;
        let places = places.into_iter().filter(|(place, _)| place.in_library());
        let by_place = places.map(|(place, number)| (place, numbers[&number])).collect();
        let names = old.files.values_mut().flat_map(|file| &mut file.names);
        names.for_each(|name| {
            if let Meaning::Item(number) = &mut name.meaning {
                *number = numbers[number];
            }
        });
        Ok(OldNames { files: old.files, by_place })
    }

    /// The meanings of the symbols that `other` has too.
    fn common(&self, other: &Index) -> HashSet<Meaning> {
        let symbols = (0..).zip(&self.symbols).filter(|(_, symbol)| other.has(&symbol.id));
        symbols.map(|(number, _)| Meaning::Item(number)).collect()
    }

    /// Adds each symbol that the names of `old` use. The result is the number here of each number
    /// in `old`.
    fn add_symbols(&mut self, old: &Index) -> Result<HashMap<u32, u32>> {
        let used = old.all_names().filter_map(|(_, name)| match name.meaning {
            Meaning::Item(number) => Some(number),
            Meaning::Local(_) => None,
        });
        let used: BTreeSet<u32> = used.collect();
        let add = |number: u32| {
            let symbol = &old.symbols[number as usize];
            Ok((number, self.number(&symbol.id, |_| symbol.with_no_old_place())?))
        };
        used.into_iter().map(add).collect()
    }
}

impl Symbol {
    /// The symbol for the facts. They have no text of the old tree, so a place there is no home.
    fn with_no_old_place(&self) -> Symbol {
        let mut symbol = self.clone();
        if symbol.place().is_some_and(|place| !place.in_library()) {
            symbol.leave();
        }
        symbol
    }

    /// Takes the place of the definition away, and keeps the name there.
    pub(super) fn leave(&mut self) {
        if let Home::At { name, .. } = &mut self.home {
            self.home = Home::Nowhere { name: std::mem::take(name) };
        }
    }
}
