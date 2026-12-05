//! [R147-3] The result of a pair of macro calls from the records of the driver, with no node of
//! the expansion.
//!
//! - The expansion is equal when the digests of the regions of the two calls are equal; else it
//!   changes (a call with no partner is added or removed).
//! - The items that the call makes come from the expansion record of the driver (a path, or the
//!   header of an impl) of each call of the source inside the range of the call (a `#[derive]`
//!   attribute holds one such call for each derive of its list): new, removed, or kept.
//! - The context: the driver marks each token that the compiler or a proc macro makes at the
//!   call (R65.1-1). When the call holds one call of that record on each side and only such
//!   tokens change, the result names their sources ("only the context of the call changes: the
//!   line of the call"), and when each such source is the place of the call, only the position
//!   changes (R128-16).
//! - Only numbers differ: the code of the two calls in the macro record (the plain text of each
//!   region, cut into tokens) has the same tokens, except tokens that are numbers on the two
//!   sides. A call whose place changes, with only numbers that differ, no direct change, and no
//!   changed definition of its chain, only moves (R128-16): a number that the compiler makes at
//!   the call holds its place (`line!()`). The record of the driver gives each call that its
//!   expansion record does not list (a call in a function body) this way.
//! - The definitions of the chain of the call that are not equal in the two versions, by their
//!   identity in the record.
//!
//! No text of two expansions is parsed, and no node of an expansion is paired.

use std::collections::BTreeSet;

use super::class::Changed;
use super::{Call, CallPairs, CallResult, Side};
use crate::expand::Expansion;

/// [R147-3] The items that a call makes, by their paths (or the header of an impl).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MadeItems {
    /// The items that only the new call makes.
    pub new: Vec<String>,
    /// The items that only the old call makes.
    pub removed: Vec<String>,
    /// The count of the items that the two calls make.
    pub kept: usize,
}

impl MadeItems {
    /// The made items of a pair of calls: the items of each side, compared by their text.
    fn new(listed: &[Vec<&Expansion>; 2]) -> MadeItems {
        let [old, new] = [0, 1].map(|side| {
            listed[side]
                .iter()
                .flat_map(|expansion| expansion.items.iter().cloned())
                .collect::<BTreeSet<String>>()
        });
        MadeItems {
            new: new.difference(&old).cloned().collect(),
            removed: old.difference(&new).cloned().collect(),
            kept: old.intersection(&new).count(),
        }
    }
}

/// [R147-3] The result of each pair of calls of two sides.
pub(super) struct Results<'s, 'a> {
    pub(super) sides: &'s [Side<'a>; 2],
    pub(super) changed: &'s Changed,
}

impl Results<'_, '_> {
    /// The result of each pair of calls whose expansion changes, in the order of the pairs.
    pub(super) fn run(&self, pairs: &CallPairs) -> Vec<CallResult> {
        pairs.iter().filter(|pair| self.differs(**pair)).map(|pair| self.result(*pair)).collect()
    }

    /// True if the two calls of a pair differ: a call with no partner, or other digests.
    fn differs(&self, pair: [Option<usize>; 2]) -> bool {
        match pair {
            [Some(old), Some(new)] => self.sides[0].digests(&self.sides[0].calls[old]) != self.sides[1].digests(&self.sides[1].calls[new]),
            _ => true,
        }
    }

    /// The result of one pair of calls.
    fn result(&self, pair: [Option<usize>; 2]) -> CallResult {
        let calls = [0, 1].map(|side| pair[side].map(|index| &self.sides[side].calls[index]));
        let (kind, name) = (0..2).find_map(|side| Some(self.sides[side].name(calls[side]?))).unwrap_or_default();
        let places = [0, 1].map(|side| calls[side].and_then(|call| self.sides[side].place_text(call)));
        let listed = [0, 1].map(|side| calls[side].map_or_default(|call| self.sides[side].listed(call)));
        let single = match &listed {
            [old, new] if old.len() == 1 && new.len() == 1 => Some((old[0], new[0])),
            _ => None,
        };
        let context = single.and_then(|(old, new)| crate::expand::context_only(old, new));
        let new_place = matches!(&places, [Some(old), Some(new)] if old != new);
        let direct = self.changed.direct(self.sides, calls);
        let definitions = self.changed.chain_definitions(self.sides, calls);
        let numbers = match calls {
            [Some(old), Some(new)] => self.numbers_only([old, new]),
            _ => false,
        };
        let by_record = numbers && direct.is_empty() && definitions.is_empty();
        let moves = new_place && (single.is_some_and(|(old, new)| crate::expand::moves_only(old, new)) || by_record);
        CallResult {
            name,
            kind,
            places,
            ranges: [0, 1].map(|side| calls[side].and_then(|call| call.place.clone())),
            lines: [0, 1].map(|side| calls[side].and_then(|call| self.sides[side].lines(call))),
            direct,
            items: MadeItems::new(&listed),
            context,
            moves,
            definitions,
        }
    }

    /// [R147-3] True when the code of two calls in the macro record differs only in tokens that
    /// are numbers on the two sides: the same count of tokens, and each other token equal.
    fn numbers_only(&self, calls: [&Call; 2]) -> bool {
        let [old, new] = [0, 1].map(|side| self.sides[side].plain_code(calls[side]));
        let [old, new] = [&old, &new].map(|text| semilla_core::budget::token_texts(text));
        let number = |token: &str| token.starts_with(|c: char| c.is_ascii_digit());
        old.len() == new.len()
            && old != new
            && old
                .iter()
                .zip(&new)
                .all(|(before, after)| before == after || (number(before) && number(after)))
    }
}

impl Side<'_> {
    /// [R147-3] The plain code of a call in the macro record: the text of each of its regions
    /// with no mark, one line for each region.
    fn plain_code(&self, call: &Call) -> String {
        let marks: BTreeSet<usize> = call.regions.iter().map(|index| self.record.index.r[*index].m).collect();
        let codes = self.record.codes(&marks);
        marks
            .iter()
            .filter_map(|mark| codes.get(mark))
            .map(|code| semilla_syntax::marked::Marked::new(&code.t).plain + "\n")
            .collect()
    }

    /// [R147-3] The entries of the expansion record of the driver for a call: each call of the
    /// source inside the range of the call. None for a call with no place.
    fn listed(&self, call: &Call) -> Vec<&Expansion> {
        let Some((file, start, end)) = call.place.as_ref() else {
            return Vec::new();
        };
        let inside = |at: i64| usize::try_from(at).is_ok_and(|at| *start <= at && at <= *end);
        self.list
            .iter()
            .filter(|expansion| expansion.outer.is_none() && expansion.file == *file && expansion.r.iter().all(|at| inside(*at)))
            .collect()
    }
}
