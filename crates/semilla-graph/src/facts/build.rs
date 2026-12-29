//! What the last build of the author tells about a project.

use std::collections::BTreeMap;
use std::path::Path;

use semilla_tools::paths::TreePath;
use semilla_tools::setup::Root;

/// The options of the compiler for the files of a project. With no build, all parts are empty.
#[derive(Clone, Debug, Default)]
pub(super) struct Build {
    /// The options of each file that the build compiles. A path starts at the top of the tree.
    pub(super) options: BTreeMap<String, Vec<String>>,
    /// The folders out of the tree that the options name. The server can read them.
    pub(super) folders: Vec<Root>,
    /// A text that changes with the options and with the files in the folders.
    pub(super) digest: String,
}

/// Where the build of a project is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Origin<'p> {
    /// The folder where the author works. It has the files that the build wrote.
    pub(super) author: &'p Path,
    /// The new tree and the old tree. A file of a tree is a part of the change set, so it is no file of
    /// the build.
    pub(super) trees: [&'p Path; 2],
}

impl Build {
    /// The options for a file: its own ones, or those of the nearest file with options. The nearest one
    /// is in the innermost folder around both.
    pub(super) fn nearest(&self, path: &str) -> Option<(&str, &[String])> {
        let own = self.options.get_key_value(path);
        let near = || {
            path.folders().find_map(|folder| {
                let start = if folder.is_empty() { String::new() } else { format!("{folder}/") };
                self.options.range(start.clone()..).next().filter(|(known, _)| known.starts_with(&start))
            })
        };
        own.or_else(near).map(|(known, options)| (known.as_str(), options.as_slice()))
    }
}
