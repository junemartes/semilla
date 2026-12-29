//! The places of the lines of the review view: six properties of the review data, by the
//! origins of the tokens (the statement that removes each old token and comment unit, and the
//! statement that makes each new one).
//!
//! - P1 (`foreign`): a line with a `-` or a `+` under statement S (a line of code, or a line
//!   that a fold or a note of equal lines counts) holds a token or a comment unit that S
//!   removes (an old line) or makes (a new line). A token over more than one line is on each
//!   of its lines. A line with no token and no origin is layout (an empty line, a line of a
//!   file that is not Rust): P1 does not read it unless a data hunk claims or displays it.
//! - P2 (`unshown`): each statement that removes or makes a token or a comment unit shows each
//!   line of it that is a line of the text diff with a sign (as code, or in a fold or a note of
//!   equal lines). A token on one line always shows, as its line can only move.
//! - P3 (`twice`): under one statement, no line of a side prints two times as code (a kept
//!   line is a line of the new side).
//! - P4 (`heads`): the head of a statement does not print again below it: at most
//!   `HEAD_AGAIN` lines of the head are in a line of code below it.
//! - P5 (`order`): in each block, the lines of each side of one file print in the order of
//!   their numbers (a kept line is a line of the new side).
//! - P6 (`counts`): the counts of the head of a statement are its lines with a sign: the old
//!   lines (`removed`, `changed -A`) and the new lines (`new`, `changed +B`).

use semilla_syntax::lang::marks;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::datalines::DataView;
use crate::holes::Context;
use crate::pairs::Pairs;
use crate::review::Review;
use crate::source::Source;
use crate::tokparts::Part;
use crate::trace::Prov;
use crate::viewcover::{Cover, SideLine};
use crate::viewdata::{LineSide, ReviewData, ReviewLine};
use crate::vieworder::LineOrder;

/// The result of the six properties of the places of the view lines.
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
    /// P5: the lines that print in a block after a line of the same side and file with a
    /// greater number, with their statement (see `vieworder.rs`).
    pub order: Vec<(usize, SideLine)>,
    /// P6: the statements whose head counts other old or new lines than the lines with a sign
    /// below it (as code, or in a fold or a note of equal lines).
    pub counts: Vec<usize>,
}

/// The statements that remove or make a token or a comment unit of each line: by the lines
/// of the whole token (`spans`) and by its lines with a sign (`signed`). A token or a comment unit
/// that statements change only in part counts as its parts (see `tokparts.rs`): each part is
/// on the lines of the part, with the statement of the part.
#[derive(Default)]
pub(crate) struct Origins {
    pub(crate) spans: BTreeMap<SideLine, BTreeSet<usize>>,
    pub(crate) signed: BTreeMap<SideLine, BTreeSet<usize>>,
    /// The byte ranges of each line that a statement removes or makes, with the statement:
    /// the start and the end of the range in the text of the line.
    pub(crate) cols: BTreeMap<SideLine, Vec<(usize, usize, usize)>>,
}

/// One file of a side, with the lines of the text diff of the two trees.
struct FileSide<'a> {
    old: bool,
    file: &'a str,
    src: &'a Source,
    diffed: &'a BTreeSet<SideLine>,
}

impl FileSide<'_> {
    fn line(&self, number: usize) -> SideLine {
        (self.old, self.file.to_string(), number)
    }

    /// The lines that show a changed text that starts on line `first`: its lines in the text
    /// diff that are not empty. A text on one line always shows, as its line can only move.
    fn changed_lines(&self, first: usize, text: &str) -> Vec<usize> {
        let lines = text.split('\n').enumerate().filter(|(_, piece)| !piece.trim().is_empty());
        let one_line = !text.trim().contains('\n');
        lines
            .map(|(k, _)| first + k)
            .filter(|line| one_line || self.diffed.contains(&self.line(*line)))
            .collect()
    }
}

/// The lines of one statement in the review data: the lines with a sign, and the count of
/// each line of code.
#[derive(Default)]
pub(crate) struct Shown {
    pub(crate) signed: BTreeSet<SideLine>,
    code: BTreeMap<SideLine, usize>,
}

