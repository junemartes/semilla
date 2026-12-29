//! The language server `ty`, for Python.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;
use serde_json::json;

use super::described::{Checkout, Described, Project};
use super::hover::Hover;
use super::packages::NoInstaller;
use super::program::Workplace;
use super::setup::Setup;
use super::sources::Root;
use super::standard::MODULES;
use super::tool::Tool;
use crate::paths::TreePath;

#[derive(Clone, Copy, Debug)]
pub struct Python;

/// The end of the text about a type parameter: how the type changes with it.
static VARIANCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" \((?:in|co|contra|bi)variant\)$").expect("a correct pattern"));

/// The text about a special form of `typing`, such as an alias of a union.
static SPECIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^<(?:[\w.]+ )?special-form '(.*)'>$").expect("a correct pattern"));

/// The folder of an environment with no package, out of the tree. With no environment, `ty` reads
/// the packages of this computer.
const ENVIRONMENT: &str = "../environment";

/// The folders of the stubs in the home folder of `ty`.
const STUBS: &str = ".cache/ty/vendored/typeshed";

impl Tool for Python {
    const NAME: &'static str = "ty";

    /// The text about a variable is only its type. The text about a class can be the value of the
    /// class: `<class 'Box'>`. The text about a module says only its name.
    fn signature(hover: &Hover, name: &str) -> String {
        let code = hover.parts().map_or("", |(code, _)| code);
        let code = VARIANCE.find(code).map_or(code, |found| &code[..found.start()]);
        let is_item = ["def ", "class ", "async def ", "(", "bound method "]
            .iter()
            .any(|start| code.starts_with(start));
        if code.starts_with("<module ") {
            String::new()
        } else if code.is_empty() || is_item {
            code.to_string()
        } else if code.starts_with("<class ") {
            format!("class {name}")
        } else if let Some(form) = SPECIAL.captures(code) {
            format!("{name} = {}", &form[1])
        } else {
            format!("{name}: {code}")
        }
    }

    fn documentation(hover: &Hover) -> Option<&str> {
        let (_, text) = hover.parts()?;
        text.strip_prefix("---").map(str::trim).filter(|text| !text.is_empty())
    }
}

impl Described for Python {
    type Installer = NoInstaller;

    const SETTING: &'static str = "SEMILLA_TY";
    const INSTALL: &'static str = "Install the package `ty`";
    const LANGUAGES: &'static [(&'static str, &'static str)] = &[("py", "python"), ("pyi", "python")];

    const UNKNOWN_IMPORT: &'static str = "ty does not have each package that the project imports. A type from such a package shows as `Unknown`.";

    fn version(program: &Path) -> Result<String> {
        Setup::version(program, "--version")
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    /// Two import roots can have a package with one name, such as `tests`. For a file of one of
    /// them, the server does not read the other one. So the files with the same description are
    /// one project.
    fn projects(_: &Path, tree: &Checkout) -> Vec<Project> {
        let roots = Roots::of(tree);
        let files = tree.files.keys();
        let projects = files.fold(BTreeMap::new(), |mut all: BTreeMap<String, Vec<String>>, path| {
            all.entry(roots.config(path)).or_default().push(path.clone());
            all
        });
        let environment = format!("{ENVIRONMENT}/lib/python3.14/site-packages/README.txt");
        let projects = projects.into_iter().map(|(config, files)| Project {
            config: vec![("ty.toml".to_string(), config), (environment.clone(), String::new())],
            files,
        });
        projects.collect()
    }

    fn setup(program: &Path, place: &Workplace) -> Result<Setup> {
        Ok(Setup {
            program: program.to_path_buf(),
            arguments: vec!["server".into()],
            libraries: vec![Root {
                folder: place.temporary.join(STUBS),
                shown: "/typeshed",
                grows: true,
            }],
            ..Setup::default()
        })
    }
}

/// The folders from which an import starts, with the packages and the modules in each of them.
struct Roots(BTreeMap<String, BTreeSet<String>>);

impl Roots {
    fn of(tree: &Checkout) -> Roots {
        let paths = || tree.files.keys().map(String::as_str);
        let is_start = |path: &str| matches!(path.names().last(), Some(&("__init__.py" | "__init__.pyi")));
        let packages: BTreeSet<&str> = paths()
            .filter(|path| is_start(path))
            .map(TreePath::folder)
            .filter(|folder| !folder.is_empty())
            .collect();
        let mut roots = BTreeMap::from([(String::new(), BTreeSet::new())]);
        paths().filter_map(|path| Roots::root(path, &packages)).for_each(|(root, name)| {
            roots.entry(root).or_default().insert(name);
        });
        Roots(roots)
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

    /// The description for a file. Its own root comes first when a different root has a package with
    /// the same name.
    fn config(&self, path: &str) -> String {
        let is_in = |path: &str, folder: &str| folder.is_empty() || path == folder || path.starts_with(&format!("{folder}/"));
        let full = |root: &str, name: &str| if root.is_empty() { name.to_string() } else { format!("{root}/{name}") };
        // The longest root that has the file is its own one.
        let own = self.0.iter().filter(|(root, _)| is_in(path, root)).max_by_key(|(root, _)| root.len());
        let inside: Vec<&String> = own
            .into_iter()
            .flat_map(|(root, names)| names.iter().filter(|name| is_in(path, &full(root, name))))
            .collect();
        let own = own.map_or("", |(root, _)| root.as_str());
        let others = self.0.iter().filter(|(root, _)| *root != own);
        let rivals: BTreeSet<String> = others
            .flat_map(|(root, names)| names.iter().filter(|name| inside.contains(name)).map(|name| full(root, name)))
            .collect();
        let mut roots: Vec<&String> = self.0.keys().collect();
        roots.sort_by_key(|root| (!rivals.is_empty() && *root != own, root.names().len(), *root));
        let shown = roots.into_iter().map(|root| if root.is_empty() { "." } else { root.as_str() });
        let hidden = rivals.iter().map(|path| Roots::pattern(path));
        format!(
            "[environment]\nroot = {}\npython = {}\npython-platform = \"all\"\n[src]\nexclude = {}\n",
            json!(shown.collect::<Vec<_>>()),
            json!(ENVIRONMENT),
            json!(hidden.collect::<Vec<_>>()),
        )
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
