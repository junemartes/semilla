//! The packages and the modules of a Python project.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::paths::TreePath;
use crate::standard::MODULES;
use crate::wanted::Wanted;

/// How Semilla finds the type checker of Python.
pub const TY: Wanted = Wanted {
    name: "ty",
    setting: "SEMILLA_TY",
    install: "Install the package `ty`",
};

/// The folders from which an import starts.
pub struct Roots {
    /// The packages and the modules in each folder.
    folders: BTreeMap<String, BTreeSet<String>>,
    /// True when the top folder of the tree is a package. Its name is the name of the copy of the tree.
    is_package: bool,
}

impl Roots {
    #[must_use]
    pub fn of<'p>(paths: &(impl Iterator<Item = &'p str> + Clone)) -> Roots {
        let paths = || paths.clone();
        let is_start = |path: &str| matches!(path.names().last(), Some(&("__init__.py" | "__init__.pyi")));
        let mut packages: BTreeSet<&str> = paths().filter(|path| is_start(path)).map(TreePath::folder).collect();
        let is_package = packages.remove("");
        let mut folders = BTreeMap::from([(String::new(), BTreeSet::new())]);
        paths().filter_map(|path| Roots::root(path, &packages)).for_each(|(root, name)| {
            folders.entry(root).or_default().insert(name);
        });
        Roots { folders, is_package }
    }

    /// The import root of a file, and the name of its package or of its module there.
    ///
    /// A folder of tests can have the name of a standard module, for example `tests/json`. It is no
    /// package for an import, because `import json` means the standard module.
    fn root(path: &str, packages: &BTreeSet<&str>) -> Option<(String, String)> {
        let names = path.names();
        let folders = (1..names.len()).map(|count| names[..count].join("/"));
        // The outermost package that has the file.
        let package = folders.into_iter().find(|folder| packages.contains(folder.as_str()));
        let top = package.as_ref().map_or(names.len(), |package| package.names().len());
        let outer = &names[..top - 1];
        let root = match outer.iter().position(|name| *name == "src") {
            Some(source) => source + 1,
            None if package.is_some() => outer.len(),
            None => return None,
        };
        let first = names[root].split('.').next().unwrap_or_default();
        let is_standard = root > 0 && MODULES.contains(&first);
        (!is_standard).then(|| (names[..root].join("/"), names[root..top].join("/")))
    }

    /// The files with the same import search are one project. Two import roots can have a package with
    /// one name, such as `tests`. A file of one of them does not import from the other one.
    #[must_use]
    pub fn projects<'p>(paths: impl Iterator<Item = &'p str> + Clone) -> BTreeMap<Imports, Vec<String>> {
        let roots = Roots::of(&paths);
        paths.fold(BTreeMap::new(), |mut all: BTreeMap<Imports, Vec<String>>, path| {
            all.entry(roots.imports(path)).or_default().push(path.to_string());
            all
        })
    }

    /// The import search of a file. Its own root comes first when a different root has a package with
    /// the same name.
    fn imports(&self, path: &str) -> Imports {
        let is_in = |path: &str, folder: &str| folder.is_empty() || path == folder || path.starts_with(&format!("{folder}/"));
        let full = |root: &str, name: &str| if root.is_empty() { name.to_string() } else { format!("{root}/{name}") };
        // The longest root that has the file is its own one.
        let own = self
            .folders
            .iter()
            .filter(|(root, _)| is_in(path, root))
            .max_by_key(|(root, _)| root.len());
        let inside: Vec<&String> = own
            .into_iter()
            .flat_map(|(root, names)| names.iter().filter(|name| is_in(path, &full(root, name))))
            .collect();
        let own = own.map_or("", |(root, _)| root.as_str());
        let others = self.folders.iter().filter(|(root, _)| *root != own);
        let rivals: BTreeSet<String> = others
            .flat_map(|(root, names)| names.iter().filter(|name| inside.contains(name)).map(|name| full(root, name)))
            .collect();
        let mut roots: Vec<&String> = self.folders.keys().collect();
        roots.sort_by_key(|root| (!rivals.is_empty() && *root != own, root.names().len(), *root));
        let shown = roots.into_iter().map(|root| if root.is_empty() { "." } else { root.as_str() });
        // A relative import needs the package of its file. The package of a file at the top is the top
        // folder, so the search starts in the folder above.
        let above = (self.is_package && own.is_empty()).then_some("..");
        Imports {
            roots: above.into_iter().chain(shown).map(str::to_string).collect(),
            hidden: rivals.iter().map(|path| Roots::pattern(path)).collect(),
        }
    }

    /// The pattern that fits only the path itself.
    fn pattern(path: &str) -> String {
        let plain = |letter: char| {
            if matches!(letter, '*' | '?' | '[') {
                format!("[{letter}]")
            } else {
                letter.to_string()
            }
        };
        path.chars().map(plain).collect()
    }
}

/// Where the imports of a file start.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Imports {
    /// The folders, in the order of the search.
    roots: Vec<String>,
    /// The patterns of the packages that the file does not import.
    hidden: Vec<String>,
}

impl Imports {
    /// The settings file of `ty`. `environment` has the other lines of the table `environment`.
    #[must_use]
    pub fn settings(&self, environment: &str) -> String {
        let Imports { roots, hidden } = self;
        format!(
            "[environment]\nroot = {}\n{environment}[src]\nexclude = {}\n",
            json!(roots),
            json!(hidden)
        )
    }
}
