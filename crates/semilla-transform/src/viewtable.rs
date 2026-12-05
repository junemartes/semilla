//! Tables of literals in the review view. A table is a bracket group (an array, or the input
//! of a macro call) whose elements are each one literal (with an optional `-`), with at least
//! `TABLE_MIN` elements on at least 2 lines between its open line and its close line.
//!
//! - In new or removed code, the lines between the open line and the close line of a table
//!   are one line: the count of its elements and its first elements.
//! - The view folds the tables of a side only when it folds the new or the removed code of that
//!   side (see `ViewFold`): by default only removed tables fold.
//! - In a changed pair, the n-th table of the old side and the n-th table of the new side are
//!   one line: the two counts, the count of the elements that differ, and the first of them
//!   (by an alignment of equal elements).

use std::collections::{BTreeMap, BTreeSet};

use crate::lex::{Class, Tokens};
use crate::pairs::{At, Lcs, Record};
use crate::review::View;
use crate::viewlines::{Line, Spot};

/// The fewest elements of a table.
const TABLE_MIN: usize = 16;

/// The most elements of a table that a note names.
const FIRST: usize = 3;

/// The largest product of the element counts that the alignment of two tables compares.
const ALIGN_LIMIT: usize = 1_000_000;

/// A table of literals: the first and the last line that the view folds, and its elements.
pub(crate) struct Table {
    lines: (usize, usize),
    elements: Vec<String>,
}

impl Table {
    /// The table whose open delimiter is token `k`.
    fn of(tokens: &Tokens, k: usize) -> Option<Table> {
        let end = tokens.tree_end[k];
        let inner = tokens.toks.get(k + 1..end.checked_sub(1)?)?;
        let elements: Option<Vec<String>> = inner
            .split(|tok| tok.text == ",")
            .filter(|part| !part.is_empty())
            .map(|part| match part {
                [lit] if Table::literal(lit) => Some(lit.text.clone()),
                [sign, lit] if sign.text == "-" && Table::literal(lit) => Some(format!("-{}", lit.text)),
                _ => None,
            })
            .collect();
        let elements = elements?;
        let (open, close) = (tokens.line(tokens.toks[k].start), tokens.line(tokens.toks[end - 1].start));
        (elements.len() >= TABLE_MIN && close >= open + 3).then_some(Table {
            lines: (open + 1, close - 1),
            elements,
        })
    }

    fn literal(tok: &crate::lex::Tok) -> bool {
        let first = tok.text.chars().next().unwrap_or(' ');
        tok.class == Class::Word
            && (matches!(tok.text.as_str(), "true" | "false")
                || first.is_ascii_digit()
                || first == '"'
                || first == '\''
                || tok.text.starts_with("b'")
                || tok.text.starts_with("b\"")
                || tok.text.starts_with("r\"")
                || tok.text.starts_with("r#"))
    }

    fn holds(&self, line: usize) -> bool {
        (self.lines.0..=self.lines.1).contains(&line)
    }

    /// The first elements, each in backquotes.
    fn first(&self) -> String {
        let more = if self.elements.len() > FIRST { ", …" } else { "" };
        let first: Vec<String> = self.elements.iter().take(FIRST).map(|e| format!("`{e}`")).collect();
        format!("{}{more}", first.join(", "))
    }

    /// The count of the elements that differ between two tables, and the first of them.
    fn differ(&self, new: &Table) -> (usize, Vec<String>) {
        let (a, b) = (&self.elements, &new.elements);
        let matched = if a.len() * b.len() <= ALIGN_LIMIT {
            Lcs { k: a.len(), m: b.len() }.run(|i, j| a[i] == b[j])
        } else {
            (0..a.len().min(b.len())).filter(|i| a[*i] == b[*i]).map(|i| (i, i)).collect()
        };
        let ends = matched.iter().copied().chain(std::iter::once((a.len(), b.len())));
        let starts = std::iter::once((0, 0)).chain(matched.iter().map(|(i, j)| (i + 1, j + 1)));
        let gaps: Vec<((usize, usize), (usize, usize))> = starts.zip(ends).filter(|(from, to)| from.0 < to.0 || from.1 < to.1).collect();
        let count = gaps.iter().map(|(from, to)| (to.0 - from.0).max(to.1 - from.1)).sum();
        let shown = gaps
            .iter()
            .flat_map(|(from, to)| {
                let span = (to.0 - from.0).max(to.1 - from.1);
                (0..span).map(move |d| {
                    (
                        a.get(from.0 + d).filter(|_| from.0 + d < to.0),
                        b.get(from.1 + d).filter(|_| from.1 + d < to.1),
                        from.1 + d + 1,
                    )
                })
            })
            .take(FIRST)
            .map(|(x, y, at)| match (x, y) {
                (Some(x), Some(y)) => format!("`{x}` -> `{y}` (element {at})"),
                (Some(x), None) => format!("`{x}` removed (element {at})"),
                (_, y) => format!("`{}` added (element {at})", y.map_or("", String::as_str)),
            })
            .collect();
        (count, shown)
    }
}

