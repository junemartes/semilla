//! The files that Semilla writes for an installation.
//!
//! A `package.json` and the settings of a package manager can name a program, a script, a hook, or a
//! file on a different server. The new files have only the names and the versions of the packages,
//! and the folders of the project that are packages. A lock file has no such setting, so it stays as
//! it is. No other file of the project is there for the package manager, for example no `.npmrc`.

use std::path::{Path, PathBuf};

use semilla_tools::paths::TreePath;
use serde_json::{Map, Value};

use super::super::described::Checkout;
use super::PACKAGES;
use super::manager::Manager;

/// The tables of a manifest with the version of each package. An installation always gets the
/// packages of the first two.
const DEPENDENCIES: &[&str] = &["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"];

/// The tables of a manifest that replace versions. A table can have tables in it.
const REPLACEMENTS: &[&str] = &["overrides", "resolutions"];

/// The other parts of a manifest that an installation needs.
const PARTS: &[&str] = &["name", "version", "private", "workspaces", "peerDependenciesMeta"];

/// The forms of a version that name a folder.
const LINKS: &[&str] = &["link:", "file:", "portal:"];

/// The settings of a package manager that name packages, versions, and folders of packages.
const SETTINGS: &[&str] = &[
    "autoInstallPeers",
    "catalog",
    "catalogs",
    "dedupePeerDependents",
    "dedupePeers",
    "excludeLinksFromLockfile",
    "ignoredOptionalDependencies",
    "injectWorkspacePackages",
    "linkWorkspacePackages",
    "overrides",
    "packageExtensions",
    "packages",
    "peerDependencyRules",
];

/// A `package.json`.
pub(super) struct Manifest(Map<String, Value>);

impl std::fmt::Display for Manifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", Value::Object(self.0.clone()))
    }
}

impl Manifest {
    pub(super) const NAME: &str = "package.json";

    /// The manifest of a private package with some packages that can be missing.
    pub(super) fn of_optional(packages: Map<String, Value>) -> Manifest {
        let parts = [("private", Value::Bool(true)), ("optionalDependencies", Value::Object(packages))];
        Manifest(parts.map(|(name, value)| (name.to_string(), value)).into_iter().collect())
    }

    /// Reads a manifest. Test data of a project can have a manifest with an error: it gives `None`.
    pub(super) fn parse(text: &str) -> Option<Manifest> {
        serde_json::from_str(text).ok().map(Manifest)
    }

    /// The manifest in a folder of the computer.
    pub(super) fn read(folder: &Path) -> Option<Manifest> {
        Manifest::parse(&std::fs::read_to_string(folder.join(Manifest::NAME)).ok()?)
    }

    /// The folder and the text of each manifest of a tree.
    pub(super) fn all(tree: &Checkout) -> impl Iterator<Item = (&str, &str)> {
        let manifests = tree.manifests.iter().filter(|(path, _)| path.file_name() == Manifest::NAME);
        manifests.map(|(path, text)| (path.folder(), text.as_str()))
    }

    pub(super) fn text(&self, part: &str) -> Option<&str> {
        self.0.get(part)?.as_str()
    }

    /// The name and the version of the package.
    pub(super) fn identity(&self) -> Option<(&str, &str)> {
        self.text("name").zip(self.text("version"))
    }

    /// The names of the packages that the manifest has.
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        DEPENDENCIES.iter().flat_map(|table| self.table(table))
    }

    /// The names of the packages that an installation always gets.
    pub(super) fn needed(&self) -> impl Iterator<Item = &str> {
        DEPENDENCIES[..2].iter().flat_map(|table| self.table(table))
    }

    fn table(&self, name: &str) -> impl Iterator<Item = &str> {
        let table = self.0.get(name).and_then(Value::as_object);
        table.into_iter().flat_map(|table| table.keys().map(String::as_str))
    }

    /// The folder and the manifest of the package that the folder `own` of the tree in `to` imports
    /// as `name`.
    pub(super) fn installed(to: &Path, own: &str, name: &str) -> Option<(PathBuf, Manifest)> {
        std::iter::once(own).chain(own.folders()).find_map(|own| {
            let place = to.join(own).join(PACKAGES).join(name);
            Manifest::read(&place).map(|manifest| (place, manifest))
        })
    }

    /// True for an installed package in `folder` that has its own declarations.
    pub(super) fn has_types(&self, folder: &Path) -> bool {
        let exports = self.0.get("exports").is_some_and(|exports| exports.to_string().contains(".d."));
        let main = Path::new(self.text("main").unwrap_or("index.js")).with_extension("d.ts");
        let named = ["types", "typings"].iter().any(|part| self.0.contains_key(*part));
        named || exports || folder.join(main).is_file() || folder.join("index.d.ts").is_file()
    }

    /// The manifest for a package manager. `has_folder` accepts the path of a folder of the project
    /// that is a package. A package with a version that names a different server is not there.
    pub(super) fn for_manager(self, manager: &Manager, has_folder: impl Fn(&str) -> bool) -> Manifest {
        let keeps = |version: &str| {
            let folder = LINKS.iter().find_map(|form| version.strip_prefix(form));
            manager.knows(version) && folder.is_none_or(&has_folder)
        };
        let parts = self.0.into_iter().filter_map(|(name, value)| {
            let is_table = [DEPENDENCIES, REPLACEMENTS].concat().contains(&name.as_str());
            let value = if is_table { Manifest::kept(value, &keeps)? } else { value };
            (is_table || PARTS.contains(&name.as_str())).then_some((name, value))
        });
        Manifest(parts.collect())
    }

    /// The parts of a table whose versions `keeps` accepts.
    fn kept(value: Value, keeps: &impl Fn(&str) -> bool) -> Option<Value> {
        match value {
            Value::String(version) => keeps(&version).then_some(Value::String(version)),
            Value::Object(table) => {
                let kept = table.into_iter().filter_map(|(name, value)| Some((name, Manifest::kept(value, keeps)?)));
                Some(Value::Object(kept.collect()))
            }
            _ => None,
        }
    }
}

/// The settings of a package manager in the YAML format: `name: value`, with the lines of a long
/// value after it.
pub(super) struct Settings<'t>(pub(super) &'t str);

impl Settings<'_> {
    pub(super) const PNPM: &str = "pnpm-workspace.yaml";
    pub(super) const YARN: &str = ".yarnrc.yml";
}

/// Only the settings of [`SETTINGS`]. In YAML, the name of a setting starts at the start of a line.
/// Each line that does not start with a letter of such a name, a space, or the `-` of a list ends
/// the setting before it.
impl std::fmt::Display for Settings<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut is_kept = false;
        self.0.lines().try_for_each(|line| {
            if !line.is_empty() && !line.starts_with([' ', '#']) && !line.starts_with("- ") {
                is_kept = line.split_once(':').is_some_and(|(name, _)| SETTINGS.contains(&name));
            }
            if is_kept { writeln!(f, "{line}") } else { Ok(()) }
        })
    }
}
