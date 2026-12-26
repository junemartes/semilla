//! The rows of a card with their signs, their boxes, and the types of their variables.

use std::collections::BTreeMap;

use super::Flows;
use super::block::Language;
use super::boxes::CardFlow;
use super::cards::Sources;
use super::diff::{Sequences, Step};
use super::layout::Laid;
use super::moves::{End, Move};
use super::packages::SourcePath;
use super::project::MemberKind;
use super::row::{Class, Code, Paint, Row, Side};
use super::signs::{Formats, LeftOut, RowSign, Signs};
use super::text::SourceText;
use crate::flow::FileFlow;

/// All that the page has of one card.
pub(super) struct Shown<'a> {
    pub(super) rows: SignedRows<'a>,
    /// The boxes of a function.
    pub(super) flow: Option<CardFlow<'a>>,
    /// The text with the type of each variable, by the number of the variable.
    pub(super) variables: BTreeMap<u32, String>,
}

/// Rows, and the signs of each row.
pub(super) struct SignedRows<'a>(pub(super) Vec<(Row, Vec<RowSign<'a>>)>);

/// What gives the cards their signs and boxes.
#[derive(Clone, Copy)]
pub(super) struct Show<'a, 'r> {
    pub(super) sources: Sources<'a, 'r>,
    pub(super) flows: &'a Flows,
    pub(super) formats: &'r Formats<'a>,
    pub(super) moves: &'r [Move<'a>],
}

impl<'a> Show<'a, '_> {
    fn signs(&self, path: &'a str, left_out: LeftOut) -> Signs<'a, '_> {
        Signs {
            names: self.sources.names,
            formats: self.formats,
            path,
            old: self.flows.old.get(self.sources.trees.old_path(path)),
            new: self.flows.new.get(path),
            left_out,
        }
    }

    pub(super) fn card(&self, member: usize, rows: Vec<Row>) -> Shown<'a> {
        let path = self.sources.project.path(member);
        let shown = &self.sources.project.members[member];
        let function = |flow: &'a FileFlow| flow.functions.get(&shown.line).filter(|_| shown.kind == MemberKind::Function);
        let function = self.flows.new.get(path).and_then(function);
        let left_out = if function.is_some() { LeftOut::Nothing } else { LeftOut::NoBoxes };
        let signs = match Language::of(path) {
            Language::Rust => self.signs(path, left_out).of(&rows),
            Language::Other => vec![Vec::new(); rows.len()],
        };
        Shown {
            flow: function.map(|function| CardFlow::of(function, &rows)),
            variables: self.sources.variables(member, &rows, self.moves),
            rows: SignedRows(rows.into_iter().zip(signs).collect()),
        }
    }

    /// The rows of one end of a move.
    pub(super) fn end(&self, end: &End<'a>) -> SignedRows<'a> {
        let left_out = match end.side {
            Side::Old => LeftOut::OldMove,
            Side::New => LeftOut::NewMove,
        };
        // The changed lines and the other lines of a move are one text.
        let one_class = |row: &Row| Row {
            class: Class::Added,
            ..row.clone()
        };
        let rows: Vec<Row> = end.rows.iter().map(one_class).collect();
        let signs = self.signs(self.sources.trees.new_path(end.block.file), left_out).of(&rows);
        SignedRows(end.rows.iter().cloned().zip(signs).collect())
    }

    /// The full text of a file. A changed file has its deleted lines too.
    pub(super) fn file(&self, path: &'a str) -> Vec<Row> {
        let trees = self.sources.trees;
        let old = trees.lines_of(Side::Old, trees.old_path(path));
        let new = trees.lines_of(Side::New, path);
        if path.in_library() || old == new {
            return self.file_lines(path, Class::Plain, 0, new);
        }
        let steps = Sequences::new(old, new).steps().into_iter().flat_map(|step| match step {
            Step::Equal(_, lines) => self.file_lines(path, Class::Plain, lines.start, &new[lines]),
            Step::Change(removed, added) => {
                let mut rows = self.file_lines(path, Class::Deleted, removed.start, &old[removed]);
                rows.extend(self.file_lines(path, Class::Added, added.start, &new[added]));
                rows
            }
        });
        steps.collect()
    }

    /// Some lines of a file, which start after `before` lines. No line has a break.
    fn file_lines(&self, path: &str, class: Class, before: usize, texts: &[&str]) -> Vec<Row> {
        let level = if matches!(path.extension(), "rs" | "py") { 4 } else { 2 };
        let has_names = class != Class::Deleted && Language::of(path) == Language::Rust;
        let rows = (before + 1..).zip(texts).filter_map(|(line, text)| {
            let line = u32::try_from(line).ok()?;
            let names = has_names.then(|| self.sources.names.links(path, line, text));
            let laid = Laid::whole(text.indent() / level, text.trim());
            let paint = Paint {
                text: text.trim(),
                changed: &[],
                links: names.as_deref().unwrap_or_default(),
            };
            let code: Code = paint.rows(vec![laid]).pop()?;
            Some(Row {
                class,
                code,
                line,
                old_line: None,
            })
        });
        rows.collect()
    }
}
