//! The packages of the author for the copy of a tree.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::super::Tree;
use crate::paths::TreePath;

/// The folders of packages that a check shows to the compiler.
pub(super) struct Packages {
    /// The folder where the author works.
    author: PathBuf,
    /// The folders of packages of the author.
    pub(super) folders: Vec<PathBuf>,
}

impl Packages {
    /// The folder of the packages of a folder.
    pub(super) const FOLDER: &str = "node_modules";

    /// Each folder of packages: its place in the copy of the tree, and the folder of the author.
    fn homes(tree: &Tree) -> Vec<(PathBuf, PathBuf)> {
        let top = std::iter::once("");
        let folders = top.chain(tree.named("package.json").map(TreePath::folder).filter(|folder| !folder.is_empty()));
        let homes = folders.filter_map(|folder| folder.join(Packages::FOLDER));
        homes.filter_map(|home| Some((tree.copy.join(&home), tree.installed(&home)?))).collect()
    }

    /// The times of the folders that change when the author installs a package.
    pub(super) fn times(tree: &Tree) -> String {
        let homes = Packages::homes(tree).into_iter().map(|(_, own)| own);
        let folders = homes.flat_map(|home| {
            let entries = std::fs::read_dir(&home).into_iter().flatten().flatten().map(|entry| entry.path());
            let is_group = |path: &PathBuf| path.file_name().is_some_and(|name| name.as_encoded_bytes().starts_with(b"@"));
            let mut groups: Vec<PathBuf> = entries.filter(is_group).collect();
            groups.sort();
            std::iter::once(home).chain(groups)
        });
        let times = folders.map(|folder| {
            let time = std::fs::metadata(&folder).and_then(|data| data.modified()).ok();
            format!("{} {time:?}", folder.display())
        });
        times.collect::<Vec<_>>().join("\n")
    }

    /// Makes a link in the copy of the tree for each package of the author. A package of the tree
    /// itself gets a link to its copy, because the folder of the author can have a different text.
    pub(super) fn show(tree: &Tree) -> Result<Packages> {
        let author = std::fs::canonicalize(&tree.author).with_context(|| format!("cannot find {}", tree.author.display()))?;
        let homes = Packages::homes(tree);
        homes.iter().try_for_each(|(to, own)| Packages::link(own, to, (&author, &tree.copy)))?;
        Ok(Packages {
            folders: homes.into_iter().map(|(_, own)| own).collect(),
            author,
        })
    }

    /// Links each entry of the folder `own`. The packages of an organization are in a folder of their
    /// own: `@types/react`. A name with a point is a folder of the package manager.
    fn link(own: &Path, to: &Path, (author, copy): (&Path, &Path)) -> Result<()> {
        let context = || format!("cannot show the packages of {}", own.display());
        std::fs::create_dir_all(to).with_context(context)?;
        std::fs::read_dir(own).with_context(context)?.try_for_each(|entry| {
            let (path, name) = entry.map(|entry| (entry.path(), entry.file_name())).with_context(context)?;
            let first = name.as_encoded_bytes().first().copied();
            if first == Some(b'.') {
                return Ok(());
            }
            if first == Some(b'@') && !path.is_symlink() {
                return Packages::link(&path, &to.join(name), (author, copy));
            }
            // A link of the author can lead to nothing.
            let Ok(real) = std::fs::canonicalize(&path) else { return Ok(()) };
            let target = Packages::own(author, &real).map_or_else(|| real.clone(), |own| copy.join(own));
            std::os::unix::fs::symlink(target, to.join(name)).with_context(context)
        })
    }

    /// The path in the tree of a package of the tree itself.
    fn own<'p>(author: &Path, real: &'p Path) -> Option<&'p Path> {
        let path = real.strip_prefix(author).ok()?;
        path.iter().all(|part| part != Packages::FOLDER).then_some(path)
    }

    /// True when the author installed the package of an import: `@types/node/fs` is in `@types/node`.
    /// It is false for a package of the tree itself: its files can be the output of a build, and the
    /// copy of the tree has no output.
    pub(super) fn is_shown(&self, import: &str) -> bool {
        let count = if import.starts_with('@') { 2 } else { 1 };
        let package = import.names().into_iter().take(count).collect::<Vec<_>>().join("/");
        let mut found = self.folders.iter().filter_map(|folder| std::fs::canonicalize(folder.join(&package)).ok());
        found.any(|real| Packages::own(&self.author, &real).is_none())
    }
}
