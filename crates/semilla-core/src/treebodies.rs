//! [R140-1] The pairs of the bodies of a step with a tree intent file (design 140). The pairs of
//! the checked mapping say which old body and which new body are one body:
//!
//! - the place of a body is the place of its item: the lines of the outermost macro call for a
//!   body that a macro makes, else the lines of the span of its definition, from the records of
//!   the driver;
//! - the pair of a body on one side is the pair whose places on that side share the most lines
//!   with the place of the body; with two such pairs, the smaller one; with two of equal size, a
//!   pair that is not a copy;
//! - the old bodies and the new bodies of one pair are one body when they have the same name;
//!   the others pair in the order of their places;
//! - an old body of a pair with no new body is removed, also when a new body of a different
//!   pair has its name; a new body with no old body is added.
//!
//! Semilla's own rename rule and similarity rule do not pair the bodies of such a step. A body
//! with no place in the records, or with no pair at its place, keeps its name.

use std::collections::{BTreeMap, BTreeSet};

use crate::treejudge::{Lines, PairPlaces};

/// The end of the name that a removed old body gets in the rename map, so that no new body with
/// the same name pairs with it. A result of the compare names the body by its old name.
pub const REMOVED: &str = "::{removed by the intent file}";

/// The bodies of the two trees, each with the place of its item, and the pairs of the mapping.
pub struct TreeBodies<'a> {
    pub pairs: &'a [PairPlaces],
    pub old: &'a BTreeMap<String, Vec<Lines>>,
    pub new: &'a BTreeMap<String, Vec<Lines>>,
}

/// The bodies of one side that one pair holds, in the order of their places.
type Held<'a> = BTreeMap<usize, Vec<(&'a Lines, &'a str)>>;

impl TreeBodies<'_> {
    /// The rename map of the compare: each old body whose pair gives it a new body with a
    /// different name, and each removed old body whose name a new body has.
    #[must_use]
    pub fn renames(&self) -> BTreeMap<String, String> {
        let (old, new) = (self.held(self.old), self.held(self.new));
        let new_names: BTreeSet<&str> = self.new.keys().map(String::as_str).collect();
        old.iter()
            .flat_map(|(pair, bodies)| {
                let others = new.get(pair).map_or(&[][..], Vec::as_slice);
                TreeBodies::partners(bodies, others)
            })
            .filter_map(|(from, to)| match to {
                Some(to) => (from != to).then(|| (from.to_string(), to.to_string())),
                None => new_names.contains(from).then(|| (from.to_string(), format!("{from}{REMOVED}"))),
            })
            .collect()
    }

    /// The new body of each old body of one pair: the body with the same name, else the body
    /// at the same position in the order of the places of the bodies with no such partner.
    fn partners<'b>(old: &[(&Lines, &'b str)], new: &[(&Lines, &'b str)]) -> Vec<(&'b str, Option<&'b str>)> {
        let names = |side: &[(&Lines, &'b str)]| -> BTreeSet<&'b str> { side.iter().map(|(_, name)| *name).collect() };
        let (in_old, in_new) = (names(old), names(new));
        let rest = |side: &[(&Lines, &'b str)], other: &BTreeSet<&'b str>| -> Vec<&'b str> {
            side.iter().map(|(_, name)| *name).filter(|name| !other.contains(name)).collect()
        };
        let mut free = rest(new, &in_old).into_iter();
        old.iter()
            .map(|(_, name)| {
                if in_new.contains(name) {
                    (*name, Some(*name))
                } else {
                    (*name, free.next())
                }
            })
            .collect()
    }

    /// The bodies of one side by the index of their pair, each list in the order of the places.
    fn held<'b>(&self, bodies: &'b BTreeMap<String, Vec<Lines>>) -> Held<'b> {
        let mut held: Held<'b> = BTreeMap::new();
        bodies
            .iter()
            .filter_map(|(name, places)| places.iter().min().map(|first| (name, places, first)))
            .filter_map(|(name, places, first)| Some((self.pair_of(places)?, first, name.as_str())))
            .for_each(|(pair, first, name)| held.entry(pair).or_default().push((first, name)));
        held.into_iter()
            .map(|(pair, mut list)| {
                list.sort_unstable();
                (pair, list)
            })
            .collect()
    }

    /// The index of the pair of a body with these places (all on one side), or `None` when no
    /// pair shares a line with them.
    fn pair_of(&self, places: &[Lines]) -> Option<usize> {
        let rank = |pair: &PairPlaces| -> (usize, std::cmp::Reverse<usize>, bool) {
            let ours: Vec<&Lines> = pair.places.iter().filter(|place| places.iter().any(|own| own.old == place.old)).collect();
            let shared = ours.iter().map(|place| places.iter().map(|own| own.shared(place)).sum::<usize>()).sum();
            let length = ours.iter().map(|place| place.last.saturating_sub(place.first) + 1).sum();
            (shared, std::cmp::Reverse(length), !pair.copy)
        };
        self.pairs
            .iter()
            .enumerate()
            .map(|(index, pair)| (rank(pair), std::cmp::Reverse(index)))
            .filter(|((shared, _, _), _)| *shared > 0)
            .max()
            .map(|(_, std::cmp::Reverse(index))| index)
    }
}

#[cfg(test)]
#[path = "treebodies_tests.rs"]
mod tests;
