//! The statement of each changed line of the review view.
//!
//! - The writers of a line: each statement that writes or removes a token that starts on the
//!   line or a plain comment unit on the line. A move or a copy carries a line and does not
//!   write it: an inner statement of a move writes the lines that it changes.
//! - The statements of a changed line: its writers among the statements of the smallest units
//!   (see `viewplan.rs`) whose side holds the line; with no such writer, the statements of those
//!   units (the name of a copy changes the line of the old head that a different statement
//!   writes; the moved `}` of a removed `let` prints with its moved `match`); with no such unit,
//!   its writers. The smallest unit that holds a line prints it.
//! - A changed line prints under the first of its statements in the order of the view. A line
//!   with no statement prints under the first unit that shows it.
//! - A block that prints the lines of more than one statement gives each changed line the
//!   marks of its statements (`[14][22]`). A later statement of a line that prints under a
//!   different statement says where: `see [14]: FILE:LINE`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::intent::Entry;
use crate::pairs::{At, Pairs};
use crate::trace::Prov;
use crate::viewcover::SideLine;
use crate::viewlines::Line;
use crate::viewplan::Plan;

/// The statements of each changed line, and the statement that prints it.
#[derive(Default)]
pub(crate) struct LineStmts {
    /// The statements that change each changed line.
    pub(crate) of: BTreeMap<SideLine, BTreeSet<usize>>,
    /// The statement under which each changed line prints.
    pub(crate) target: BTreeMap<SideLine, usize>,
    /// The place of each statement in the order of the view.
    pub(crate) order: BTreeMap<usize, usize>,
    /// The changed lines that a statement writes or removes a token or a comment of.
    pub(crate) written: BTreeSet<SideLine>,
}

