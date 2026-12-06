//! The places of the lines of the review view: four properties of the review data, by the
//! origins of the tokens (the statement that removes each old token and comment unit, and the
//! statement that makes each new one).
//!
//! - P1 (`foreign`): a line with a `-` or a `+` under statement S (a line of code, or a line
//!   that a fold or a note of equal lines counts) holds a token or a comment unit that S
//!   removes (an old line) or makes (a new line). A token over more than one line is on each
//!   of its lines. A line with no token and no origin is layout (an empty line, a line of a
//!   file that is not Rust): P1 does not read it.
//! - P2 (`unshown`): each statement that removes or makes a token or a comment unit shows the
//!   line where it starts with a sign (as code, or in a fold or a note of equal lines).
//! - P3 (`twice`): under one statement, no line of a side prints two times as code (a kept
//!   line is a line of the new side).
//! - P4 (`heads`): the head of a statement does not print again below it: at most
//!   `HEAD_AGAIN` lines of the head are in a line of code below it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::pairs::Pairs;
use crate::source::Source;
use crate::tokparts::Part;
use crate::trace::Prov;
use crate::viewcover::SideLine;
use crate::viewdata::{LineSide, ReviewData, ReviewLine};

/// The result of the four properties of the places of the view lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewPlaces {
    /// P1: the lines with a sign under a statement that removes or makes no token of them, with
    /// that statement.
    pub foreign: Vec<(usize, SideLine)>,
    /// P2: the lines with a token that a statement removes or makes and that do not show with
    /// a sign under that statement, with that statement.
    pub unshown: Vec<(usize, SideLine)>,
    /// P3: the lines that print two times or more under one statement, with that statement.
    pub twice: Vec<(usize, SideLine)>,
    /// P4: the statements whose head prints again as code below it: more lines of the head
    /// than the limit of the fold are in a line of code below (see `viewhead.rs`).
    pub heads: Vec<usize>,
}

/// The statements that remove or make a token or a comment unit of each line: by the lines
/// of the whole token (`spans`) and by its first line (`starts`). A token or a comment unit
/// that statements change only in part counts as its parts (see `tokparts.rs`): each part is
/// on the lines of the part, with the statement of the part.
#[derive(Default)]
pub(crate) struct Origins {
    pub(crate) spans: BTreeMap<SideLine, BTreeSet<usize>>,
    pub(crate) starts: BTreeMap<SideLine, BTreeSet<usize>>,
    /// The byte ranges of each line that a statement removes or makes, with the statement:
    /// the start and the end of the range in the text of the line.
    pub(crate) cols: BTreeMap<SideLine, Vec<(usize, usize, usize)>>,
}

/// The lines of one statement in the review data: the lines with a sign, and the count of
/// each line of code.
#[derive(Default)]
pub(crate) struct Shown {
    pub(crate) signed: BTreeSet<SideLine>,
    code: BTreeMap<SideLine, usize>,
}

impl ViewPlaces {
    /// The three properties of the review data `data` of the pairs `pairs`.
    pub(crate) fn of(pairs: &Pairs, data: &ReviewData) -> ViewPlaces {
        let origins = Origins::of(pairs);
        let shown = Shown::of(data);
        let foreign = shown
            .iter()
            .flat_map(|(stmt, lines)| lines.signed.iter().map(move |line| (*stmt, line.clone())))
            .filter(|(stmt, line)| !origins.spans.get(line).is_some_and(|stmts| stmts.contains(stmt)))
            .filter(|(_, line)| origins.spans.contains_key(line) || ViewPlaces::has_tokens(pairs, line))
            .collect();
        let unshown = origins
            .starts
            .iter()
            .flat_map(|(line, stmts)| stmts.iter().map(move |stmt| (*stmt, line.clone())))
            .filter(|(stmt, line)| !shown.get(stmt).is_some_and(|lines| lines.signed.contains(line)))
            .collect();
        let twice = shown
            .iter()
            .flat_map(|(stmt, lines)| {
                lines
                    .code
                    .iter()
                    .filter(|(_, count)| **count > 1)
                    .map(move |(line, _)| (*stmt, line.clone()))
            })
            .collect();
        let statements = data.steps.iter().flat_map(|step| &step.statements);
        let heads = statements
            .filter(|stmt| stmt.head_again() > crate::viewhead::HEAD_AGAIN)
            .map(|stmt| stmt.number)
            .collect();
        ViewPlaces {
            foreign,
            unshown,
            twice,
            heads,
        }
    }

    /// True if a line of a Rust file has the start of a token. A line with no token and no
    /// origin (an empty line, a line of a file that is not Rust) is layout: P1 does not read it.
    fn has_tokens(pairs: &Pairs, (old, file, line): &SideLine) -> bool {
        let src = if *old { pairs.map.old.get(file) } else { pairs.map.new.get(file) };
        src.is_some_and(|src| !src.tokens.line_toks(*line).is_empty())
    }

    /// True when the three properties hold.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.foreign.is_empty() && self.unshown.is_empty() && self.twice.is_empty() && self.heads.is_empty()
    }

    /// The line of the command `lines`: `view places: complete`, or the count of each kind of
    /// violation and the first one of each.
    #[must_use]
    pub fn text(&self) -> String {
        let side = |old: bool| if old { "old" } else { "new" };
        let first = |list: &[(usize, SideLine)]| {
            list.first().map_or_else(String::new, |(stmt, (old, file, line))| {
                format!(" (first: [{stmt}] {} {file}:{line})", side(*old))
            })
        };
        if self.complete() {
            return "view places: complete\n".to_string();
        }
        let mut out = String::new();
        let _ = writeln!(
            out,
            "view places: {} not changed by their statement{}, {} not shown under their statement{}, {} printed two times{}, {} heads printed again{}",
            self.foreign.len(),
            first(&self.foreign),
            self.unshown.len(),
            first(&self.unshown),
            self.twice.len(),
            first(&self.twice),
            self.heads.len(),
            self.heads.first().map_or_else(String::new, |stmt| format!(" (first: [{stmt}])"))
        );
        out
    }
}

