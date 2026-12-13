//! Paths belong to the statement that writes, removes or carries the source.
//! A fold, shared line or move can leave no printed code under that statement.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::AstNode;

use super::{Method, MethodGraph, Owners, Pairs};
use crate::datalines::{DataLines, DataView};
use crate::intent::{Entry, Op};
use crate::review::Review;
use crate::trace::{Carry, Prov};

#[derive(Default)]
struct Paths<'a>(BTreeMap<usize, BTreeSet<&'a str>>);

impl<'a> Paths<'a> {
    fn add(&mut self, id: usize, file: &'a str) {
        if id != 0 {
            self.0.entry(id).or_default().insert(file);
        }
    }

    fn extend(&mut self, file: &'a str, ids: impl Iterator<Item = usize>) {
        for id in ids {
            self.add(id, file);
        }
    }

    fn data(&mut self, pairs: &'a Pairs, file: &'a str, lines: &DataLines) {
        let from = DataView::old_path(&pairs.renames, file);
        for (old, _, parts) in lines {
            self.extend(if *old { from } else { file }, parts.iter().map(|part| part.2));
        }
    }

    fn origin(&mut self, file: &'a str, origin: &'a Prov) {
        match origin {
            Prov::Made(id) => self.add(*id, file),
            Prov::Old {
                file: old,
                carry: Carry::Move(id) | Carry::Copy(id),
                ..
            } => {
                self.add(*id, old);
                self.add(*id, file);
            }
            _ => {}
        }
    }
}

impl Review<'_> {
    pub(super) fn statement_files(&self, graphs: &[MethodGraph]) -> BTreeMap<usize, BTreeSet<String>> {
        let pairs = self.pairs;
        let mut paths = Paths::default();
        let sites = graphs
            .iter()
            .flat_map(|graph| graph.old.iter().chain(&graph.new).map(|site| (site.file.as_str(), &graph.statements)));
        for (file, ids) in sites {
            paths.extend(file, ids.iter().copied());
        }
        for (file, edits) in &pairs.map.edits {
            paths.extend(file, edits.iter().filter(|edit| edit.0 < edit.1).map(|edit| edit.2));
        }
        for (file, (tokens, comments)) in &pairs.map.deleters {
            paths.extend(file, tokens.iter().chain(comments).flatten().copied());
        }
        for (file, (tokens, comments)) in &pairs.map.toks {
            tokens.iter().chain(comments).for_each(|origin| paths.origin(file, origin));
        }
        for ((_, file), parts) in &pairs.map.parts {
            paths.extend(file, parts.iter().map(|part| part.2));
        }
        for (file, lines) in &pairs.data_lines {
            paths.data(pairs, file, lines);
        }
        for (from, &id) in &pairs.file_moves {
            paths.add(id, from);
            paths.add(id, &pairs.renames[from]);
        }
        for (file, &id) in &pairs.map.file_stmts {
            paths.add(id, file);
        }
        let mut statements = Vec::new();
        Entry::stmts(self.entries, &mut statements);
        let files = statements.into_iter().filter_map(|stmt| match &stmt.op {
            Op::ChangeFile(file) | Op::ModeFile(file) => Some((stmt.id, file)),
            _ => None,
        });
        for (id, file) in files {
            paths.add(id, file);
        }
        paths
            .0
            .into_iter()
            .map(|(id, files)| (id, files.into_iter().map(str::to_owned).collect()))
            .collect()
    }
}

impl Pairs {
    /// An edit can carry all its tokens unchanged. In particular a move of a
    /// comment has a site in the method but no operation in its flow graph.
    pub(super) fn sites_in(&self, before: &Method<'_>, after: Option<&Method<'_>>) -> Owners {
        let range = before.body.syntax().text_range();
        let start = usize::from(range.start());
        let end = usize::from(range.end());
        let mut sites = self.edit_sites(before.file, start, end);
        if let Some(after) = after
            && self.renames.get(before.file).is_some_and(|path| path == after.file)
        {
            sites.extend(self.file_moves.get(before.file));
        }
        sites
    }

    /// Include the source of a move even when it leaves no deleted tokens.
    pub(super) fn edit_sites(&self, file: &str, start: usize, end: usize) -> Owners {
        self.map
            .edits
            .get(file)
            .into_iter()
            .flatten()
            .filter_map(|&(a, b, id, _)| (id != 0 && start <= a && b <= end && a < b).then_some(id))
            .collect()
    }
}
