//! The source files that an intent file reads as data.
//!
//! A statement on the bytes of a file (`file "P" changed`, an exact text edit, a bulk edit) can
//! name a JavaScript, TypeScript, or Python file. The check then compares the bytes of that
//! file and reads no syntax tree of it, so no statement on its tree applies there. A Rust file
//! is never data: its statements explain its tree.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::lang::Lang;

use crate::eval::Trees;
use crate::files::Files;
use crate::intent::{Entry, Op, Stmt};

impl Files {
    /// The language of the syntax tree that the check reads at a path: none for a file with no
    /// known language and for a source file that is data.
    pub(crate) fn lang_of(&self, path: &str) -> Option<Lang> {
        Lang::of_path(path).filter(|_| !self.data.contains(path))
    }

    /// Reads the files of `paths` as data: their texts lose the marks of the layout.
    pub(crate) fn read_as_data(&mut self, paths: &BTreeSet<String>) {
        for path in paths {
            if let Some(text) = self.texts.get_mut(path) {
                *text = text.data();
            }
        }
        self.data.extend(paths.iter().cloned());
    }

    /// The source files that the statements on bytes in `entries` name, by their old paths and
    /// their new paths.
    pub(crate) fn data_paths(&self, entries: &[Entry]) -> BTreeSet<String> {
        let mut stmts = Vec::new();
        Entry::stmts(entries, &mut stmts);
        let renames = self.moved_paths(&stmts);
        let named = stmts.iter().flat_map(|stmt| match &stmt.op {
            Op::ChangeFile(path) | Op::MoveFile { to: path, changed: true, .. } => vec![path.clone()],
            Op::FileText { path, edits } => {
                let to = edits.iter().filter_map(|edit| edit.destination().map(str::to_owned));
                std::iter::once(path.clone()).chain(to).collect()
            }
            Op::BulkText { selector, .. } => selector.paths(self.texts.keys()),
            _ => Vec::new(),
        });
        let named: BTreeSet<String> = named.collect();
        let partners = renames.iter().filter(|(from, to)| named.contains(*from) || named.contains(*to));
        let partners: Vec<String> = partners.flat_map(|(from, to)| [from.clone(), to.clone()]).collect();
        let source = |path: &String| Lang::of_path(path).is_some_and(|lang| lang != Lang::Rust);
        named.into_iter().chain(partners).filter(source).collect()
    }

    /// The new path of each old file that a file move or a folder move names.
    fn moved_paths(&self, stmts: &[&Stmt]) -> BTreeMap<String, String> {
        let files = stmts.iter().filter_map(|stmt| match &stmt.op {
            Op::MoveFile { from, to, .. } => Some((from.clone(), to.clone())),
            _ => None,
        });
        let folders = stmts.iter().filter_map(|stmt| match &stmt.op {
            Op::MoveFolder { from, to } => Some((from, to)),
            _ => None,
        });
        let under = folders.flat_map(|(from, to)| {
            let paths = self.texts.keys();
            paths.filter_map(move |path| Some((path.clone(), format!("{}/{}", to.trim_end_matches('/'), Trees::under(from, path)?))))
        });
        // The move of one file wins over the move of its folder.
        under.collect::<Vec<_>>().into_iter().chain(files).collect()
    }
}
