//! Look for unexplained transfers between data files. Equal lines suggest an
//! origin to check, but cannot distinguish a move from independent additions.

use std::collections::{BTreeMap, BTreeSet};

use crate::Files;
use crate::check::FileDiff;
use crate::datalines::DataView;
use crate::intent::Op;
use crate::notes::{Note, NoteRule, Notes};

/// A window in one operand and the only statement and path that contain it.
#[derive(Default)]
struct Windows<'a>(BTreeMap<String, Option<(usize, &'a str)>>);

impl<'a> Windows<'a> {
    fn files(&mut self, notes: &'a Notes<'_>, files: &'a Files, before: bool) {
        let whole = notes.stmts.iter().filter_map(|(&id, stated)| {
            let path = match &stated.stmt.op {
                Op::RemoveFile(path) if before => path,
                Op::AddFile { path, .. } if !before => path,
                _ => return None,
            };
            if FileDiff::is_rust(path) || files.non_utf8.contains(path) {
                return None;
            }
            Some((id, path, files.text(path)?))
        });
        for (id, path, text) in whole {
            self.record(id, path, &text);
        }
    }

    fn record(&mut self, id: usize, path: &'a str, text: &str) {
        // Each offset is a boundary in text, including the end of the last line.
        let offsets = std::iter::once(0).chain(text.split_inclusive('\n').scan(0, |end, line| {
            *end += line.len();
            Some(*end)
        }));
        let blocks = offsets.clone().zip(offsets.skip(3)).map(|(start, end)| &text[start..end]);
        let substantial = blocks.filter(|block| block.trim().len() >= 48 && block.lines().filter(|line| !line.trim().is_empty()).nth(1).is_some());
        for block in substantial {
            self.0
                .entry(block.to_owned())
                .and_modify(|place| *place = None)
                .or_insert(Some((id, path)));
        }
    }
}

impl Notes<'_> {
    pub(crate) fn transfer_notes(&self, (old, new): (&Files, &Files)) -> Vec<Note> {
        let mut removed = Windows::default();
        let mut added = Windows::default();
        let literals = self.stmts.iter().filter_map(|(&id, stated)| {
            let Op::FileText { path, edits } = &stated.stmt.op else { return None };
            Some((id, path, edits))
        });
        literals.for_each(|(id, path, edits)| {
            edits.iter().filter(|edit| edit.destination().is_none()).for_each(|edit| {
                removed.record(id, path, &edit.from);
                added.record(id, path, &edit.to);
            });
        });
        removed.files(self, old, true);
        if removed.0.is_empty() {
            return Vec::new();
        }
        added.files(self, new, false);
        let mut seen = BTreeSet::new();
        removed
            .0
            .into_iter()
            .filter_map(|(block, place)| {
                let (id, from) = place?;
                let (other, to) = (*added.0.get(&block)?)?;
                let before = DataView::old_path(&self.pairs.renames, to);
                if from == to
                    || seen.contains(&(id, other))
                    || new.text(from).is_some_and(|text| text.contains(&block))
                    || old.text(before).is_some_and(|text| text.contains(&block))
                {
                    return None;
                }
                seen.insert((id, other));
                Some(self.note(
                    NoteRule::DataEdit,
                    id,
                    format!(
                        "text removed from {from:?} appears in {to:?} under statement {other}. Check its origin and use a move if it was transferred"
                    ),
                ))
            })
            .collect()
    }
}