impl Origins {
    pub(crate) fn of(pairs: &Pairs) -> Origins {
        let old = pairs.map.deleters.iter().filter_map(|(file, dels)| {
            let src = pairs.map.old.get(file)?;
            Some((true, file, src, dels.0.clone(), dels.1.clone()))
        });
        // A token that does not count in the compare (a trailing `,`) has the statement 0: it
        // is in the ranges of its line and in no statement.
        let made = |prov: &Prov| match prov {
            Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
            Prov::Free => Some(0),
            _ => None,
        };
        let new = pairs.map.toks.iter().filter_map(|(file, provs)| {
            let src = pairs.map.new.get(file)?;
            Some((false, file, src, provs.0.iter().map(made).collect(), provs.1.iter().map(made).collect()))
        });
        old.chain(new).fold(Origins::default(), |mut origins, (side, file, src, toks, comments)| {
            let parts = pairs.map.parts.get(&(side, file.clone())).map_or(&[][..], Vec::as_slice);
            origins.add(side, file, src, (&toks, &comments), parts);
            origins
        })
    }

    /// Adds the statement of each token and each comment unit of one file of a side, and the
    /// statement of each part of a unit that statements change only in part.
    fn add(&mut self, old: bool, file: &str, src: &Source, (toks, comments): (&[Option<usize>], &[Option<usize>]), parts: &[Part]) {
        let tokens = src.tokens.toks.iter().map(|tok| (tok.start, tok.end));
        let units = src.tokens.comment_units();
        let ranges = tokens.zip(toks).chain(units.into_iter().zip(comments));
        let split = |(start, end): (usize, usize)| {
            let k = parts.partition_point(|part| part.0 < start);
            parts.get(k).is_some_and(|part| part.0 < end)
        };
        ranges
            .filter_map(|((start, end), stmt)| Some((start, end, (*stmt)?)))
            .filter(|(start, end, _)| !split((*start, *end)))
            .chain(parts.iter().copied())
            .for_each(|range| self.range(old, file, src, range));
    }

    /// Adds the statement of one byte range of a file of a side to the lines of the range.
    fn range(&mut self, old: bool, file: &str, src: &Source, (start, end, stmt): Part) {
        let first = src.tokens.line(start);
        let last = src.tokens.line(end.max(start + 1) - 1);
        if stmt != 0 {
            self.starts.entry((old, file.to_string(), first)).or_default().insert(stmt);
            (first..=last).for_each(|line| {
                self.spans.entry((old, file.to_string(), line)).or_default().insert(stmt);
            });
        }
        let base = src.tokens.text[..start].rfind('\n').map_or(0, |k| k + 1);
        let pieces = src.tokens.text[start..end].split('\n').enumerate();
        pieces.for_each(|(k, piece)| {
            let lo = if k == 0 { start - base } else { 0 };
            let cols = self.cols.entry((old, file.to_string(), first + k)).or_default();
            cols.push((lo, lo + piece.len(), stmt));
        });
    }

    /// True if byte `at` of a line is in a range of statement `stmt` or in a range with no
    /// statement (a token that does not count in the compare).
    pub(crate) fn held(&self, key: &SideLine, stmt: usize, at: usize) -> bool {
        let ranges = self.cols.get(key).into_iter().flatten();
        ranges
            .filter(|(_, _, owner)| *owner == stmt || *owner == 0)
            .any(|(lo, hi, _)| *lo <= at && at < *hi)
    }

    /// The byte ranges of the text of a line that statement `stmt` removes or makes, in order,
    /// with each two ranges that only white space parts joined.
    pub(crate) fn changed(&self, key: &SideLine, stmt: usize, text: &str) -> Vec<(usize, usize)> {
        let mut own: Vec<(usize, usize)> = self
            .cols
            .get(key)
            .into_iter()
            .flatten()
            .filter(|(lo, hi, owner)| *owner == stmt && lo < hi)
            .map(|(lo, hi, _)| (*lo, (*hi).min(text.len())))
            .collect();
        own.sort_unstable();
        own.into_iter().fold(Vec::new(), |mut joined: Vec<(usize, usize)>, (lo, hi)| {
            match joined.last_mut() {
                Some(last) if text.get(last.1..lo).is_some_and(|gap| gap.trim().is_empty()) || lo <= last.1 => last.1 = last.1.max(hi),
                _ => joined.push((lo, hi)),
            }
            joined
        })
    }
}

impl Shown {
    /// The lines of each statement of the review data.
    pub(crate) fn of(data: &ReviewData) -> BTreeMap<usize, Shown> {
        let stmts = data.steps.iter().flat_map(|step| &step.statements);
        stmts
            .map(|stmt| {
                let lines = stmt.blocks.iter().flat_map(|block| &block.lines);
                (stmt.number, lines.fold(Shown::default(), Shown::with))
            })
            .collect()
    }

    fn with(mut self, line: &ReviewLine) -> Shown {
        match line {
            ReviewLine::Code { side, file, line, .. } => {
                let key = (*side == LineSide::Old, file.clone(), *line);
                *self.code.entry(key.clone()).or_default() += 1;
                if *side != LineSide::Both {
                    self.signed.insert(key);
                }
            }
            ReviewLine::Fold { counted, .. } | ReviewLine::Same { counted, .. } => {
                self.signed
                    .extend(counted.iter().map(|(sign, file, line)| (*sign == '-', file.clone(), *line)));
            }
            _ => {}
        }
        self
    }
}
