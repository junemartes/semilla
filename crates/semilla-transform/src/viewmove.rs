//! Moved and copied code in the review view (see the header of `review.rs`).
//!
//! - A moved or a copied node of 1 to `SMALL` lines with no change on the way shows its new
//!   lines as code.
//! - The new parent of old code: the nearest loop, closure, or function around it in the new
//!   tree. When a statement makes the head of that parent (a new parent), each line of the old
//!   code with a token of `CONTROL` shows: such a line changes its meaning with its parent.
//! - The moves of one statement with the same old item and the same new item show one header.

use std::collections::BTreeSet;

use semilla_syntax::rs::{SyntaxKind, TextSize};

use crate::pairs::Record;
use crate::review::View;
use crate::source::Source;
use crate::trace::Prov;
use crate::viewlines::Line;

/// The most lines of a moved node that the view shows as code.
const SMALL: usize = 3;

/// The tokens whose meaning depends on the loop, closure, or function around them.
pub(crate) const CONTROL: &[&str] = &["return", "break", "continue", "?"];

/// The kinds of node that a `CONTROL` token reads, with the word for each.
const PARENTS: &[(SyntaxKind, &str)] = &[
    (SyntaxKind::FN, "function"),
    (SyntaxKind::CLOSURE_EXPR, "closure"),
    (SyntaxKind::FOR_EXPR, "loop"),
    (SyntaxKind::WHILE_EXPR, "loop"),
    (SyntaxKind::LOOP_EXPR, "loop"),
];

/// The first tokens of the head of a node of `PARENTS`.
const HEADS: &[&str] = &["fn", "for", "while", "loop", "|", "||"];

impl View<'_> {
    /// The header and the code of a moved or a copied unit.
    pub(crate) fn moved(&mut self, record: &Record, stmt: usize, indent: usize) -> Vec<Line> {
        let word = if record.kind == crate::pairs::Kind::Moved { "moved" } else { "copied" };
        let paths = (self.flags.place(&record.old[0], true), self.flags.place(&record.new[0], false));
        if self.last_move.as_ref() != Some(&(stmt, paths.clone())) {
            let place = crate::viewdata::ReviewPlace {
                kind: if word == "moved" {
                    crate::viewdata::PlaceKind::Moved
                } else {
                    crate::viewdata::PlaceKind::Copied
                },
                old: Some(self.place(&record.old, true)),
                new: Some(self.place(&record.new, false)),
            };
            self.out.place(indent, place);
        }
        self.last_move = Some((stmt, paths));
        let count = self.span(&record.old, true).len();
        if word == "moved" {
            self.counts.moved += count;
        } else {
            self.counts.copied += count;
        }
        if record.changed {
            return self.diff(record);
        }
        let new = self.span(&record.new, false);
        if new.len() <= SMALL {
            let file = &record.new[0].0;
            return new.into_iter().map(|(line, text)| Line::code(' ', file, line, text)).collect();
        }
        let lines: BTreeSet<usize> = new.iter().map(|(line, _)| *line).collect();
        let Some((note, shown)) = self.new_parent(&record.new[0].0, &lines) else {
            return Vec::new();
        };
        std::iter::once(Line::Note(note))
            .chain(
                new.into_iter()
                    .filter(|(line, _)| shown.contains(line))
                    .map(|(line, text)| Line::code(' ', &record.new[0].0, line, text)),
            )
            .collect()
    }

    /// For old code on `lines` of a new file: a note on its new parent, and the lines with a
    /// token of `CONTROL`, when a statement makes the head of the parent.
    pub(crate) fn new_parent(&self, file: &str, lines: &BTreeSet<usize>) -> Option<(String, BTreeSet<usize>)> {
        let pairs = self.review.pairs;
        let src = &pairs.map.new[file];
        let toks = &src.tokens.toks;
        let line = |k: usize| src.tokens.line(toks[k].start);
        let (first, last) = (*lines.first()?, *lines.last()?);
        let start = toks.partition_point(|tok| src.tokens.line(tok.start) < first);
        let carried = (start..toks.len())
            .take_while(|k| line(*k) <= last)
            .find(|k| matches!(pairs.map.toks[file].0[*k], Prov::Old { .. }))?;
        let token = src
            .root
            .token_at_offset(TextSize::new(Source::size(toks[carried].start)))
            .right_biased()?;
        let begin = toks[carried].start;
        let (node, word) = token
            .parent_ancestors()
            .filter(|node| usize::from(node.text_range().start()) < begin)
            .find_map(|node| PARENTS.iter().find(|(kind, _)| *kind == node.kind()).map(|(_, word)| (node, *word)))?;
        let head = (src.tokens.index_at(usize::from(node.text_range().start()))..carried).find(|k| HEADS.contains(&toks[*k].text.as_str()))?;
        if !matches!(pairs.map.toks[file].0[head], Prov::Made(_)) {
            return None;
        }
        let shown = (start..toks.len())
            .take_while(|k| line(*k) <= last)
            .filter(|k| CONTROL.contains(&toks[*k].text.as_str()))
            .map(line)
            .collect();
        Some((format!("now inside a new {word} at {file}:{}", line(head)), shown))
    }
}
