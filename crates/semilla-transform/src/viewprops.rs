//! The places of the lines of the review view: three properties of the review data, by the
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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::pairs::Pairs;
use crate::source::Source;
use crate::trace::Prov;
use crate::viewcover::SideLine;
use crate::viewdata::{LineSide, ReviewData, ReviewLine};

/// The result of the three properties of the places of the view lines.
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
}

/// The statements that remove or make a token or a comment unit of each line: by the lines
/// of the whole token (`spans`) and by its first line (`starts`).
#[derive(Default)]
pub(crate) struct Origins {
    pub(crate) spans: BTreeMap<SideLine, BTreeSet<usize>>,
    pub(crate) starts: BTreeMap<SideLine, BTreeSet<usize>>,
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
        ViewPlaces { foreign, unshown, twice }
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
        self.foreign.is_empty() && self.unshown.is_empty() && self.twice.is_empty()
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
            "view places: {} not changed by their statement{}, {} not shown under their statement{}, {} printed two times{}",
            self.foreign.len(),
            first(&self.foreign),
            self.unshown.len(),
            first(&self.unshown),
            self.twice.len(),
            first(&self.twice)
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
        let made = |prov: &Prov| match prov {
            Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
            _ => None,
        };
        let new = pairs.map.toks.iter().filter_map(|(file, provs)| {
            let src = pairs.map.new.get(file)?;
            Some((false, file, src, provs.0.iter().map(made).collect(), provs.1.iter().map(made).collect()))
        });
        old.chain(new).fold(Origins::default(), |mut origins, (side, file, src, toks, comments)| {
            origins.add(side, file, src, (&toks, &comments));
            origins
        })
    }

    /// Adds the statement of each token and each comment unit of one file of a side.
    fn add(&mut self, old: bool, file: &str, src: &Source, (toks, comments): (&[Option<usize>], &[Option<usize>])) {
        let tokens = src.tokens.toks.iter().map(|tok| (tok.start, tok.end));
        let units = src.tokens.comment_units();
        let ranges = tokens.zip(toks).chain(units.into_iter().zip(comments));
        ranges
            .filter_map(|((start, end), stmt)| Some((start, end, (*stmt)?)))
            .filter(|(_, _, stmt)| *stmt != 0)
            .for_each(|(start, end, stmt)| {
                let first = src.tokens.line(start);
                let last = src.tokens.line(end.max(start + 1) - 1);
                self.starts.entry((old, file.to_string(), first)).or_default().insert(stmt);
                (first..=last).for_each(|line| {
                    self.spans.entry((old, file.to_string(), line)).or_default().insert(stmt);
                });
            });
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