impl ViewPlaces {
    /// Checks the displayed places against token origins and the accepted data hunk coordinates.
    pub(crate) fn of(review: &Review<'_>, data: &ReviewData) -> ViewPlaces {
        let diffed = Cover { review }.text_diff_lines();
        let origins = Origins::of(review.pairs, &review.context(), &diffed);
        let data_stmts: BTreeSet<_> = review
            .pairs
            .data_lines
            .values()
            .flatten()
            .flat_map(|(_, _, parts)| parts.iter().map(|p| p.2))
            .collect();
        let shown = Shown::of(data);
        let foreign = shown
            .iter()
            .flat_map(|(stmt, lines)| lines.signed.iter().map(move |line| (*stmt, line.clone())))
            .filter(|(stmt, line)| !origins.spans.get(line).is_some_and(|stmts| stmts.contains(stmt)))
            .filter(|(stmt, line)| data_stmts.contains(stmt) || origins.spans.contains_key(line) || ViewPlaces::has_tokens(review.pairs, line))
            .collect();
        let unshown = origins
            .signed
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
            .clone()
            .filter(|stmt| stmt.head_again() > crate::viewhead::HEAD_AGAIN)
            .map(|stmt| stmt.number)
            .collect();
        let sums = statements.clone().fold(BTreeMap::new(), |mut sums: BTreeMap<usize, [usize; 4]>, stmt| {
            let [new, removed, old, changed_new] = stmt.shown_lines();
            let (head_old, head_new) = stmt.head_lines();
            let sum = sums.entry(stmt.number).or_default();
            *sum = [sum[0] + removed + old, sum[1] + new + changed_new, head_old, head_new];
            sums
        });
        let counts = sums
            .into_iter()
            .filter(|(_, sum)| sum[0] != sum[2] || sum[1] != sum[3])
            .map(|(stmt, _)| stmt)
            .collect();
        let blocks = statements.flat_map(|stmt| stmt.blocks.iter().map(move |block| (stmt.number, block)));
        let order = blocks
            .flat_map(|(stmt, block)| LineOrder::disorder(block).into_iter().map(move |line| (stmt, line)))
            .collect();
        ViewPlaces {
            foreign,
            unshown,
            twice,
            heads,
            order,
            counts,
        }
    }

    /// True if a line of a source file has the start of a token. A line with no token and no
    /// origin (an empty line, a line of a file that is not source code) is layout: P1 does not read it.
    fn has_tokens(pairs: &Pairs, (old, file, line): &SideLine) -> bool {
        let src = if *old { pairs.map.old.get(file) } else { pairs.map.new.get(file) };
        src.is_some_and(|src| src.tokens.line_code(*line).next().is_some())
    }

    /// True when all six placement properties hold.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.foreign.is_empty()
            && self.unshown.is_empty()
            && self.twice.is_empty()
            && self.heads.is_empty()
            && self.order.is_empty()
            && self.counts.is_empty()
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
            "view places: {} not changed by their statement{}, {} not shown under their statement{}, {} printed two times{}, {} heads printed again{}, {} out of the order of the file{}, {} heads with other counts than their lines{}",
            self.foreign.len(),
            first(&self.foreign),
            self.unshown.len(),
            first(&self.unshown),
            self.twice.len(),
            first(&self.twice),
            self.heads.len(),
            self.heads.first().map_or_else(String::new, |stmt| format!(" (first: [{stmt}])")),
            self.order.len(),
            first(&self.order),
            self.counts.len(),
            self.counts.first().map_or_else(String::new, |stmt| format!(" (first: [{stmt}])"))
        );
        out
    }
}

impl Origins {
    /// The origins of the tokens of the pairs `pairs`, with the context of each statement left
    /// out (see [`Context`]): a token that a statement writes on its two sides with equal text
    /// at its place has no statement here. A token over more than one line that a statement
    /// changes to one token keeps the statement only on its lines between the lines that are
    /// equal at its start and at its end.
    pub(crate) fn of(pairs: &Pairs, context: &Context, diffed: &BTreeSet<SideLine>) -> Origins {
        let mut lines = Lines::of(pairs, context);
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
        let mut origins = old.chain(new).fold(Origins::default(), |mut origins, (side, file, src, toks, comments)| {
            let parts = pairs.map.parts.get(&(side, file.clone())).map_or(&[][..], Vec::as_slice);
            let toks = lines.own(side, file, src, (toks, parts));
            let side = FileSide {
                old: side,
                file,
                src,
                diffed,
            };
            origins.add(&side, (&toks, &comments), parts);
            origins
        });
        for (path, lines) in &pairs.data_lines {
            origins.data_lines(DataView::old_path(&pairs.renames, path), path, lines);
        }
        origins
    }

