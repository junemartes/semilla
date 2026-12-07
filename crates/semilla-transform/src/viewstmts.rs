//! The writers of each changed line of the review view, and the order of the statements.
//!
//! - The writers of a line: each statement that writes or removes a token that starts on the
//!   line or a plain comment unit on the line. A move or a copy carries a line and does not
//!   write it: an inner statement of a move writes the lines that it changes.

use std::collections::{BTreeMap, BTreeSet};

use crate::intent::Entry;
use crate::pairs::Pairs;
use crate::trace::Prov;
use crate::viewcover::SideLine;

/// The statements of each changed line, and the statement that prints it.
#[derive(Default)]
pub(crate) struct LineStmts {
    /// The place of each statement in the order of the view.
    pub(crate) order: BTreeMap<usize, usize>,
    /// The statements that write or remove a token or a comment unit of a changed line.
    pub(crate) writers: BTreeSet<usize>,
}

impl LineStmts {
    /// The statements of each changed line of `lines`, and its target.
    pub(crate) fn of(pairs: &Pairs, entries: &[Entry], lines: &BTreeSet<SideLine>) -> LineStmts {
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
        let all_writers = writers.values().flatten().copied().collect();
        LineStmts { order, writers: all_writers }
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
}