impl LineStmts {
    /// The statements of each changed line of `lines`, and its target.
    pub(crate) fn of(pairs: &Pairs, plan: &Plan, entries: &[Entry], lines: &BTreeSet<SideLine>) -> LineStmts {
        let mut stmts = Vec::new();
        Entry::stmts(entries, &mut stmts);
        let order: BTreeMap<usize, usize> = stmts.iter().enumerate().map(|(k, stmt)| (stmt.id, k)).collect();
        let files: BTreeSet<(bool, &String)> = lines.iter().map(|(old, file, _)| (*old, file)).collect();
        let comment_lines: BTreeMap<(bool, &String), BTreeMap<usize, Vec<usize>>> = files
            .into_iter()
            .filter_map(|(old, file)| {
                let src = if old { pairs.map.old.get(file) } else { pairs.map.new.get(file) }?;
                let units = src.tokens.comment_units();
                let lines = units
                    .iter()
                    .enumerate()
                    .flat_map(|(k, (start, end))| (src.tokens.line(*start)..=src.tokens.line(*end - 1)).map(move |line| (line, k)));
                let by_line = lines.fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<usize>>, (line, k)| {
                    map.entry(line).or_default().push(k);
                    map
                });
                Some(((old, file), by_line))
            })
            .collect();
        let writers: BTreeMap<&SideLine, BTreeSet<usize>> = lines
            .iter()
            .map(|line| {
                let comments = comment_lines.get(&(line.0, &line.1)).and_then(|map| map.get(&line.2));
                (line, LineStmts::line(pairs, line, comments.map_or(&[][..], Vec::as_slice)))
            })
            .collect();
        let holders = LineStmts::holders(pairs, plan, lines);
        let written = writers
            .iter()
            .filter(|(_, own)| !own.is_empty())
            .map(|(line, _)| (*line).clone())
            .collect();
        let of: BTreeMap<SideLine, BTreeSet<usize>> = writers
            .into_iter()
            .map(|(line, own)| {
                let held = holders.get(line).cloned().unwrap_or_default();
                let both: BTreeSet<usize> = own.intersection(&held).copied().collect();
                let stmts = [both, held, own].into_iter().find(|set| !set.is_empty()).unwrap_or_default();
                (line.clone(), stmts)
            })
            .filter(|(_, stmts)| !stmts.is_empty())
            .collect();
        let target = of
            .iter()
            .filter_map(|(line, stmts)| Some((line.clone(), *stmts.iter().min_by_key(|stmt| order.get(*stmt))?)))
            .collect();
        LineStmts { of, target, order, written }
    }

    /// The writers of one line: the statements that write or remove its tokens and the comment
    /// units `comments` on it. A move or a copy that carries a token does not change it.
    fn line(pairs: &Pairs, (old, file, line): &SideLine, comments: &[usize]) -> BTreeSet<usize> {
        let stmts: Vec<Option<usize>> = if *old {
            let (Some(src), Some(dels)) = (pairs.map.old.get(file), pairs.map.deleters.get(file)) else {
                return BTreeSet::new();
            };
            let toks = src.tokens.line_toks(*line).map(|k| dels.0[k]);
            toks.chain(comments.iter().map(|k| dels.1[*k])).collect()
        } else {
            let (Some(src), Some(provs)) = (pairs.map.new.get(file), pairs.map.toks.get(file)) else {
                return BTreeSet::new();
            };
            let made = |prov: &Prov| match prov {
                Prov::Made(stmt) => Some(*stmt),
                _ => None,
            };
            let toks = src.tokens.line_toks(*line).map(|k| made(&provs.0[k]));
            toks.chain(comments.iter().map(|k| made(&provs.1[*k]))).collect()
        };
        stmts.into_iter().flatten().filter(|stmt| *stmt != 0).collect()
    }

    /// The statements of the smallest units (by their count of lines) that hold each line of
    /// `lines` on its side.
    fn holders(pairs: &Pairs, plan: &Plan, lines: &BTreeSet<SideLine>) -> BTreeMap<SideLine, BTreeSet<usize>> {
        let units = plan
            .stmts
            .iter()
            .enumerate()
            .filter_map(|(i, stmts)| Some((&pairs.records[i], stmts.as_ref()?)));
        let held = units.flat_map(|(record, stmts)| {
            let sides = [(true, &record.old), (false, &record.new)];
            sides.into_iter().flat_map(move |(old, run)| {
                let span = LineStmts::run_lines(pairs, run, old);
                let size = span.len();
                span.into_iter().map(move |(file, line)| ((old, file, line), size, stmts))
            })
        });
        let smallest = held.filter(|(line, _, _)| lines.contains(line)).fold(
            BTreeMap::new(),
            |mut map: BTreeMap<SideLine, (usize, BTreeSet<usize>)>, (line, size, stmts)| {
                let entry = map.entry(line).or_insert((size, BTreeSet::new()));
                if size < entry.0 {
                    *entry = (size, BTreeSet::new());
                }
                if size == entry.0 {
                    entry.1.extend(stmts);
                }
                map
            },
        );
        smallest.into_iter().map(|(line, (_, stmts))| (line, stmts)).collect()
    }

    /// The lines of a run of elements of one side: from the line of its first token to the line
    /// of its last token.
    pub(crate) fn run_lines(pairs: &Pairs, run: &[At], old: bool) -> Vec<(String, usize)> {
        let (Some((file, first)), Some((_, last))) = (run.first(), run.last()) else {
            return Vec::new();
        };
        let (els, src) = if old {
            (&pairs.old_els[file], &pairs.map.old[file])
        } else {
            (&pairs.new_els[file], &pairs.map.new[file])
        };
        let (a, b) = (&els.list[*first], &els.list[*last]);
        (src.tokens.line(a.start)..=src.tokens.line(b.end - 1))
            .map(|line| (file.clone(), line))
            .collect()
    }

    /// The marks of the lines of a block: for each line, its statements in the order of the
    /// view, when the changed lines of the block have more than one statement; else none.
    pub(crate) fn marks(&self, lines: &[Line]) -> Vec<String> {
        let of = |line: &Line| match line {
            Line::Code(sign, spot, _) if *sign != ' ' => self.of.get(&(*sign == '-', spot.file.clone(), spot.line)),
            _ => None,
        };
        let all: BTreeSet<usize> = lines.iter().filter_map(of).flatten().copied().collect();
        if all.len() < 2 {
            return Vec::new();
        }
        lines
            .iter()
            .map(|line| {
                let mut stmts: Vec<usize> = of(line).into_iter().flatten().copied().collect();
                stmts.sort_by_key(|stmt| self.order.get(stmt));
                stmts.iter().fold(String::new(), |mut text, stmt| {
                    let _ = write!(text, "[{stmt}]");
                    text
                })
            })
            .collect()
    }

    /// True if a changed line prints under statement `stmt`: its target is `stmt`, or it has
    /// no target.
    pub(crate) fn mine(&self, line: &SideLine, stmt: Option<usize>) -> bool {
        self.target.get(line).is_none_or(|target| Some(*target) == stmt)
    }
}
