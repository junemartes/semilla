//! The flags of a statement and the diff of a file that is not Rust in the review view.

use crate::intent::{Op, Stmt};
use crate::review::View;
use crate::viewdata::{PlaceKind, ReviewPlace};
use crate::viewlines::LineDiff;

impl View<'_> {
    /// Adds a flag of a statement one time, and writes its line when `indent` is given.
    pub(crate) fn flag(&mut self, stmt: usize, flag: String, indent: Option<usize>) {
        if self.flagged.contains(&(stmt, flag.clone())) {
            return;
        }
        if let Some(indent) = indent {
            self.out.line(indent, crate::viewdata::ReviewLine::Flag(flag.clone()));
            self.last = None;
        }
        self.flagged.push((stmt, flag));
    }

    /// The diff of a file that is not Rust that a statement names.
    pub(crate) fn not_rust(&mut self, stmt: &Stmt, indent: usize) {
        let (path, to) = match &stmt.op {
            Op::ChangeFile(path) | Op::ModeFile(path) | Op::RemoveFile(path) | Op::AddFile { path, .. } => (path, path),
            Op::MoveFile { from, to, changed: true, .. } => (from, to),
            _ => return,
        };
        let rust = self.review.pairs.map.old.contains_key(path) || self.review.pairs.map.new.contains_key(path);
        if rust {
            return;
        }
        self.files.insert(path.clone());
        let empty = Vec::new();
        let a = self.lines.get(&(true, path.clone())).unwrap_or(&empty);
        let b = self.lines.get(&(false, to.clone())).unwrap_or(&empty);
        let hunks = LineDiff {
            old: (a, 1),
            new: (b, 1),
            files: (path, to),
        }
        .hunks();
        self.counts.changed.0 += hunks.iter().filter(|line| line.is_change('-')).count();
        self.counts.changed.1 += hunks.iter().filter(|line| line.is_change('+')).count();
        let place = ReviewPlace {
            kind: PlaceKind::File,
            old: None,
            new: Some(path.clone()),
        };
        self.out.place(indent, place);
        let data = hunks.iter().map(|line| line.data(Vec::new())).collect();
        self.out.code(indent, data);
    }
}
