//! [R142-1] The map of a step with a tree intent file. The changed nodes are the pairs of the
//! checked mapping, not the edits of the syntax diff of Semilla: the place of each pair that a
//! statement of code writes, removes, or carries is a changed node on its side, and its number is
//! the index of the pair. The syntax tree of each file only gives the node of a MIR place.

use std::collections::BTreeMap;

use semilla_core::treejudge::PairPlaces;
use semilla_syntax::Workspace;
use semilla_syntax::rs;
use semilla_syntax::tree::Pos;

use crate::MirPlace;

use super::{Mapped, MirMap};

/// The place of the node of a pair on one side.
struct PairPlace {
    /// The index of the pair.
    pair: usize,
    start: Pos,
    end: Pos,
}

/// [R142-1] The map of the graph compare of a step: the trees of the two sides and the changed
/// nodes, the places of the pairs of code of the tree intent file. A step with no pair has no
/// changed node. The owner rule of a body ([`MirMap::own`]) reads no changed node.
pub(crate) struct PairMap<'a> {
    map: MirMap<'a>,
    /// The places of the pairs on each side, by file.
    places: [BTreeMap<String, Vec<PairPlace>>; 2],
}
/// The places of the pairs of a step on its two sides.
struct PairSides<'a> {
    sides: [&'a Workspace; 2],
    pairs: &'a [PairPlaces],
}

impl PairSides<'_> {
    /// The places of the pairs of code on each side, by file.
    fn places(&self) -> [BTreeMap<String, Vec<PairPlace>>; 2] {
        let mut places: [BTreeMap<String, Vec<PairPlace>>; 2] = [BTreeMap::new(), BTreeMap::new()];
        let lines: [BTreeMap<&str, rs::Lines>; 2] = self
            .sides
            .map(|ws| ws.rust_files.iter().map(|(file, text)| (file.as_str(), rs::Lines::new(text))).collect());
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.code)
            .flat_map(|(index, pair)| pair.places.iter().zip(&pair.bytes).map(move |(place, bytes)| (index, place, bytes)))
            .filter_map(|(index, place, (start, end))| {
                let side = usize::from(!place.old);
                let at = lines[side].get(place.file.as_str())?;
                let (start, end): (Pos, Pos) = (at.pos(*start), at.pos(*end));
                Some((side, place.file.clone(), PairPlace { pair: index, start, end }))
            })
            .for_each(|(side, file, place)| places[side].entry(file).or_default().push(place));
        places
    }
}

impl<'a> PairMap<'a> {
    /// [R142-1] The map whose changed nodes are the pairs of a tree intent file.
    pub(crate) fn of_pairs(before: &'a Workspace, after: &'a Workspace, pairs: &[PairPlaces]) -> PairMap<'a> {
        let sides = PairSides {
            sides: [before, after],
            pairs,
        };
        PairMap {
            map: MirMap::new(before, after),
            places: sides.places(),
        }
    }

    /// [R125-6] The pairs around the node of a place on one side: the smallest pair whose node
    /// holds it (`None` for a node in no changed node), and the pairs whose nodes are inside it.
    /// `None` for a place with no node.
    pub(crate) fn edits_at(&mut self, side: usize, place: &MirPlace) -> Option<(Option<usize>, Vec<usize>)> {
        let node = self.map.node(side, place)?;
        Some((self.owner(side, &node), self.inner(side, &node)))
    }

    /// The smallest pair whose node contains a node on one side.
    fn owner(&self, side: usize, node: &Mapped) -> Option<usize> {
        let places = self.places[side].get(&node.file)?;
        places
            .iter()
            .filter(|place| place.start <= node.start && node.end <= place.end)
            .max_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)))
            .map(|place| place.pair)
    }

    /// The pairs whose nodes are inside a node on one side.
    fn inner(&self, side: usize, node: &Mapped) -> Vec<usize> {
        let Some(places) = self.places[side].get(&node.file) else {
            return Vec::new();
        };
        let mut found: Vec<usize> = places
            .iter()
            .filter(|place| node.start <= place.start && place.end <= node.end)
            .map(|place| place.pair)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// [R142-1] True if a changed node on one side is inside the range or holds it: the code of
    /// the range changes, or the range is a part of a changed node.
    fn touches(&self, side: usize, file: &str, start: Pos, end: Pos) -> bool {
        self.places[side].get(file).is_some_and(|places| {
            places
                .iter()
                .any(|place| (start <= place.start && place.end <= end) || (place.start <= start && end <= place.end))
        })
    }

    /// [R142-1] True if a changed node is in the body of the item on one of its two sides (the
    /// old path on the old side, the new path on the new side), or holds it. An item with no body
    /// node has its whole range. [R143-1] Each pair of code counts, also a pair that only `rename`
    /// statements write: a body that a statement lists needs a proof of its own.
    pub(crate) fn pair_in_body(&self, item: &str, old_item: &str) -> bool {
        [(0usize, old_item), (1, item)].into_iter().any(|(side, path)| {
            self.map.sides[side].items.get(path).is_some_and(|found| {
                let (start, end) = found
                    .body
                    .as_ref()
                    .map_or(((found.line_start, found.col_start), (found.line_end, found.col_end)), |body| {
                        (body.start, body.end)
                    });
                self.touches(side, &found.file, start, end)
            })
        })
    }
}
