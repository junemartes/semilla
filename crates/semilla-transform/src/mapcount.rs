//! The full map of an accepted intent file (see "The full map" in `README.md`).
//!
//! Each token of the new tree is kept from an old token, carried by a move or a copy, or made
//! by a statement; each old token with no image is removed by a statement. The local diff of
//! each site (`holes.rs`) pairs a removed token and a made token that are equal at their place:
//! a pair under a hole on the two sides is code that stays under the hole (kept); a pair that
//! the text writes is code written again (context at the start or the end of the site, else in
//! the middle). A token with none of these answers has no answer. The rule of the mixed holes
//! (`holes.rs`) works on list elements, not on these pairs.

use std::collections::BTreeMap;

use crate::exact::{At, Census};
use crate::holes::Local;
use crate::source::Source;
use crate::trace::{Carry, Prov};

/// The counts of the full map of a file, in tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapCount {
    /// The new tokens kept from the old tree, with the pairs of the local diffs under a hole on
    /// the two sides and the trailing `,` that does not count.
    pub kept: usize,
    pub removed: usize,
    pub added: usize,
    /// The new tokens that a move or a copy carries.
    pub moved: usize,
    /// The tokens of the two sides under a mixed hole.
    pub under: usize,
    /// The pairs of the local diffs at the start or at the end of a site.
    pub context: usize,
    /// The pairs of the local diffs in the middle of a site, outside a hole.
    pub middle: usize,
    /// The largest list elements in the middle of a site whose tokens are all kept pairs.
    pub elements: usize,
    /// The sites that are not mixed and whose holes hold a change: whole changed code under a
    /// hole.
    pub whole_parts: usize,
    /// The tokens with no answer: a new token of no statement, an old token with no image and
    /// no statement.
    pub none: usize,
    /// The statements with a mixed hole.
    pub mixed: usize,
}

impl MapCount {
    /// True when each token has exactly one answer and no statement has a mixed hole.
    #[must_use]
    pub fn full(&self) -> bool {
        self.none == 0 && self.mixed == 0
    }

    /// The `map:` line of the check.
    #[must_use]
    pub fn line(&self) -> String {
        let none = if self.none == 0 {
            String::new()
        } else {
            format!("; {} with no answer", self.none)
        };
        format!(
            "map: {} kept, {} removed, {} added, {} moved; {} under a mixed hole; {} written again by a statement and equal at its place: {} at the start or the end of the statement (context), {} in the middle{none}; the map is {}",
            self.kept,
            self.removed,
            self.added,
            self.moved,
            self.under,
            self.context + self.middle,
            self.context,
            self.middle,
            if self.full() { "full" } else { "not full" }
        )
    }

    /// The sum of two counts.
    #[must_use]
    pub fn plus(self, other: MapCount) -> MapCount {
        MapCount {
            kept: self.kept + other.kept,
            removed: self.removed + other.removed,
            added: self.added + other.added,
            moved: self.moved + other.moved,
            under: self.under + other.under,
            context: self.context + other.context,
            middle: self.middle + other.middle,
            elements: self.elements + other.elements,
            whole_parts: self.whole_parts + other.whole_parts,
            none: self.none + other.none,
            mixed: self.mixed + other.mixed,
        }
    }
}

/// The tokens that each statement makes and removes, in the order of the files, and the counts
/// of the map from the token origins: one pass over the tokens of each tree.
pub(crate) struct Sides {
    pub(crate) made: BTreeMap<usize, Vec<At>>,
    pub(crate) removed: BTreeMap<usize, Vec<At>>,
    count: MapCount,
}

impl Census<'_> {
    /// The made and the removed tokens of each statement and the counts of the token origins.
    pub(crate) fn sides(&self) -> Sides {
        let map = &self.pairs.map;
        let mut sides = Sides {
            made: BTreeMap::new(),
            removed: BTreeMap::new(),
            count: MapCount::default(),
        };
        let new = map
            .toks
            .iter()
            .flat_map(|(file, (toks, _))| toks.iter().enumerate().map(move |(i, prov)| (file, i, prov)));
        new.for_each(|(file, i, prov)| match prov {
            Prov::Old { carry: Carry::None, .. } | Prov::Free => sides.count.kept += 1,
            Prov::Old { .. } => sides.count.moved += 1,
            Prov::Made(0) => sides.count.none += 1,
            Prov::Made(stmt) => {
                sides.count.added += 1;
                sides.made.entry(*stmt).or_default().push((file.clone(), i));
            }
        });
        let old = map.deleters.iter().flat_map(|(file, (deleters, _))| {
            let images = map.images.get(file).map(|images| &images.0);
            let gone = (0..deleters.len()).filter(move |i| images.is_none_or(|images| images[*i].is_none()));
            gone.map(move |i| (file, i, deleters))
        });
        old.for_each(|(file, i, deleters)| sides.removed_token(map.old.get(file), (file, i), deleters));
        sides
    }
}

impl Sides {
    /// The counts of the full map from the token origins and the local diffs.
    pub(crate) fn map_count(&self, locals: &[Local]) -> MapCount {
        let mut count = self.count;
        for local in locals {
            let paired = local.in_holes + local.context + local.middle;
            count.kept += local.in_holes;
            count.added -= paired;
            count.removed -= paired;
            count.context += local.context;
            count.middle += local.middle;
            count.elements += local.elements.len();
            count.whole_parts += local.whole_parts;
            count.under += local.mixed.iter().map(|hole| hole.tokens).sum::<usize>();
            count.mixed += usize::from(!local.mixed.is_empty());
        }
        count
    }

    /// Adds an old token with no image: the statement that removes it gets it. An old `,` at
    /// the end of a list with no statement does not count, as a trailing `,` of the new tree
    /// does not. A `,` after a list element follows the element: with no statement of its own,
    /// the statement that removes the token before it removes it.
    fn removed_token(&mut self, src: Option<&Source>, (file, i): (&String, usize), deleters: &[Option<usize>]) {
        let own = deleters[i].filter(|stmt| *stmt != 0);
        if let Some(stmt) = own {
            self.removed.entry(stmt).or_default().push((file.clone(), i));
        }
        let comma = src.is_some_and(|src| src.tokens.toks[i].text == ",");
        let before = i.checked_sub(1).and_then(|k| deleters[k]).filter(|_| comma);
        let free = src.is_some_and(|src| src.end_commas.contains(&i));
        match own.or(before) {
            Some(stmt) if stmt != 0 => self.count.removed += 1,
            _ if free => {}
            _ => self.count.none += 1,
        }
    }
}
