//! The lines of a pair as data: each line of its old side and of its new side as kept, changed,
//! added, or removed, as the review view prints them.
//!
//! The rule: the lines of a side run from the line of the first byte of its first element to the
//! line of the last byte of its last element. The line diff of the view aligns the two runs: an
//! old line and a new line are kept when their texts are equal with no spaces at the start and
//! the end, each old token of the new line (kept, moved, or copied) comes from the old line, and
//! each old token of the old line that stays has its image on the new line. So a line of a moved
//! pair is kept, changed, added, or removed only by the statements, never by an equal text
//! elsewhere in the pair. In each run of lines that are
//! not kept, the removed lines and the added lines pair in order as changed lines; the lines
//! that are left are removed or added.

use crate::files::Files;
use crate::pairlist::{Pair, Place};
use crate::pairs::Pairs;
use crate::trace::{Carry, Prov};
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
    /// The pairs, for the tokens of each line.
    pub(crate) pairs: &'a Pairs,
}

impl PairLines<'_> {
    /// The lines of a pair.
    pub(crate) fn of(&self, pair: &Pair) -> Vec<PairLine> {
        let (a, a0) = PairLines::side(self.old, &pair.old);
        let (b, b0) = PairLines::side(self.new, &pair.new);
        let diff = LineDiff {
            old: (&a, a0),
            new: (&b, b0),
            files: (
                pair.old.first().map_or("", |place| place.file.as_str()),
                pair.new.first().map_or("", |place| place.file.as_str()),
            ),
        };
        let mut walk = Walk {
            old: a0,
            run: (Vec::new(), Vec::new()),
            lines: Vec::new(),
        };
        let (ofile, nfile) = diff.files;
        let same = |ol: usize, nl: usize| self.pairs.same_line((ofile, ol), (nfile, nl));
        diff.ops_by(same).into_iter().for_each(|(sign, number, _)| walk.step(sign, number));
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

impl Pairs {
    /// True if no token starts on a line of a file of the map (a plain comment, a blank line).
    pub(crate) fn no_tokens(&self, old: bool, file: &str, line: usize) -> bool {
        let src = if old { self.map.old.get(file) } else { self.map.new.get(file) };
        src.is_some_and(|src| src.tokens.line_toks(line).is_empty())
    }

    /// True if a line holds tokens and a statement writes or removes none of them: each old
    /// token of an old line has an image, each token of a new line is an old token. A `,` does
    /// not count (a list keeps or drops its end separator). Such a line is kept at a different
    /// place (a move, a wrap, an unwrap).
    pub(crate) fn line_carried(&self, old: bool, file: &str, line: usize) -> bool {
        let (src, images, provs) = if old {
            (self.map.old.get(file), self.map.images.get(file), None)
        } else {
            (self.map.new.get(file), None, self.map.toks.get(file))
        };
        let Some(src) = src else {
            return false;
        };
        let mut toks = src.tokens.line_toks(line).peekable();
        toks.peek().is_some()
            && toks.all(|k| match (images, provs) {
                (Some(images), _) => images.0.get(k).is_some_and(Option::is_some) || src.tokens.toks[k].text == ",",
                (_, Some(provs)) => matches!(provs.0.get(k), Some(Prov::Old { .. } | Prov::Free)),
                _ => false,
            })
    }

    /// True if an old line and a new line can be the same line: each old token that starts on
    /// the new line (kept, moved, or copied) comes from the old line, and each token of the old
    /// line with an image has it on the new line (for a copy the image is the original, so only
    /// the first rule holds). A token that a statement writes or removes can be on either (the
    /// equal texts decide). Lines of a file that the map does not read can be the same.
    pub(crate) fn same_line(&self, (ofile, ol): (&str, usize), (nfile, nl): (&str, usize)) -> bool {
        let (Some(old), Some(new), Some(provs), Some(images)) = (
            self.map.old.get(ofile),
            self.map.new.get(nfile),
            self.map.toks.get(nfile),
            self.map.images.get(ofile),
        ) else {
            return true;
        };
        let old_line = |k: usize| old.tokens.line(old.tokens.toks[k].start);
        let new_line = |k: usize| new.tokens.line(new.tokens.toks[k].start);
        let mut copy = false;
        let sources = new.tokens.line_toks(nl).all(|k| match provs.0.get(k) {
            Some(Prov::Old { file, index, carry }) => {
                copy |= matches!(carry, Carry::Copy(_));
                file == ofile && old_line(*index) == ol
            }
            _ => true,
        });
        let images = || {
            old.tokens.line_toks(ol).all(|k| {
                images
                    .0
                    .get(k)
                    .and_then(Option::as_ref)
                    .is_none_or(|(file, tok)| file == nfile && new_line(*tok) == nl)
            })
        };
        sources && (copy || images())
    }
}
