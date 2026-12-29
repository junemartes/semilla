//! The modules of a tree of Python: which import and which name must be there.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::super::{Checker as _, Kind, Tree};
use super::Ty;
use crate::paths::TreePath;

/// An import of all names of a module.
static ALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*from\s+\S+\s+import\s+\*").expect("a correct pattern"));

/// The modules of a tree.
pub(super) struct Modules<'t> {
    tree: &'t Tree,
    /// Each path with no end: `shop/cart` for `shop/cart.py`, and `shop` for `shop/__init__.py`.
    stems: BTreeSet<&'t str>,
}

impl<'t> Modules<'t> {
    /// The ends of the files of a module after its path.
    const ENDS: [&'static str; 4] = [".py", ".pyi", "/__init__.py", "/__init__.pyi"];

    /// The code with which a module makes its names when it runs.
    const MAKERS: [&'static str; 2] = ["globals()", "sys.modules"];

    pub(super) fn of(tree: &'t Tree) -> Modules<'t> {
        let sources = tree.files.iter().filter(|path| Ty::is_source(path));
        let stems = sources.filter_map(|path| path.rsplit_once('.')).map(|(stem, _)| stem);
        Modules {
            tree,
            stems: stems.map(|stem| stem.strip_suffix("/__init__").unwrap_or(stem)).collect(),
        }
    }

    /// True for the path of a module, from any import root: `src/shop/cart` for `shop/cart`.
    fn ends(path: &str, end: &str) -> bool {
        path.strip_suffix(end).is_some_and(|start| start.is_empty() || start.ends_with('/'))
    }

    /// The kind of a name that the file does not define. An import of all names can define it.
    pub(super) fn name(&self, file: &str) -> Kind {
        let text = self.tree.text(file).unwrap_or_default();
        if ALL.is_match(&text) { Kind::Name } else { Kind::Undefined }
    }

    /// The kind of an error about a name that the module `name` does not have, for a module of the
    /// tree. An import of the name stops the program. A module can make its names when it runs, so
    /// that `ty` does not see them.
    pub(super) fn member(&self, name: &str) -> Option<Kind> {
        let path = name.replace('.', "/");
        let mut homes = self.stems.iter().filter(|stem| Modules::ends(stem, &path)).peekable();
        homes.peek()?;
        let sources = homes.flat_map(|stem| Modules::ENDS.map(|end| self.tree.text(&format!("{stem}{end}"))));
        let is_made = sources.flatten().any(|text| Modules::MAKERS.iter().any(|maker| text.contains(maker)));
        (!is_made).then_some(Kind::Undefined)
    }

    /// True when a `try` has the line in its block.
    pub(super) fn is_tried(&self, file: &str, line: usize) -> bool {
        let text = self.tree.text(file).unwrap_or_default();
        let before: Vec<&str> = text.lines().take(line).filter(|line| !line.trim().is_empty()).collect();
        let indent = |line: &str| line.len() - line.trim_start().len();
        // From the line up to its outermost block: each line with a smaller indent opens a block.
        let mut blocks = before.iter().rev().scan(usize::MAX, |inner, line| {
            let is_open = indent(line) < *inner;
            *inner = indent(line).min(*inner);
            Some(is_open.then_some(line.trim_start()))
        });
        blocks.any(|line| line.is_some_and(|line| line.starts_with("try:")))
    }

    /// The kind of an import that `ty` cannot follow. `file` has the import, and `name` is the module.
    ///
    /// It is an error when the first part of the name is a module of the tree and the full name is
    /// none. A module that is there has an import root that `ty` does not know. A different name is a
    /// package that the author does not have.
    pub(super) fn import(&self, file: &str, name: &str) -> Kind {
        let dots = name.len() - name.trim_start_matches('.').len();
        let path = name[dots..].replace('.', "/");
        let unknown = || Kind::Unknown(name.to_string());
        if dots > 0 {
            let folder = file.folders().nth(dots - 1);
            let stem = folder.and_then(|folder| TreePath::join(folder, &path));
            return if stem.is_some_and(|stem| self.tree.is_made(&stem)) {
                unknown()
            } else {
                Kind::Certain
            };
        }
        let first = path.names().first().copied().unwrap_or_default();
        let folders = self.stems.iter().flat_map(|stem| std::iter::once(*stem).chain(stem.folders()));
        let homes: BTreeSet<&str> = folders.filter(|stem| Modules::ends(stem, first)).collect();
        let is_there = self.stems.iter().any(|stem| Modules::ends(stem, &path));
        let is_made = homes
            .iter()
            .any(|home| TreePath::join(home.folder(), &path).is_some_and(|stem| self.tree.is_made(&stem)));
        if homes.is_empty() || is_there || is_made {
            unknown()
        } else {
            Kind::Certain
        }
    }
}
