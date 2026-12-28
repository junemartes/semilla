//! The files of a source tree, their digest, and their copy.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use super::text::on_all_cores;

/// The files that describe a project or give settings to rust-analyzer. A setting can name a
/// program, and rust-analyzer starts it. So the copy of a tree has none of these files:
/// rust-analyzer reads a project only from its cargo manifests.
const SETTINGS: [&str; 3] = ["rust-analyzer.toml", "rust-project.json", ".rust-project.json"];

/// The folder of the cargo configuration. A configuration can name a program too: a wrapper of
/// the compiler, or a library that the loader puts in each process.
const CARGO_FOLDER: &str = ".cargo";

/// The file at the root of each project that cargo builds.
pub(super) const MANIFEST: &str = "Cargo.toml";

/// The files of a source tree.
pub(super) struct Tree {
    root: PathBuf,
    /// The path of each file and of each link, relative to the root, in order.
    files: Vec<PathBuf>,
}

impl Tree {
    /// Reads the names of the files. The data of git is not a part of the tree.
    pub(super) fn read(root: &Path) -> Result<Tree> {
        let mut files = Vec::new();
        Tree::add(root, Path::new(""), &mut files).with_context(|| format!("cannot read the folder {}", root.display()))?;
        files.sort();
        Ok(Tree {
            root: root.to_path_buf(),
            files,
        })
    }

    fn add(root: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
        std::fs::read_dir(root.join(folder))?.try_for_each(|entry| {
            let entry = entry?;
            let path = folder.join(entry.file_name());
            if entry.file_name() == ".git" {
                return Ok(());
            }
            if entry.file_type()?.is_dir() {
                return Tree::add(root, &path, files);
            }
            files.push(path);
            Ok(())
        })
    }

    /// True when the root of the tree has a file or a link with this name.
    pub(super) fn has(&self, name: &str) -> bool {
        self.files.iter().any(|path| path == Path::new(name))
    }

    /// The paths of the Rust files.
    pub(super) fn rust_files(&self) -> Vec<String> {
        let rust = self.files.iter().filter(|path| path.extension() == Some(OsStr::new("rs")));
        rust.filter_map(|path| path.to_str().map(str::to_string)).collect()
    }

    /// The path and the text of each file that `accepts` its path, in order. A link and a file that
    /// is not a UTF-8 text are no part of the result.
    pub(super) fn texts(&self, accepts: impl Fn(&str) -> bool) -> impl Iterator<Item = (String, String)> {
        let paths = self.files.iter().filter_map(|path| path.to_str());
        let files = paths.filter(move |path| accepts(path)).map(|path| (path, self.root.join(path)));
        files
            .filter(|(_, full)| !full.is_symlink())
            .filter_map(|(path, full)| Some((path.to_string(), std::fs::read_to_string(full).ok()?)))
    }

    #[cfg(test)]
    pub(super) fn files(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(PathBuf::as_path)
    }

    /// The digest of the names and the contents of all files.
    pub(super) fn digest(&self) -> Result<[u8; 32]> {
        let files = on_all_cores(&self.files, |path| self.file_digest(path));
        let mut all = Sha256::new();
        files.into_iter().try_for_each(|digest| digest.map(|digest| all.update(digest)))?;
        Ok(all.finalize().into())
    }

    /// The digest of the name of one file and of its content. The content of a link is its target.
    fn file_digest(&self, path: &Path) -> Result<[u8; 32]> {
        let full = self.root.join(path);
        let (kind, content) = if full.is_symlink() {
            (b'l', std::fs::read_link(&full).map(|target| target.into_os_string().into_encoded_bytes()))
        } else {
            (b'f', std::fs::read(&full))
        };
        let content = content.with_context(|| format!("cannot read {}", full.display()))?;
        let mut digest = Sha256::new();
        digest.update([kind]);
        digest.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
        digest.update(content);
        Ok(digest.finalize().into())
    }

    /// Copies the tree to the new folder `to`, with no file of [`SETTINGS`]. With no
    /// `project_code`, the copy also has no cargo configuration.
    pub(super) fn copy(&self, to: &Path, project_code: bool) -> Result<()> {
        let stays = |path: &&PathBuf| {
            let mut names = path.iter();
            !SETTINGS.iter().any(|name| path.file_name() == Some(OsStr::new(name))) && (project_code || names.all(|name| name != CARGO_FOLDER))
        };
        std::fs::create_dir_all(to).with_context(|| format!("cannot make the folder {}", to.display()))?;
        self.files.iter().filter(stays).try_for_each(|path| {
            let (from, to) = (self.root.join(path), to.join(path));
            Tree::copy_file(&from, &to).with_context(|| format!("cannot copy {} to {}", from.display(), to.display()))
        })
    }

    fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
        to.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        #[cfg(unix)]
        if from.is_symlink() {
            return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
        }
        std::fs::copy(from, to).map(|_| ())
    }
}
