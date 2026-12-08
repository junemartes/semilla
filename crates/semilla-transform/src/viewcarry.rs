//! The moved units inside a changed pair whose other side is outside the pair.
//!
//! A changed pair can hold code that a statement carries in from a place outside the pair (a
//! module file that becomes the block of `mod NAME { … }`), or carry its code out to a place
//! outside the pair (the reverse; a run of statements that moves into a new function of the same
//! file). Such code is a moved unit of its own: the diff of the pair leaves out its lines, and
//! the view prints it as a moved unit after the pair, unless the view printed it already.

use std::collections::{BTreeMap, BTreeSet};

use crate::pairs::{At, Kind, Record};
use crate::review::View;
use crate::viewlines::Line;

impl View<'_> {
    /// The moved or copied units with one side inside a side of a changed pair or a group and
    /// the other side outside the other side of the pair.
    pub(crate) fn carried_children(&self, record: &Record) -> Vec<usize> {
        let pairs = self.review.pairs;
        if !matches!(record.kind, Kind::Changed | Kind::Group) {
            return Vec::new();
        }
        (0..pairs.records.len())
            .filter(|c| matches!(pairs.records[*c].kind, Kind::Moved | Kind::Copied))
            .filter(|c| {
                let child = &pairs.records[*c];
                let into = self.inside(&child.new, &record.new, false) && !self.inside(&child.old, &record.old, true);
                let out = self.inside(&child.old, &record.old, true) && !self.inside(&child.new, &record.new, false);
                // In the same file, only code that moves with the same text: a changed move stays
                // in the diff of the pair.
                let other_file = |a: &[At], b: &[At]| a.first().map(|at| &at.0) != b.first().map(|at| &at.0);
                let same_text = || !child.changed && self.child_lines(&[*c]).iter().all(|line| !self.diffed.contains(line));
                (into && (other_file(&child.old, &record.old) || same_text())) || (out && (other_file(&child.new, &record.new) || same_text()))
            })
            .collect()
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

    /// Lines entirely inside a carried run. The enclosing diff still prints a boundary line
    /// when the code before or after the run on that line also changes.
    pub(crate) fn whole_child_lines(&self, children: &[usize]) -> BTreeSet<(bool, String, usize)> {
        let pairs = self.review.pairs;
        let whole = |(old, run): (bool, &[At])| {
            let (file, first) = run.first()?;
            let (_, last) = run.last()?;
            let (elements, source) = if old {
                (&pairs.old_els[file], &pairs.map.old[file])
            } else {
                (&pairs.new_els[file], &pairs.map.new[file])
            };
            let start = elements.list[*first].start;
            let end = elements.list[*last].end;
            let text = &source.tokens.text;
            let before = text[..start].rsplit('\n').next().unwrap_or_default();
            let after = text[end..].split('\n').next().unwrap_or_default();
            let first = source.tokens.line(start) + usize::from(!before.trim().is_empty());
            let past = source.tokens.line(end.saturating_sub(1)) + usize::from(after.trim().is_empty());
            let file = file.clone();
            Some((first..past).map(move |line| (old, file.clone(), line)))
        };
        children
            .iter()
            .flat_map(|child| {
                let record = &pairs.records[*child];
                [(true, record.old.as_slice()), (false, record.new.as_slice())]
                    .into_iter()
                    .filter_map(whole)
                    .flatten()
            })
            .collect()
    }

    /// Prints each unit of `children` that the view did not print yet, as a moved unit. A unit
    /// of a different statement that carries it with no line of the text diff prints under that
    /// statement at its new place: the pair says in one line for each such statement where the
    /// code goes.
    pub(crate) fn carried_units(&mut self, children: &[usize], stmt: usize, indent: usize) {
        let mut elsewhere: BTreeMap<usize, (usize, Vec<At>)> = BTreeMap::new();
        for c in children {
            let record: Record = self.review.pairs.records[*c].clone();
            let lines: Vec<(bool, String, usize)> = self.child_lines(&[*c]).into_iter().collect();
            if !self.uncovered(&lines, stmt) {
                continue;
            }
            let carrier = self.plan.stmts[*c]
                .as_ref()
                .filter(|stmts| !stmts.contains(&stmt))
                .and_then(|stmts| stmts.first());
            if let Some(carrier) = carrier {
                let entry = elsewhere.entry(*carrier).or_default();
                entry.0 += self.span(&record.old, true).len();
                entry.1.extend(record.new.iter().cloned());
                continue;
            }
            let shown = self.moved(&record, stmt, indent);
            self.write(&shown, indent);
            self.cover(lines, stmt);
        }
        let notes: Vec<Line> = elsewhere
            .into_iter()
            .map(|(carrier, (count, mut new))| {
                new.sort();
                let word = if count == 1 { "line" } else { "lines" };
                Line::Note(format!("… {count} {word}, moved to {} under [{carrier}] …", self.place(&new, false)))
            })
            .collect();
        self.write(&notes, indent);
    }
}
