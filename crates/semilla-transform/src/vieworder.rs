//! The order of the lines of a block of the review view: the order of the file.
//!
//! - The kept lines of the text diff of a file pair its old lines and its new lines in order.
//! - The place of a line in the order of the file: an old line is at its old number; a new line
//!   is right before the next kept pair, after the old lines that it replaces; a kept line is
//!   at its pair.
//! - A line that a statement shows in addition to the lines of its diffs goes into the block
//!   of its file at its place in this order.
//! - The property of the order (`ViewPlaces::order`): in each block, the lines of each side of
//!   one file print in the order of their numbers (a kept line is a line of the new side).
//! - A block with no place line has a place line when its first line of code is in a different
//!   file than the last line of code before it under its statement, or before that line in the
//!   order of the file, or when no line of code is before it: a reader never takes the lines of
//!   one place for the lines of another. The place line has the kind of the place before it
//!   (see [`ReviewStatement::shown_lines`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::viewcover::SideLine;
use crate::viewdata::{LineSide, PlaceKind, ReviewBlock, ReviewLine, ReviewPlace, ReviewStatement};

/// The kept pairs (old line, new line) of the text diff of each file, in order.
pub(crate) struct LineOrder {
    kept: BTreeMap<String, Vec<(usize, usize)>>,
}

/// The place of a line in the order of its file: the old line before it, the rank on that
/// place (0 for an old line, 1 for a new line, 2 for a kept line), and its own number.
type Rank = (usize, u8, usize);

impl LineOrder {
    /// The kept pairs of each file from the lines of the two sides and the changed lines of
    /// the text diff.
    pub(crate) fn of(lines: &BTreeMap<(bool, String), Vec<String>>, diffed: &BTreeSet<SideLine>) -> LineOrder {
        let kept = |old: bool, file: &String, count: usize| -> Vec<usize> {
            (1..=count).filter(|line| !diffed.contains(&(old, file.clone(), *line))).collect()
        };
        let pairs = lines.iter().filter(|((old, _), _)| *old).filter_map(|((_, file), old_lines)| {
            let new_lines = lines.get(&(false, file.clone()))?;
            let pairs = kept(true, file, old_lines.len()).into_iter().zip(kept(false, file, new_lines.len()));
            Some((file.clone(), pairs.collect()))
        });
        LineOrder { kept: pairs.collect() }
    }

    /// The place of a line in the order of its file.
    fn rank(&self, (old, file, line): &SideLine) -> Rank {
        if *old {
            return (*line, 0, *line);
        }
        let pairs = self.kept.get(file).map_or(&[][..], Vec::as_slice);
        let k = pairs.partition_point(|(_, new)| new < line);
        match pairs.get(k) {
            Some((at, new)) if new == line => (*at, 2, *line),
            Some((at, _)) => (*at, 1, *line),
            None => (usize::MAX, 1, *line),
        }
    }

    /// The key of a line of code of a block: a kept line is a line of the new side.
    fn key(line: &ReviewLine) -> Option<SideLine> {
        match line {
            ReviewLine::Code { side, file, line, .. } => Some((*side == LineSide::Old, file.clone(), *line)),
            _ => None,
        }
    }

