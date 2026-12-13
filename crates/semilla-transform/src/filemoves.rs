//! The files and the folders that get a new path, and the new files that a statement names.
//!
//! - `file "A" => "B"` moves one file. A Rust file takes inner statements; a file that is not
//!   Rust takes `changed` when its bytes change. It is true when the old tree has A and the new
//!   tree has B.
//! - `folder "A" => "B"` moves each old file under A to the same path under B, except a file
//!   that `remove file` names or that a `file "A/x" => …` statement moves. It is true when the
//!   old tree has a file under A and each moved file has its partner in the new tree.
//! - A new Rust file of the new tree that a statement names (a `file` entry, `in file "P"` after
//!   a target, `doc file "P"`) has an empty old text, as the target of `move … to file "P"`.

use crate::check::FileDiff;
use crate::eval::{Done, Eval, FileOp, Trees};
use crate::intent::{Entry, Op, ScopeName};

impl Trees {
    /// The rest of `path` after the folder `folder`, when the path is under it.
    fn under<'p>(folder: &str, path: &'p str) -> Option<&'p str> {
        path.strip_prefix(folder.trim_end_matches('/')).and_then(|rest| rest.strip_prefix('/'))
    }

    /// The old path of a path that names a file: the path itself when the old tree has it,
    /// else the old file that a file move or a folder move gives this path.
    pub(crate) fn old_path<'p>(&'p self, path: &'p str) -> &'p str {
        if self.old_files.contains(path) {
            return path;
        }
        self.renames
            .iter()
            .find(|(_, to)| to.as_str() == path)
            .map_or(path, |(from, _)| from.as_str())
    }

    /// The new path of each old file under a moved folder.
    /// A file that a `file` statement moves keeps that move; of two folders, the first one in
    /// the file takes the file.
    pub(crate) fn folder_moves(&mut self) {
        let moved: Vec<(String, String, usize)> = self
            .folders
            .iter()
            .flat_map(|(from, to, id)| {
                self.old_files
                    .iter()
                    .filter(|path| !self.removed_files.contains(*path))
                    .filter_map(move |path| Some((path.clone(), format!("{}/{}", to.trim_end_matches('/'), Trees::under(from, path)?), *id)))
            })
            .collect();
        for (old, new, id) in moved {
            self.file_moves.entry(old.clone()).or_insert(id);
            self.renames.entry(old).or_insert(new);
        }
    }

    /// A target may be named before the file or folder move that supplies
    /// its old source. Drop the provisional empty source once all moves are
    /// known so the new item has just one place in the target search.
    pub(crate) fn resolve_renamed_targets(&mut self) {
        for (from, to) in &self.renames {
            if self.old_files.contains(from) && self.added.remove(to) {
                self.old.remove(to);
                self.move_targets.remove(to);
            }
        }
    }

    /// An empty old text for each new file that the scopes of a statement name, and the
    /// target files of a move into an item.
    pub(crate) fn scan_paths(&mut self, op: &Op) {
        let files = |within: &[ScopeName]| -> Vec<String> {
            within
                .iter()
                .filter(|scope| scope.kind == "file")
                .map(|scope| scope.name.clone())
                .collect()
        };
        let (named, targets) = match op {
            Op::Doc(name) if name.kind == "file" => (vec![name.name.clone()], Vec::new()),
            Op::MoveInto { into, .. } => (Vec::new(), files(into)),
            Op::Extract { item, .. } => (Vec::new(), files(&item.within)),
            Op::Copy { within, .. } => (Vec::new(), files(within)),
            _ => (Vec::new(), Vec::new()),
        };
        named.iter().chain(&targets).for_each(|path| self.empty_old(path));
        let new: Vec<String> = targets.into_iter().filter(|path| !self.old_files.contains(path)).collect();
        self.move_targets.extend(new);
    }
}

impl Eval<'_> {
    /// `file "A" => "B"`: the old tree has A and the new tree has B; the inner statements apply
    /// in the file.
    pub(crate) fn move_file(&mut self, (from, to, changed): (&str, &str, bool), inner: &[Entry]) -> Result<Done, String> {
        if !self.trees.old_files.contains(from) || !self.trees.new_files.contains(to) {
            return Err(format!(
                "`file \"{from}\" => \"{to}\"`: the old tree must have \"{from}\" and the new tree must have \"{to}\""
            ));
        }
        let site = vec![(from.to_string(), 1)];
        if !FileDiff::is_rust(from) {
            if !inner.is_empty() {
                return Err(format!(
                    "\"{from}\" is not Rust code, so it takes no statements: write `file \"{from}\" => \"{to}\" changed` when its bytes change"
                ));
            }
            if changed {
                self.file_ops.push(FileOp::Change(to.to_string()));
            }
            return Ok((Vec::new(), site));
        }
        if changed {
            return Err(format!("\"{from}\" is a Rust file: its statements explain its tree, in `{{ … }}`"));
        }
        let place = self.file_place(from).ok_or_else(|| format!("no old Rust file \"{from}\""))?;
        self.entries(inner, &[place]);
        Ok((Vec::new(), site))
    }

    /// `folder "A" => "B"`: each file that the statement moves has its partner in the new tree.
    pub(crate) fn move_folder(&self, id: usize, from: &str) -> Result<Done, String> {
        let moved: Vec<(&String, &String)> = self
            .trees
            .renames
            .iter()
            .filter(|(old, _)| self.trees.file_moves.get(*old) == Some(&id))
            .collect();
        if moved.is_empty() {
            return Err(format!("the old tree has no file under \"{from}\" that the statement moves"));
        }
        let missing: Vec<String> = moved
            .iter()
            .filter(|(_, new)| !self.trees.new_files.contains(*new))
            .map(|(old, new)| format!("\"{old}\" (no \"{new}\")"))
            .collect();
        if let Some(first) = missing.first() {
            return Err(format!(
                "{} of {} files under \"{from}\" have no partner in the new tree: {first}; a removed file needs `remove file`",
                missing.len(),
                moved.len()
            ));
        }
        Ok((Vec::new(), vec![(from.to_string(), 1)]))
    }
}
