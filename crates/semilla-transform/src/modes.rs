//! The mode of a file: a difference of the two trees that is not text.
//!
//! - A file is a plain file, an executable file (git mode 100755), or a link with its target
//!   (git mode 120000). The loader reads the mode from the folder on disk: an entry that is a
//!   link stores its target in the mode and has no separate file text. Only directories in
//!   the tree are traversed. A regular file with an executable bit is an executable file.
//! - The result tree has the mode of each old file. `file "P" mode` gives P the mode of the new
//!   tree; it is false when the mode does not change. `add file` takes the whole file with its
//!   mode, and `remove file` and a file move take the mode with the file.
//! - A file whose mode differs in the result and in the new tree differs: the file explains each
//!   difference of the two trees, also one that is not text.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::eval::{Done, Eval, FileOp};
use crate::files::Files;
use crate::shown::Shown as _;

/// The mode of a file that is no plain file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Executable,
    Link(PathBuf),
}

impl Mode {
    /// The mode of a file on disk, or `None` for a plain file.
    pub(crate) fn of(path: &Path) -> std::io::Result<Option<Mode>> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Ok(Some(Mode::Link(std::fs::read_link(path)?)));
        }
        Ok((meta.permissions().mode() & 0o111 != 0).then_some(Mode::Executable))
    }

    /// The words for a mode in a message.
    fn shown(mode: Option<&Mode>) -> String {
        match mode {
            None => "a plain file".to_string(),
            Some(Mode::Executable) => "an executable file".to_string(),
            Some(Mode::Link(target)) => format!("a link to {}", target.to_string_lossy().quoted()),
        }
    }
}

impl Files {
    /// The files whose path `keep` holds, with their modes.
    pub(crate) fn kept(&self, keep: impl Fn(&String) -> bool) -> Files {
        let mut files = Files::from_texts(
            self.texts
                .iter()
                .filter(|(path, _)| keep(path))
                .map(|(p, t)| (p.clone(), t.clone()))
                .collect(),
        );
        files.non_utf8 = self.non_utf8.iter().filter(|path| keep(path)).cloned().collect();
        files.modes = self
            .modes
            .iter()
            .filter(|(path, _)| keep(path))
            .map(|(p, m)| (p.clone(), m.clone()))
            .collect();
        files
    }

    /// True if the file has a different mode in `other`.
    pub(crate) fn mode_differs(&self, other: &Files, path: &str) -> bool {
        self.modes.get(path) != other.modes.get(path)
    }

    /// The text that names the difference of the mode of a file that both trees have (`self`
    /// is the result), or `None` when the modes are equal.
    pub(crate) fn mode_diff(&self, new: &Files, path: &str) -> Option<String> {
        let both = self.texts.contains_key(path) && new.texts.contains_key(path);
        (both && self.mode_differs(new, path)).then(|| {
            format!(
                "the mode differs: the new tree has {}, the result has {}: name it with `file \"{path}\" mode`",
                Mode::shown(new.modes.get(path)),
                Mode::shown(self.modes.get(path))
            )
        })
    }

    /// Gives the file at `path` the mode that `from` has there.
    pub(crate) fn take_mode(&mut self, from: &Files, path: &str) {
        let is_link = |files: &Files| matches!(files.modes.get(path), Some(Mode::Link(_)));
        if is_link(self) != is_link(from) {
            self.texts.insert(path.to_string(), from.texts[path].clone());
        }
        match from.modes.get(path) {
            Some(mode) => self.modes.insert(path.to_string(), mode.clone()),
            None => self.modes.remove(path),
        };
    }

    /// The modes of the old paths at their new paths: a file move takes its mode.
    pub(crate) fn rename_modes(&mut self, renames: &BTreeMap<String, String>) {
        let moved: Vec<(&String, Mode)> = renames
            .iter()
            .filter_map(|(from, to)| self.modes.remove(from).map(|mode| (to, mode)))
            .collect();
        self.modes.extend(moved.into_iter().map(|(to, mode)| (to.clone(), mode)));
    }
}

impl Eval<'_> {
    /// `file "P" mode`: the old tree and the new tree have the file, and its mode changes.
    pub(crate) fn mode_file(&mut self, path: &str) -> Result<Done, String> {
        let old = self.trees.old_path(path);
        let new = self.trees.renames.get(old).map_or(old, String::as_str);
        if !self.trees.old_files.contains(old) || !self.trees.new_files.contains(new) {
            return Err(format!(
                "`file \"{path}\" mode`: the old tree and the new tree must both have the file; `add file` states a new file with its mode"
            ));
        }
        let (from, to) = (self.trees.modes.0.get(old), self.trees.modes.1.get(new));
        if from == to {
            return Err(format!(
                "the mode of \"{path}\" does not change: it is {} in the two trees",
                Mode::shown(from)
            ));
        }
        self.file_ops.push(FileOp::Mode(new.to_string()));
        Ok((Vec::new(), vec![(path.to_string(), 1)]))
    }
}
