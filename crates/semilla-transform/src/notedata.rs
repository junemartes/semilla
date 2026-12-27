//! Quality notes for accepted data edits. A shared rule must select exactly the
//! original paths of the matching substitutions in one step.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::lang::Lang;

use crate::Files;
use crate::bulk::Selector;
use crate::datalines::DataView;
use crate::intent::Op;
use crate::notes::{Note, NoteRule, Notes};

#[derive(Default)]
struct Repeated<'a> {
    ids: Vec<usize>,
    paths: BTreeSet<&'a String>,
}

impl Repeated<'_> {
    fn selector(&self, old: &Files) -> Option<String> {
        let path = self.paths.first()?;
        let (parent, name) = path.rsplit_once('/')?;
        let folder = parent
            .split('/')
            .scan(String::new(), |prefix, part| {
                prefix.push_str(part);
                prefix.push('/');
                Some(prefix.clone())
            })
            .take_while(|prefix| self.paths.iter().all(|p| p.starts_with(prefix)))
            .last()?;
        let folder = folder.trim_end_matches('/');
        let suffix = if self.paths.iter().all(|p| p.ends_with(name)) {
            name.to_owned()
        } else {
            format!(".{}", name.rsplit_once('.')?.1)
        };
        let selector = Selector::new(folder.into(), suffix.clone()).ok()?;
        let selected = selector.paths(old.texts.keys());
        selected
            .iter()
            .eq(self.paths.iter().copied())
            .then(|| format!("files under {folder:?} ending {suffix:?}"))
    }
}

impl Notes<'_> {
    pub(crate) fn data_notes(&self, (old, new): (&Files, &Files)) -> Vec<Note> {
        let mut repeated = BTreeMap::new();
        let mut notes = Vec::new();
        self.stmts.values().for_each(|stated| {
            if let Op::ChangeFile(path) | Op::MoveFile { to: path, changed: true, .. } = &stated.stmt.op {
                let from = DataView::old_path(&self.pairs.renames, path);
                if !old.non_utf8.contains(from) && !new.non_utf8.contains(path) {
                    notes.push(self.note(
                        NoteRule::DataEdit,
                        stated.stmt.id,
                        format!("explain the changes inside {path:?} with a checked replacement, key or move"),
                    ));
                }
            }
            let Op::FileText { path, edits } = &stated.stmt.op else { return };
            let id = stated.stmt.id;
            let source = DataView::old_path(&self.pairs.renames, path);
            let Some((name, before)) = old.texts.get_key_value(source) else { return };
            if let [edit] = edits.as_slice()
                && edit.plain()
            {
                let root = source.split('/').next();
                let group = repeated
                    .entry((stated.step, root, &edit.from, &edit.to))
                    .or_insert_with(Repeated::default);
                group.ids.push(id);
                group.paths.insert(name);
            }
            if let Some(key) = new
                .texts
                .get(path)
                .and_then(|after| crate::datafile::DataFile::single_key(path, before, after))
            {
                notes.push(self.note(
                    NoteRule::DataEdit,
                    id,
                    format!("one TOML value changes. Consider changed key {key:?} if the exact replacement is optional"),
                ));
            }
            let size = edits
                .iter()
                .map(|edit| edit.from.lines().count() + edit.to.lines().count())
                .sum::<usize>();
            if size >= 100 {
                notes.push(self.note(
                    NoteRule::DataEdit,
                    id,
                    format!("{size} lines of literal operands. Check that the step explains each effect"),
                ));
            }
        });
        let shared = repeated.values().filter(|group| group.paths.len() > 1).filter_map(|group| {
            let selector = group.selector(old)?;
            Some(self.note(
                NoteRule::DataEdit,
                group.ids[0],
                format!(
                    "{} files repeat this edit. Consider {selector} with the same replacement",
                    group.paths.len()
                ),
            ))
        });
        notes.extend(shared);
        notes.extend(self.byte_notes());
        notes
    }

    /// A note for each source file that statements on bytes explain: the review of such a file
    /// has no syntax, so it shows no scope, no control flow, and no move inside a line.
    fn byte_notes(&self) -> Vec<Note> {
        let named = self.stmts.values().filter_map(|stated| match &stated.stmt.op {
            Op::ChangeFile(path) | Op::MoveFile { to: path, changed: true, .. } | Op::FileText { path, .. } => Some((path, stated.stmt.id)),
            _ => None,
        });
        // The first statement of each file has its note.
        let first: BTreeMap<&String, usize> = named.collect::<Vec<_>>().into_iter().rev().collect();
        let code = first.into_iter().filter_map(|(path, id)| Some((path, id, Lang::of_path(path)?)));
        code.map(|(path, id, lang)| {
            let name = lang.name();
            self.note(
                NoteRule::DataEdit,
                id,
                format!(
                    "{path:?} is {name} code, and a statement on its bytes reads no syntax. Prefer statements on its code in `file {path:?} {{ … }}`"
                ),
            )
        })
        .collect()
    }
}

#[cfg(test)]
#[path = "tests_notedata.rs"]
mod tests_notedata;
