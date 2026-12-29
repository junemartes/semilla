//! The files that a slow server gets questions about.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Result;

use super::super::outline::Defined;
use super::super::sources::{Sources, Word};
use super::super::{FileNames, Meaning, Name, Place};
use super::Asked;

impl Asked {
    /// The files of `files` that have at most the words that are left. The first ones are the files
    /// in `changed`. Then come the files that can use a name of a changed file, and then the others.
    /// The first file that has too many words is the end.
    pub(in super::super) fn choose(&mut self, sources: &Sources, mut files: Vec<String>, changed: &BTreeSet<String>) -> Result<Vec<String>> {
        let count = files.len();
        if self.left < usize::MAX {
            self.read(sources, files.iter().map(String::as_str))?;
            let names: HashSet<&str> = changed.iter().flat_map(|path| self.items(path)).collect();
            files.sort_by_cached_key(|path| (!changed.contains(path), !self.uses(path, &names)));
            let sizes = files.iter().map(|path| self.outlines[path].syntax.all_words().len());
            let left = sizes.map_while(|size| {
                self.left = self.left.checked_sub(size)?;
                Some(())
            });
            files.truncate(left.count());
        }
        self.gaps.files += count - files.len();
        Ok(files)
    }

    /// The names of the items that a file defines. A file of a different project has none.
    fn items(&self, path: &str) -> impl Iterator<Item = &str> {
        let outline = self.outlines.get(path).into_iter();
        outline.flat_map(|outline| {
            let words = outline.syntax.all_words().iter();
            let items = words.filter(|word| matches!(outline.defined(word.start().into()), Some(Defined::Item(_))));
            items.map(|word| &outline.syntax.text.text[*word])
        })
    }

    fn uses(&self, path: &str, names: &HashSet<&str>) -> bool {
        let syntax = &self.outlines[path].syntax;
        syntax.all_words().iter().any(|word| names.contains(&syntax.text.text[*word]))
    }

    /// Adds the definition of each symbol in a file with no question. A word of an other file leads
    /// to it.
    pub(super) fn add_skipped(&mut self) {
        let places = self.index.symbols.iter().filter_map(|symbol| symbol.place());
        let skipped = places.filter(|place| !place.in_library() && !self.index.files.contains_key(&place.path));
        let skipped: BTreeSet<&Place> = skipped.collect();
        let mut files = skipped
            .into_iter()
            .fold(BTreeMap::new(), |mut files: BTreeMap<String, FileNames>, place| {
                files.entry(place.path.clone()).or_default().names.push(self.definition(place));
                files
            });
        self.index.order.extend(files.keys().cloned());
        self.index.files.append(&mut files);
    }

    /// The name at the definition of a symbol.
    fn definition(&self, place: &Place) -> Name {
        let syntax = &self.outlines[&place.path].syntax;
        let at = syntax.offset(place).unwrap_or_default();
        let word = syntax
            .all_words()
            .iter()
            .find(|word| word.contains(at.into()))
            .copied()
            .unwrap_or_default();
        Word::of(&place.path, &syntax.text, word).to_name(Meaning::Item(self.by_place[place]), true)
    }
}
