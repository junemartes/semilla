//! The lines of a pair as data: each line of its old side and of its new side as kept, changed,
//! added, or removed, as the review view prints them.
//!
//! The rule: the lines of a side run from the line of the first byte of its first element to the
//! line of the last byte of its last element. The line diff of the view aligns the two runs
//! (equal lines with no spaces at the start and the end are kept). In each run of lines that are
//! not kept, the removed lines and the added lines pair in order as changed lines; the lines
//! that are left are removed or added.

use crate::files::Files;
use crate::pairlist::{Pair, Place};
use crate::viewlines::LineDiff;

/// The kind of a line of a pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Kept,
    Changed,
    Added,
    Removed,
}

/// One line of a pair: its kind, its old line, and its new line, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairLine {
    pub kind: LineKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
}

/// The two trees of the pairs.
pub(crate) struct PairLines<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
}

impl PairLines<'_> {
    /// The lines of a pair.
    pub(crate) fn of(&self, pair: &Pair) -> Vec<PairLine> {
        let (a, a0) = PairLines::side(self.old, &pair.old);
        let (b, b0) = PairLines::side(self.new, &pair.new);
        let diff = LineDiff {
            old: (&a, a0),
            new: (&b, b0),
        };
        let mut walk = Walk {
            old: a0,
            run: (Vec::new(), Vec::new()),
            lines: Vec::new(),
        };
        diff.ops().into_iter().for_each(|(sign, number, _)| walk.step(sign, number));
        walk.flush();
        walk.lines
    }

    /// The lines of a run that is not kept: the removed and the added lines pair in order.
    fn run((removed, added): (Vec<usize>, Vec<usize>)) -> Vec<PairLine> {
        let count = removed.len().max(added.len());
        (0..count)
            .map(|k| {
                let (old, new) = (removed.get(k).copied(), added.get(k).copied());
                let kind = match (old, new) {
                    (Some(_), Some(_)) => LineKind::Changed,
                    (Some(_), None) => LineKind::Removed,
                    _ => LineKind::Added,
                };
                PairLine { kind, old, new }
            })
            .collect()
    }

    /// The lines of one side and the number of its first line.
    fn side(files: &Files, places: &[Place]) -> (Vec<String>, usize) {
        let (Some(first), Some(last)) = (places.first(), places.last()) else {
            return (Vec::new(), 1);
        };
        let text = files.texts.get(&first.file).map_or("", String::as_str);
        let line = |byte: usize| text.get(..byte).map_or(0, |head| head.matches('\n').count()) + 1;
        // An element has at least one byte, so its last byte is `end - 1`.
        let (lo, hi) = (line(first.bytes.0), line(last.bytes.1.saturating_sub(1)));
        let lines = text.lines().skip(lo - 1).take(hi + 1 - lo).map(str::to_string).collect();
        (lines, lo)
    }
}

/// The walk over the lines of a line diff in the order of a unified diff.
struct Walk {
    /// The number of the next old line.
    old: usize,
    /// The removed lines and the added lines of the open run that is not kept.
    run: (Vec<usize>, Vec<usize>),
    lines: Vec<PairLine>,
}

impl Walk {
    /// One line of the diff: its sign and its number (the new number for a kept line).
    fn step(&mut self, sign: char, number: usize) {
        match sign {
            ' ' => {
                self.flush();
                self.lines.push(PairLine {
                    kind: LineKind::Kept,
                    old: Some(self.old),
                    new: Some(number),
                });
                self.old += 1;
            }
            '-' => {
                self.run.0.push(self.old);
                self.old += 1;
            }
            _ => self.run.1.push(number),
        }
    }

    /// Ends the open run that is not kept.
    fn flush(&mut self) {
        let run = std::mem::take(&mut self.run);
        self.lines.extend(PairLines::run(run));
    }
}