    /// The replay records each statement's byte ranges independently of the view.
    fn data_lines(&mut self, from: &str, path: &str, lines: &crate::datalines::DataLines) {
        for (old, index, parts) in lines {
            self.data_line((from, path), *old, *index, parts);
        }
    }

    fn data_line(&mut self, (from, path): (&str, &str), old: bool, index: usize, parts: &[Part]) {
        let key = (old, if old { from } else { path }.to_owned(), index + 1);
        let owners: BTreeSet<_> = parts.iter().map(|p| p.2).collect();
        if owners.len() > 1 {
            self.cols.insert(key.clone(), parts.to_vec());
        }
        self.spans.insert(key.clone(), owners.clone());
        self.signed.insert(key, owners);
    }

    /// Adds the statement of each token and each comment unit of one file of a side, and the
    /// statement of each part of a unit that statements change only in part. A token is a
    /// list of byte ranges with their statement.
    fn add(&mut self, side: &FileSide<'_>, (toks, comments): (&[Vec<Part>], &[Option<usize>]), parts: &[Part]) {
        let units = side.src.tokens.comment_units();
        let units = units
            .into_iter()
            .zip(comments)
            .filter_map(|((start, end), stmt)| Some((start, end, (*stmt)?)));
        toks.iter()
            .flatten()
            .copied()
            .chain(units)
            .filter(|(start, end, _)| !Origins::split(parts, (*start, *end)))
            .chain(parts.iter().copied())
            .for_each(|range| self.range(side, range));
    }

    /// True if a part of `parts` (sorted) starts inside the byte range of a unit.
    fn split(parts: &[Part], (start, end): (usize, usize)) -> bool {
        let k = parts.partition_point(|part| part.0 < start);
        parts.get(k).is_some_and(|part| part.0 < end)
    }

    /// Adds the statement of one byte range of a file of a side to the lines of the range.
    /// A mark of the layout is on no line.
    fn range(&mut self, side: &FileSide<'_>, (start, end, stmt): Part) {
        let src = side.src;
        let text = &src.tokens.text[start..end];
        if start < end && text.chars().all(marks::is_mark) {
            return;
        }
        let first = src.tokens.line(start);
        if stmt != 0 {
            side.changed_lines(first, text).into_iter().for_each(|line| {
                self.signed.entry(side.line(line)).or_default().insert(stmt);
            });
            let last = src.tokens.line(end.max(start + 1) - 1);
            (first..=last).for_each(|line| {
                self.spans.entry(side.line(line)).or_default().insert(stmt);
            });
        }
        text.split('\n').enumerate().for_each(|(k, piece)| {
            let lo = if k == 0 { src.tokens.column(start) } else { 0 };
            let cols = self.cols.entry(side.line(first + k)).or_default();
            cols.push((lo, lo + marks::strip(piece).len(), stmt));
        });
    }

    /// True if each character of a line is white space or in a range of statement `stmt` or in a
    /// range with no statement (a token that does not count in the compare).
    pub(crate) fn hold(&self, key: &SideLine, stmt: usize, text: &str) -> bool {
        let ranges = self.cols.get(key).into_iter().flatten();
        let mut held: Vec<(usize, usize)> = ranges
            .filter(|(_, _, owner)| *owner == stmt || *owner == 0)
            .map(|(lo, hi, _)| (*lo, *hi))
            .collect();
        held.sort_unstable();
        let is_blank = |lo: usize, hi: usize| text.get(lo..hi.min(text.len()).max(lo)).is_none_or(|gap| gap.trim().is_empty());
        let end = held.into_iter().try_fold(0, |end, (lo, hi)| is_blank(end, lo).then_some(end.max(hi)));
        end.is_some_and(|end| is_blank(end, text.len()))
    }

