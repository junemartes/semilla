//! [R145-1] The name map of the definitions of a step with a tree intent file (design 145). The
//! pairs of the checked mapping say which old definition and which new definition are one
//! definition, for each kind of item (a type, a trait, a field, a variant, a constant, a static, a
//! module, a function):
//!
//! - the pair of a definition on one side is the smallest pair whose place on that side holds the
//!   name of the definition (the record of the compiler gives the place of the name);
//! - the old definitions and the new definitions of one pair, of one crate and of one kind, are
//!   one definition when they have the same path; of the others, a definition pairs with the next
//!   one of the same name, else with the next one with no partner, in the order of their places;
//! - a definition whose path changes gives the entry `OLD → NEW` of the map.
//!
//! The compare reads each old path as its new path, also as the start of a longer path (a method
//! of a renamed type, an item of a moved module). A field is `TYPE.NAME` in a MIR text, so its
//! entry has that form. No rule reads a name from the text of the source.

use std::collections::BTreeMap;

use crate::namerec::{Def, NameIndex};
use crate::treebodies::Partners;
use crate::treejudge::PairPlaces;

/// The definitions of the two trees and the pairs of the mapping.
pub struct TreeDefs<'a> {
    pub pairs: &'a [PairPlaces],
    pub old: &'a NameIndex,
    pub new: &'a NameIndex,
}

/// The definitions of one side by their pair, their crate, and their kind, each list in the
/// order of the places of their names.
type Groups<'a> = BTreeMap<(usize, &'a str, &'a str), Vec<&'a Def>>;

/// The places of the pairs on one side, by file: the index of the pair and the byte range.
type PairBytes<'a> = BTreeMap<&'a str, Vec<(usize, (usize, usize))>>;

impl TreeDefs<'_> {
    /// The entries `OLD → NEW` of each definition whose pair gives it a new path.
    #[must_use]
    pub fn renames(&self) -> BTreeMap<String, String> {
        let (old, new) = (self.by_group(self.old, true), self.by_group(self.new, false));
        old.iter()
            .flat_map(|(key, defs)| {
                let others = new.get(key).map_or(&[][..], Vec::as_slice);
                let kept = |def: &&&Def, side: &[&Def]| side.iter().any(|other| other.path == def.path);
                let (defs, others): (Vec<&Def>, Vec<&Def>) = (
                    defs.iter().filter(|def| !kept(def, others)).copied().collect(),
                    others.iter().filter(|other| !kept(other, defs)).copied().collect(),
                );
                Partners { old: &defs, new: &others }
                    .by(|def| def.name.clone())
                    .into_iter()
                    .filter_map(|(from, to)| Some((TreeDefs::text(from), TreeDefs::text(to?))))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The path of a definition as a MIR text names it: a field is `TYPE.NAME`.
    fn text(def: &Def) -> String {
        match def.path.rsplit_once("::") {
            Some((owner, name)) if def.kind == "field" => format!("{owner}.{name}"),
            _ => def.path.clone(),
        }
    }

    /// The definitions of one side with a name in the place of a pair, by their group.
    fn by_group<'b>(&self, index: &'b NameIndex, old: bool) -> Groups<'b> {
        let places = self.places(old);
        let mut groups = Groups::new();
        index
            .defs
            .iter()
            .filter_map(|def| {
                let ident = def.ident?;
                let pair = TreeDefs::pair_at(places.get(def.file.as_deref()?)?, ident)?;
                let krate = def.path.split("::").next().unwrap_or_default();
                Some(((pair, krate, def.kind.as_str()), def))
            })
            .for_each(|(key, def)| groups.entry(key).or_default().push(def));
        for defs in groups.values_mut() {
            defs.sort_by_key(|def| (def.file.clone(), def.ident));
        }
        groups
    }

    /// The places of the pairs on one side, by file.
    fn places(&self, old: bool) -> PairBytes<'_> {
        let mut places = PairBytes::new();
        self.pairs
            .iter()
            .enumerate()
            .flat_map(|(index, pair)| pair.places.iter().zip(&pair.bytes).map(move |(place, bytes)| (index, place, *bytes)))
            .filter(|(_, place, _)| place.old == old)
            .for_each(|(index, place, bytes)| places.entry(place.file.as_str()).or_default().push((index, bytes)));
        places
    }

    /// The smallest pair whose place holds a byte range; with two of one size, the first one.
    fn pair_at(places: &[(usize, (usize, usize))], (start, end): (usize, usize)) -> Option<usize> {
        places
            .iter()
            .filter(|(_, (first, last))| *first <= start && end <= *last)
            .min_by_key(|(index, (first, last))| (last.saturating_sub(*first), *index))
            .map(|(index, _)| *index)
    }
}

#[cfg(test)]
#[path = "treedefs_tests.rs"]
mod tests;
