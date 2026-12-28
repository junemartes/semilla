//! The property "the order of the statements has no effect": the intent file with each list
//! of entries in reverse order, and with new statement numbers in that order, gives the same
//! result texts and the same true and false statements.

use std::collections::BTreeMap;

use crate::eval::Outcome as StmtOutcome;
use crate::files::{Files, Outcome};
use crate::intent::{Entry, Op, Parser};

/// The reverse of an intent file, and the new number of each old statement number.
struct Reversed {
    next: usize,
    ids: BTreeMap<usize, usize>,
}

impl Reversed {
    fn list(&mut self, entries: &[Entry]) -> Vec<Entry> {
        entries.iter().rev().map(|entry| self.entry(entry)).collect()
    }

    fn entry(&mut self, entry: &Entry) -> Entry {
        match entry {
            Entry::Bind { pattern, head, line, body } => Entry::Bind {
                pattern: pattern.clone(),
                head: head.clone(),
                line: *line,
                body: self.list(body),
            },
            Entry::Files { paths, line, body } => Entry::Files {
                paths: paths.clone(),
                line: *line,
                body: self.list(body),
            },
            Entry::In { scope, line, body } => Entry::In {
                scope: scope.clone(),
                line: *line,
                body: self.list(body),
            },
            Entry::Step { text, line, body } => Entry::Step {
                text: text.clone(),
                line: *line,
                body: self.list(body),
            },
            Entry::Stmt(stmt) => {
                let mut stmt = stmt.clone();
                self.ids.insert(stmt.id, self.next);
                stmt.id = self.next;
                self.next += 1;
                stmt.op = self.inner(stmt.op);
                Entry::Stmt(stmt)
            }
            Entry::Error { .. } => entry.clone(),
        }
    }

    fn inner(&mut self, op: Op) -> Op {
        match op {
            Op::Replace { old, new, inner } => Op::Replace {
                old,
                new,
                inner: self.list(&inner),
            },
            Op::Rewrite { old, new, inner, except } => Op::Rewrite {
                old,
                new,
                inner: self.list(&inner),
                except,
            },
            Op::Move { old, to, file, inner } => Op::Move {
                old,
                to,
                file,
                inner: self.list(&inner),
            },
            Op::Wrap { old, new, inner } => Op::Wrap {
                old,
                new,
                inner: self.list(&inner),
            },
            Op::MoveInto { old, into, inner } => Op::MoveInto {
                old,
                into,
                inner: self.list(&inner),
            },
            Op::Copy { from, to, within, inner } => Op::Copy {
                from,
                to,
                within,
                inner: self.list(&inner),
            },
            Op::CopyRun { old, at, inner } => Op::CopyRun {
                old,
                at,
                inner: self.list(&inner),
            },
            Op::Extract { old, call, item, at, inner } => Op::Extract {
                old,
                call,
                item,
                at,
                inner: self.list(&inner),
            },
            Op::Inline { item, site, inner } => Op::Inline {
                item,
                site,
                inner: self.list(&inner),
            },
            Op::AddFile { path, body: Some(body) } => Op::AddFile {
                path,
                body: Some(self.list(&body)),
            },
            Op::MoveFile { from, to, changed, inner } => Op::MoveFile {
                from,
                to,
                changed,
                inner: self.list(&inner),
            },
            other => other,
        }
    }
}

/// Two trees and an intent file.
pub(crate) struct Orders<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) text: &'a str,
}

impl Orders<'_> {
    /// Panics when the reversed intent file gives a different result text or a different
    /// truth of a statement.
    pub(crate) fn same(&self) {
        let entries = Parser::parse(self.text, semilla_syntax::lang::Lang::Rust);
        let mut reversed = Reversed {
            next: 1,
            ids: BTreeMap::new(),
        };
        let back = reversed.list(&entries);
        let (a, b) = (Outcome::apply(self.old, self.new, &entries), Outcome::apply(self.old, self.new, &back));
        assert_eq!(
            a.files.texts, b.files.texts,
            "the reversed order gives a different result for:\n{}",
            self.text
        );
        let truth = |outcome: &Outcome, id: usize| {
            outcome
                .stmts
                .iter()
                .find(|result| result.id == id)
                .map(|result| matches!(result.outcome, StmtOutcome::Sites(_)))
        };
        reversed.ids.iter().for_each(|(old, new)| {
            assert_eq!(
                truth(&a, *old),
                truth(&b, *new),
                "statement {old} has a different result in the reversed order of:\n{}",
                self.text
            );
        });
    }
}