    /// The statements that remove or make a token or a part of a token on a line (its changed
    /// tokens, with no context).
    pub(crate) fn owners(&self, key: &SideLine) -> BTreeSet<usize> {
        let ranges = self.cols.get(key).into_iter().flatten();
        ranges
            .filter(|(lo, hi, owner)| *owner != 0 && lo < hi)
            .map(|(_, _, owner)| *owner)
            .collect()
    }

    /// The statements that change a token of a line (see [`Origins::owners`]), in the order of
    /// the statements in the view.
    pub(crate) fn marks(&self, key: &SideLine, order: &BTreeMap<usize, usize>) -> Vec<usize> {
        let mut marks: Vec<usize> = self.owners(key).into_iter().collect();
        marks.sort_by_key(|stmt| order.get(stmt));
        marks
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

/// The context of the statements of an accepted file (see [`Context`]), by side and file: the
/// token indexes of the context, and the changed byte range of each token over more than one
/// line that a statement changes to one token (`None` when no line of the token changes on
/// its side).
struct Lines {
    context: BTreeSet<(bool, String, usize)>,
    ranges: BTreeMap<(bool, String, usize), Option<(usize, usize)>>,
}

/// The changed byte range of a token on its side, if a line of it changes.
type Changed = Option<(usize, usize)>;

impl Lines {
    fn of(pairs: &Pairs, context: &Context) -> Lines {
        let tokens = context.tokens.iter().map(|(old, (file, i))| (*old, file.clone(), *i)).collect();
        let ranges = context.swaps.iter().filter_map(|(old, new)| {
            let (src_old, src_new) = (pairs.map.old.get(&old.0)?, pairs.map.new.get(&new.0)?);
            let (a, b) = (&src_old.tokens.toks[old.1], &src_new.tokens.toks[new.1]);
            let (ranges_old, ranges_new) = Lines::middle((a.start, &a.text), (b.start, &b.text))?;
            Some([((true, old.0.clone(), old.1), ranges_old), ((false, new.0.clone(), new.1), ranges_new)])
        });
        Lines {
            context: tokens,
            ranges: ranges.flatten().collect(),
        }
    }

    /// The byte ranges of the lines of two token texts between their equal first lines and
    /// their equal last lines; `None` when both tokens are on one line.
    fn middle((start_old, old): (usize, &str), (start_new, new): (usize, &str)) -> Option<(Changed, Changed)> {
        let (lines_old, lines_new): (Vec<&str>, Vec<&str>) = (old.split('\n').collect(), new.split('\n').collect());
        if lines_old.len() < 2 && lines_new.len() < 2 {
            return None;
        }
        let least = lines_old.len().min(lines_new.len());
        let head = lines_old.iter().zip(&lines_new).take_while(|(a, b)| a == b).count().min(least);
        let tail = (lines_old.iter().rev().zip(lines_new.iter().rev()))
            .take_while(|(a, b)| a == b)
            .count()
            .min(least - head);
        let range = |start: usize, lines: &[&str]| {
            let starts: Vec<usize> = lines
                .iter()
                .scan(0, |at, line| Some(std::mem::replace(at, *at + line.len() + 1)))
                .collect();
            let end = lines.len() - tail;
            (head < end).then(|| (start + starts[head], start + starts[end - 1] + lines[end - 1].len()))
        };
        Some((range(start_old, &lines_old), range(start_new, &lines_new)))
    }

    /// The ranges of the tokens of one file of a side with their statements: none for a token
    /// of the context, and the changed lines only for a token over more than one line that a
    /// statement changes to one token (when no part of the token splits it).
    fn own(&mut self, old: bool, file: &str, src: &Source, (toks, parts): (Vec<Option<usize>>, &[Part])) -> Vec<Vec<Part>> {
        let tokens = src.tokens.toks.iter().zip(toks).enumerate();
        tokens
            .map(|(i, (tok, stmt))| {
                let key = (old, file.to_string(), i);
                let Some(stmt) = stmt.filter(|_| !self.context.contains(&key)) else {
                    return Vec::new();
                };
                match self.ranges.remove(&key) {
                    Some(range) if !Origins::split(parts, (tok.start, tok.end)) => range.map(|(lo, hi)| (lo, hi, stmt)).into_iter().collect(),
                    _ => vec![(tok.start, tok.end, stmt)],
                }
            })
            .collect()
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
