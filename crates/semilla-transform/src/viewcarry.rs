//! The moved units inside a changed pair whose other side is outside the pair.
//!
//! A changed pair can hold code that a statement carries in from a different place (a module
//! file that becomes the block of `mod NAME { … }`), or carry its code out to a different file
//! (the reverse). Such code is a moved unit of its own: the diff of the pair leaves out its lines, and the view
//! prints it as a moved unit after the pair, unless the view printed it already.

use std::collections::BTreeSet;

use crate::pairs::{At, Kind, Record};
use crate::review::View;

impl View<'_> {
    /// The moved or copied units with one side inside a side of a changed pair or a group and
    /// the other side in a different file.
    pub(crate) fn carried_children(&self, record: &Record) -> Vec<usize> {
        let pairs = self.review.pairs;
        if !matches!(record.kind, Kind::Changed | Kind::Group) {
            return Vec::new();
        }
        (0..pairs.records.len())
            .filter(|c| matches!(pairs.records[*c].kind, Kind::Moved | Kind::Copied))
            .filter(|c| {
                let child = &pairs.records[*c];
                let into = self.inside(&child.new, &record.new, false) && !Self::same_file(&child.old, &record.old);
                let out = self.inside(&child.old, &record.old, true) && !Self::same_file(&child.new, &record.new);
                into || out
            })
            .collect()
    }

    /// True if two runs start in one file.
    fn same_file(a: &[At], b: &[At]) -> bool {
        a.first().map(|at| &at.0) == b.first().map(|at| &at.0)
    }

    /// True if the first element of `run` lies inside the first element of `outer`.
    fn inside(&self, run: &[At], outer: &[At], old: bool) -> bool {
        let (Some((file, n)), Some((ofile, o))) = (run.first(), outer.first()) else {
            return false;
        };
        let els = if old {
            &self.review.pairs.old_els[file]
        } else {
            &self.review.pairs.new_els[file]
        };
        file == ofile && std::iter::successors(els.list[*n].parent, |k| els.list[*k].parent).any(|k| k == *o)
    }

    /// The lines of the sides of the units `children`, on each side.
    pub(crate) fn child_lines(&self, children: &[usize]) -> BTreeSet<(bool, String, usize)> {
        let records = &self.review.pairs.records;
        children
            .iter()
            .flat_map(|c| {
                let record = &records[*c];
                let old = self
                    .span(&record.old, true)
                    .into_iter()
                    .map(|(line, _)| (true, record.old[0].0.clone(), line));
                let new = self
                    .span(&record.new, false)
                    .into_iter()
                    .map(|(line, _)| (false, record.new[0].0.clone(), line));
                old.chain(new).collect::<Vec<_>>()
            })
            .collect()
    }

    /// Prints each unit of `children` that the view did not print yet, as a moved unit.
    pub(crate) fn carried_units(&mut self, children: &[usize], stmt: usize, indent: usize) {
        let pad = " ".repeat(indent);
        for c in children {
            let record: Record = self.review.pairs.records[*c].clone();
            let lines: Vec<(bool, String, usize)> = self.child_lines(&[*c]).into_iter().collect();
            if !self.uncovered(&lines, stmt) {
                continue;
            }
            let shown = self.moved(&record, stmt, &pad);
            self.write(&shown, indent);
            self.cover(lines, stmt);
        }
    }
}
