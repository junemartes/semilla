//! [R140-1] The pairs of the bodies of a step with a tree intent file (design 140). The pairs of
//! the checked mapping say which old body and which new body are one body:
//!
//! - the place of a body is the place of its item: the lines of the outermost macro call for a
//!   body that a macro makes, else the lines of the span of its definition, from the records of
//!   the driver;
//! - a body with a body of its name on the other side has the pair that shares lines with the
//!   two, the most lines over the two sides, then the smallest over the two sides, when it is
//!   the pair of one of the two on its own side;
//! - else the pair of a body on one side is the pair whose places on that side share the most
//!   lines with the place of the body; with two such pairs, the smaller one on that side, then
//!   the smaller one on both sides; with two of equal size, a pair that is not a copy;
//! - the old bodies and the new bodies of one pair are one body when they have the same name;
//!   the others pair in the order of their places;
//! - a pair of a copy (its own pair and each pair inside its new places) holds no old body: an old
//!   body has its partner by the pairs that are not a copy, and a body of the copy is added;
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
        let (old, new) = (self.held(self.old, self.new), self.held(self.new, self.old));
        let new_names: BTreeSet<&str> = self.new.keys().map(String::as_str).collect();
        old.iter()
            .flat_map(|(pair, bodies)| {
                let others = new.get(pair).map_or(&[][..], Vec::as_slice);
                Partners { old: bodies, new: others }
                    .by(|(_, name)| *name)
                    .into_iter()
                    .map(|((_, from), to)| (*from, to.map(|(_, to)| *to)))
            })
            .filter_map(|(from, to)| match to {
                Some(to) => (from != to).then(|| (from.to_string(), to.to_string())),
                None => new_names.contains(from).then(|| (from.to_string(), format!("{from}{REMOVED}"))),
            })
            .collect()
    }

    /// The bodies of one side by the index of their pair, each list in the order of the places.
    /// `others` has the bodies of the other side.
    fn held<'b>(&self, bodies: &'b BTreeMap<String, Vec<Lines>>, others: &BTreeMap<String, Vec<Lines>>) -> Held<'b> {
        let mut held: Held<'b> = BTreeMap::new();
        bodies
            .iter()
            .filter_map(|(name, places)| places.iter().min().map(|first| (name, places, first)))
            .filter_map(|(name, places, first)| {
                let pair = others
                    .get(name)
                    .and_then(|other| self.joint_pair(places, other))
                    .or_else(|| self.pair_of(places))?;
                Some((pair, first, name.as_str()))
            })
            .for_each(|(pair, first, name)| held.entry(pair).or_default().push((first, name)));
        held.into_iter()
            .map(|(pair, mut list)| {
                list.sort_unstable();
                (pair, list)
            })
            .collect()
    }

    /// [R143-9] The pair of a body and of the body with its name on the other side: the pair
    /// that shares lines with the two bodies, the most lines over the two sides, then the
    /// smallest over the two sides. The rank is the same for the two bodies, so they get one
    /// pair. `None` when no pair shares lines with both, or when the pair is the pair of neither
    /// body on its own side (a container of two items that swap their names).
    fn joint_pair(&self, places: &[Lines], other: &[Lines]) -> Option<usize> {
        let shared = |pair: &PairPlaces, own: &[Lines]| -> usize {
            pair.places
                .iter()
                .map(|place| own.iter().filter(|own| own.old == place.old).map(|own| own.shared(place)).sum::<usize>())
                .sum()
        };
        let size = |pair: &PairPlaces| pair.places.iter().map(|place| place.last.saturating_sub(place.first) + 1).sum::<usize>();
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| !pair.copy)
            .map(|(index, pair)| ((shared(pair, places), shared(pair, other)), size(pair), index))
            .filter(|((ours, theirs), _, _)| *ours > 0 && *theirs > 0)
            .max_by_key(|((ours, theirs), size, index)| (ours + theirs, std::cmp::Reverse(*size), std::cmp::Reverse(*index)))
            .map(|(_, _, index)| index)
            .filter(|index| [self.pair_of(places), self.pair_of(other)].contains(&Some(*index)))
    }

    /// The index of the pair of a body with these places (all on one side), or `None` when no
    /// pair shares a line with them.
    fn pair_of(&self, places: &[Lines]) -> Option<usize> {
        let rank = |pair: &PairPlaces| -> (usize, std::cmp::Reverse<usize>, std::cmp::Reverse<usize>, bool) {
            let ours: Vec<&Lines> = pair.places.iter().filter(|place| places.iter().any(|own| own.old == place.old)).collect();
            let shared = ours.iter().map(|place| places.iter().map(|own| own.shared(place)).sum::<usize>()).sum();
            let size = |place: &&Lines| place.last.saturating_sub(place.first) + 1;
            let length = ours.iter().map(size).sum::<usize>();
            // With equal lines on this side, the size over both sides decides, so a body and its
            // partner on the other side get the same one of two nested pairs.
            let both = pair.places.iter().map(|place| size(&place)).sum::<usize>();
            (shared, std::cmp::Reverse(length), std::cmp::Reverse(both), !pair.copy)
        };
        // [R141-5] A copy never takes the partner of its source: on the old side, the pairs of a
        // copy (its own pair and each pair inside its new places) hold no body.
        let old = places.iter().any(|own| own.old);
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| !(old && pair.copy))
            .map(|(index, pair)| (rank(pair), std::cmp::Reverse(index)))
            .filter(|((shared, _, _, _), _)| *shared > 0)
            .max()
            .map(|(_, std::cmp::Reverse(index))| index)
    }
}

/// The elements of one pair on its two sides, each list in the order of the places.
pub(crate) struct Partners<'s, T> {
    pub(crate) old: &'s [T],
    pub(crate) new: &'s [T],
}

impl<'s, T> Partners<'s, T> {
    /// The new partner of each old element: the next new element with the same key, else the
    /// next new element that no old element takes by its key, in the order of the lists.
    pub(crate) fn by<K: Ord>(&self, key: impl Fn(&T) -> K) -> Vec<(&'s T, Option<&'s T>)> {
        let mut by_key: BTreeMap<K, std::collections::VecDeque<usize>> = BTreeMap::new();
        self.new
            .iter()
            .enumerate()
            .for_each(|(at, element)| by_key.entry(key(element)).or_default().push_back(at));
        let same: Vec<Option<usize>> = self
            .old
            .iter()
            .map(|element| by_key.get_mut(&key(element)).and_then(std::collections::VecDeque::pop_front))
            .collect();
        let taken: BTreeSet<usize> = same.iter().flatten().copied().collect();
        let mut free = (0..self.new.len()).filter(|at| !taken.contains(at));
        self.old
            .iter()
            .zip(same)
            .map(|(element, at)| (element, at.or_else(|| free.next()).map(|at| &self.new[at])))
            .collect()
    }
}

#[cfg(test)]
#[path = "treebodies_tests.rs"]
mod tests;