    /// Puts each line of `extra` into a block of `blocks` with a line of its file (the first
    /// block with a later line of the file, else the last block with a line of the file), at
    /// its place in the order of the file; the lines with no such block, in that order.
    pub(crate) fn insert(&self, blocks: &mut [ReviewBlock], mut extra: Vec<ReviewLine>) -> Vec<ReviewLine> {
        extra.sort_by_key(|line| LineOrder::key(line).map(|key| (key.1.clone(), self.rank(&key))));
        extra
            .into_iter()
            .filter_map(|line| {
                let key = LineOrder::key(&line)?;
                let same_file = |other: &ReviewLine| LineOrder::key(other).is_some_and(|at| at.1 == key.1);
                let rank = self.rank(&key);
                let top = |block: &ReviewBlock| {
                    block
                        .lines
                        .iter()
                        .filter_map(LineOrder::key)
                        .filter(|at| at.1 == key.1)
                        .map(|at| self.rank(&at))
                        .max()
                };
                let k = (blocks.iter().position(|block| top(block).is_some_and(|top| rank <= top)))
                    .or_else(|| blocks.iter().rposition(|block| block.lines.iter().any(same_file)));
                let Some(block) = k.map(|k| &mut blocks[k]) else {
                    return Some(line);
                };
                // The window between the lines of the same side and file with a smaller and a
                // greater number keeps the order of the numbers of the side.
                let side = |other: &ReviewLine| LineOrder::key(other).filter(|at| at.0 == key.0 && at.1 == key.1).map(|at| at.2);
                let lo = block
                    .lines
                    .iter()
                    .rposition(|other| side(other).is_some_and(|n| n < key.2))
                    .map_or(0, |k| k + 1);
                let hi = block
                    .lines
                    .iter()
                    .position(|other| side(other).is_some_and(|n| n > key.2))
                    .unwrap_or(block.lines.len())
                    .max(lo);
                let after = |other: &ReviewLine| LineOrder::key(other).is_some_and(|at| at.1 == key.1 && self.rank(&at) > rank);
                let at = block.lines[lo..hi].iter().position(after).map_or_else(
                    || {
                        let last = block.lines[lo..hi].iter().rposition(same_file).map_or(lo, |k| lo + k + 1);
                        last.min(hi)
                    },
                    |k| lo + k,
                );
                block.lines.insert(at, line);
                None
            })
            .collect()
    }

    /// The lines of a block that print after a line of the same side and file with a greater
    /// number.
    pub(crate) fn disorder(block: &ReviewBlock) -> Vec<SideLine> {
        let keys = block.lines.iter().filter_map(LineOrder::key);
        let (_, late) = keys.fold(
            (BTreeMap::new(), Vec::new()),
            |(mut last, mut late): (BTreeMap<(bool, String), usize>, Vec<SideLine>), key| {
                let top = last.entry((key.0, key.1.clone())).or_insert(0);
                if *top > key.2 {
                    late.push(key);
                } else {
                    *top = key.2;
                }
                (last, late)
            },
        );
        late
    }
}

impl ReviewStatement {
    /// Gives a place line to each block with no place line whose first line of code does not
    /// go on from the last line of code before it (see the rules of this module).
    pub(crate) fn own_places(&mut self) {
        let mut last: Option<SideLine> = None;
        let mut kind = PlaceKind::Changed;
        self.blocks.iter_mut().for_each(|block| {
            let keys: Vec<SideLine> = block.lines.iter().filter_map(LineOrder::key).collect();
            kind = block.place.as_ref().map_or(kind, |place| place.kind);
            let goes_on = |first: &SideLine| {
                last.as_ref()
                    .is_some_and(|last| last.1 == first.1 && (last.0 != first.0 || last.2 < first.2))
            };
            if let Some(first) = keys.first().filter(|first| block.place.is_none() && !goes_on(first)) {
                block.place = Some(ReviewPlace::of_lines(kind, &first.1, &keys));
            }
            last = keys.last().cloned().or(last.take());
        });
    }
}

impl ReviewPlace {
    /// The place of lines of code of one file with the kind of the place before them: the
    /// first and the last line of each side.
    fn of_lines(kind: PlaceKind, file: &str, keys: &[SideLine]) -> ReviewPlace {
        let mut sites = Vec::new();
        let mut side = |old: bool| {
            let numbers: Vec<usize> = keys.iter().filter(|key| key.0 == old && key.1 == file).map(|key| key.2).collect();
            let (lo, hi) = (numbers.iter().min()?, numbers.iter().max()?);
            sites.push(semilla_core::treejudge::Lines {
                old,
                file: file.to_string(),
                first: *lo,
                last: *hi,
            });
            Some(if lo == hi { format!("{file}:{lo}") } else { format!("{file}:{lo}-{hi}") })
        };
        let mut place = match kind {
            PlaceKind::Added | PlaceKind::Removed => ReviewPlace::side(
                side(kind == PlaceKind::Removed).unwrap_or_else(|| file.to_string()),
                kind == PlaceKind::Removed,
            ),
            _ => ReviewPlace {
                kind: PlaceKind::Changed,
                old: side(true),
                new: side(false),
                sites: Vec::new(),
            },
        };
        place.sites = sites;
        place
    }
}