impl View<'_> {
    /// The tables of the elements of one side.
    fn tables(&self, run: &[At], old: bool) -> Vec<Table> {
        let pairs = self.review.pairs;
        run.iter()
            .flat_map(|(file, i)| {
                let el = if old {
                    &pairs.old_els[file].list[*i]
                } else {
                    &pairs.new_els[file].list[*i]
                };
                let tokens = if old { &pairs.map.old[file].tokens } else { &pairs.map.new[file].tokens };
                (el.lo..el.hi)
                    .filter(|k| matches!(tokens.toks[*k].text.as_str(), "[" | "(" | "{"))
                    .filter_map(|k| Table::of(tokens, k))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The lines of a new or a removed node with each table as one line.
    pub(crate) fn fold_tables(&self, lines: Vec<Line>, at: &At, old: bool) -> Vec<Line> {
        let tables = self.tables(std::slice::from_ref(at), old);
        let notes: Vec<(&Table, String)> = tables
            .iter()
            .map(|table| {
                let (a, b) = table.lines;
                (
                    table,
                    format!("… table of {} literals, lines {a}-{b}: {}", table.elements.len(), table.first()),
                )
            })
            .collect();
        // The lines of a pair inside the node are lines of the other side: they keep their sign.
        let none = Vec::new();
        let (olds, news) = if old { (&notes, &none) } else { (&none, &notes) };
        View::fold(lines, olds, news)
    }

    /// The changed lines of a pair with the n-th table of each side as one line.
    pub(crate) fn fold_pair_tables(&self, lines: Vec<Line>, record: &Record) -> Vec<Line> {
        let (old, new) = (self.tables(&record.old, true), self.tables(&record.new, false));
        let notes: Vec<String> = old
            .iter()
            .zip(&new)
            .map(|(a, b)| {
                let (count, first) = a.differ(b);
                format!(
                    "… table, lines {}-{} -> {}-{}: {} -> {} elements, {count} differ: {}",
                    a.lines.0,
                    a.lines.1,
                    b.lines.0,
                    b.lines.1,
                    a.elements.len(),
                    b.elements.len(),
                    first.join(", ")
                )
            })
            .collect();
        let take = |side: bool, count: usize| if self.fold.folds(side) { count } else { 0 };
        let olds: Vec<(&Table, String)> = old.iter().zip(notes.iter().cloned()).take(take(true, old.len())).collect();
        let news: Vec<(&Table, String)> = new.iter().zip(notes).take(take(false, new.len())).collect();
        View::fold(lines, &olds, &news)
    }

    /// The lines with each code line inside a table left out, and the note of the table at
    /// the place of its first left out line; the note counts the lines that it leaves out. A
    /// `-` line is on the old side, each other line on the new side.
    fn fold(lines: Vec<Line>, olds: &[(&Table, String)], news: &[(&Table, String)]) -> Vec<Line> {
        let note_of = |line: &Line| {
            let Line::Code(sign, spot, _) = line else {
                return None;
            };
            let side = if *sign == '-' { olds } else { news };
            side.iter().find(|(table, _)| table.holds(spot.line)).map(|(_, note)| note.clone())
        };
        let notes: Vec<Option<String>> = lines.iter().map(note_of).collect();
        let spots = lines
            .iter()
            .zip(&notes)
            .fold(BTreeMap::new(), |mut map: BTreeMap<String, Vec<(char, Spot)>>, (line, note)| {
                if let (Line::Code(sign, spot, _), Some(note)) = (line, note) {
                    map.entry(note.clone()).or_default().extend((*sign != ' ').then(|| (*sign, spot.clone())));
                }
                map
            });
        let mut shown = BTreeSet::new();
        lines
            .into_iter()
            .zip(notes)
            .filter_map(|(line, note)| match note {
                None => Some(line),
                Some(note) => shown
                    .insert(note.clone())
                    .then(|| Line::Fold(note.clone(), spots.get(&note).cloned().unwrap_or_default())),
            })
            .collect()
    }
}
