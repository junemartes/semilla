//! The parts of a token or a comment unit that statements change inside it.
//!
//! A `text`, `comment`, or `doc` statement can change a part of a string literal or of a
//! comment, and more than one statement can change parts of one such token. The origin of the
//! token names one statement. This layer next to the origins names the statement of each
//! changed part: on the old side, each edit that holds a part of a token and not the whole
//! token; on the new side, each part of the result text that a statement writes inside a token
//! that also holds old text. The view and the properties of its lines read the parts in place
//! of the origin of the whole token.

use crate::trace::{Build, Map, Range, Seg, Src};

/// The byte range of a part in its file and the statement that changes it.
pub(crate) type Part = (usize, usize, usize);

impl Build<'_> {
    /// The parts of the new tokens and comment units of one file. `units` pairs the byte range
    /// of each unit of the result with the byte range of the same unit of the new file; a part
    /// maps only when the two units have the same length (the same text).
    pub(crate) fn new_parts(segs: &[Seg], units: impl Iterator<Item = ((usize, usize), (usize, usize))>) -> Vec<Part> {
        let mut parts: Vec<Part> = units
            .filter(|((start, end), (lo, hi))| end - start == hi - lo)
            .flat_map(|(result, new)| Build::unit_parts(segs, result, new.0))
            .collect();
        parts.sort_unstable();
        parts
    }

    /// The parts of one unit of the result from `start` to `end` that starts at byte `base` of
    /// the new file: each part of the trace that a statement writes, when a part of the unit is
    /// old text.
    fn unit_parts(segs: &[Seg], (start, end): (usize, usize), base: usize) -> Vec<Part> {
        let k = segs.partition_point(|seg| seg.at <= start).saturating_sub(1);
        let pieces: Vec<(usize, usize, Src)> = (k..segs.len())
            .take_while(|j| segs[*j].at < end)
            .map(|j| {
                let next = segs[j + 1..]
                    .iter()
                    .find(|other| other.at > segs[j].at)
                    .map_or(usize::MAX, |other| other.at);
                (start.max(segs[j].at), end.min(next), segs[j].src)
            })
            .filter(|(lo, hi, _)| lo < hi)
            .collect();
        let has_old = pieces.iter().any(|(_, _, src)| matches!(src, Src::Old(..)));
        let written = pieces.iter().filter_map(|(lo, hi, src)| match src {
            Src::Text(stmt) | Src::Import(stmt) => Some((base + lo - start, base + hi - start, *stmt)),
            Src::Old(..) => None,
        });
        written.filter(|_| has_old).collect()
    }
}

impl Map {
    /// The parts of the old tokens and comment units of one file: for each unit that an edit
    /// changes only in part (the smallest edit that holds it does not hold all of it), each
    /// edit that holds a part of it, with that part.
    pub(crate) fn old_parts(&self, path: &str) -> Vec<Part> {
        let (Some(src), Some(edits)) = (self.old.get(path), self.edits.get(path)) else {
            return Vec::new();
        };
        let tokens = src.tokens.toks.iter().map(|tok| (tok.start, tok.end));
        let mut parts: Vec<Part> = tokens
            .chain(src.tokens.comment_units())
            .flat_map(|unit| Map::unit_edits(edits, unit))
            .collect();
        parts.sort_unstable();
        parts.dedup();
        parts
    }

    /// The parts of one old unit from `start` to `end` that edits change, when the smallest
    /// edit that holds a byte of it does not hold all of it.
    fn unit_edits(edits: &[Range], (start, end): (usize, usize)) -> Vec<Part> {
        let holds = |edit: &&Range| edit.0 < end && start < edit.1;
        let whole = |edit: &Range| edit.0 <= start && end <= edit.1;
        let partial = edits
            .iter()
            .filter(holds)
            .min_by_key(|edit| edit.1 - edit.0)
            .is_some_and(|edit| !whole(edit));
        let parts = edits.iter().filter(holds).filter(|edit| !whole(edit));
        let parts = parts.map(|edit| (start.max(edit.0), end.min(edit.1), edit.2));
        parts.filter(|(lo, hi, _)| partial && lo < hi).collect()
    }
}
