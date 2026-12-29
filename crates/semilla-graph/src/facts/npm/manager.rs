//! The package managers, and the folders of a project where one of them runs.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;
use semilla_tools::paths::TreePath;

use super::super::described::Checkout;
use super::super::packages::Installer as _;
use super::Npm;
use super::manifest::{Manifest, Settings};

/// A package manager.
pub(super) struct Manager {
    /// The name of its program.
    pub(super) name: &'static str,
    /// The files that show that a project uses it.
    files: &'static [&'static str],
    /// A text in these files, for two managers with one name of the lock file.
    mark: &'static str,
    /// The package of the program, with the version that Semilla uses. npm has none.
    package: Option<&'static str>,
    options: &'static [&'static str],
    /// The forms of a version that name a package of the tree or a different entry of a manifest.
    forms: &'static [&'static str],
}

/// The options stop each script and each hook. A package that is only for one kind of computer is
/// optional: it is large, and it has no types.
const MANAGERS: [Manager; 4] = [
    Manager {
        name: "pnpm",
        files: &["pnpm-lock.yaml", Settings::PNPM],
        mark: "",
        package: Some("pnpm@11.29.1"),
        options: &["install", "--ignore-scripts", "--ignore-pnpmfile", "--no-optional"],
        forms: &["npm:", "workspace:", "catalog:", "link:", "file:"],
    },
    Manager {
        name: "yarn",
        files: &["yarn.lock", Settings::YARN],
        mark: "__metadata:",
        package: Some("@yarnpkg/cli-dist@4.19.0"),
        options: &["install", "--mode=skip-build"],
        forms: &["npm:", "workspace:", "catalog:", "link:", "file:", "portal:"],
    },
    Manager {
        name: "yarn",
        files: &["yarn.lock"],
        mark: "",
        package: Some("yarn@1.22.22"),
        options: &[
            "install",
            "--ignore-scripts",
            "--ignore-optional",
            "--ignore-engines",
            "--non-interactive",
        ],
        forms: &["npm:", "link:", "file:"],
    },
    Manager {
        name: "npm",
        files: &["package-lock.json", "npm-shrinkwrap.json"],
        mark: "",
        package: None,
        options: &["install", "--ignore-scripts", "--omit=optional", "--force", "--no-audit", "--no-fund"],
        forms: &["npm:", "file:"],
    },
];

impl Manager {
    /// npm for a manifest whose packages are all optional: it leaves out a package that does not
    /// exist.
    pub(super) const DECLARATIONS: Manager = Manager {
        name: "npm",
        files: &[],
        mark: "",
        package: None,
        options: &["install", "--ignore-scripts", "--no-audit", "--no-fund"],
        forms: &[],
    };

    /// The manager of a project with no lock file.
    const NPM: Option<&Manager> = MANAGERS.last();

    /// The manager that the files of a folder show.
    fn of(files: &[(&str, &str)]) -> Option<&'static Manager> {
        MANAGERS.iter().find(|manager| {
            let mut own = files.iter().filter(|(path, _)| manager.files.contains(path));
            own.any(|(_, text)| text.contains(manager.mark))
        })
    }

    /// True for the name of a file that a package manager reads.
    pub(super) fn reads(name: &str) -> bool {
        MANAGERS.iter().any(|manager| manager.files.contains(&name))
    }

    /// The arguments of npm.
    pub(super) fn arguments(&self) -> impl Iterator<Item = &'static str> {
        let program = self.package.map(|package| ["exec", "--yes", "--package", package, "--", self.name]);
        program.into_iter().flatten().chain(self.options.iter().copied())
    }

    /// True when the version `version` in a manifest names a package of the registry, or has a form
    /// that this manager knows.
    pub(super) fn knows(&self, version: &str) -> bool {
        !version.contains([':', '/']) || self.forms.iter().any(|form| version.starts_with(form))
    }
}

/// One run of a package manager.
pub(super) struct Installation<'t> {
    /// The folder of the tree where it runs. The top of the tree is empty.
    pub(super) folder: &'t str,
    pub(super) manager: &'static Manager,
    /// The files below the folder that the manager reads.
    files: Vec<(&'t str, &'t str)>,
}

impl<'t> Installation<'t> {
    /// The main installations of a tree: one for each folder with a lock file, and one for each
    /// folder with a manifest and no manifest above it. An installation reads the manifests in all
    /// folders below its own, so the deepest folder comes first. A folder with no changed file gets
    /// no packages: a project can have some hundreds of examples.
    pub(super) fn main(_: &Path, tree: &'t Checkout) -> Vec<Installation<'t>> {
        let folders: Vec<&str> = Manifest::all(tree).map(|(folder, _)| folder).collect();
        let is_first = |folder: &str| !folders.iter().any(|above| folder != *above && folder.inside(above).is_some());
        let is_changed = |folder: &str| tree.changed.iter().any(|path| path.inside(folder).is_some());
        let changed = folders.iter().filter(|folder| is_changed(folder));
        let mut all: Vec<Installation<'t>> = changed
            .filter_map(|folder| {
                let files = Installation::files(tree, folder);
                let manager = Manager::of(&files).or_else(|| Manager::NPM.filter(|_| is_first(folder)))?;
                Some(Installation { folder, manager, files })
            })
            .filter(Installation::has_packages)
            .collect();
        all.sort_by_key(|install| std::cmp::Reverse(install.folder.names().len()));
        all
    }

    /// The installations that a tree in the folder `to` needs after the main ones: a folder with a
    /// manifest and with no lock file can be a project of its own, such as an example, or a part of
    /// the project above it. In a part, each package is there.
    pub(super) fn others(to: &Path, tree: &'t Checkout) -> Vec<Installation<'t>> {
        let folders: Vec<&str> = Manifest::all(tree).map(|(folder, _)| folder).collect();
        let nearest = |path: &String| {
            let above = folders.iter().filter(|folder| path.inside(folder).is_some());
            above.max_by_key(|folder| folder.len()).copied()
        };
        let folders: BTreeSet<&str> = tree.changed.iter().filter_map(nearest).collect();
        let all = folders.into_iter().filter_map(|folder| {
            let (files, manager) = (Installation::files(tree, folder), Manager::NPM?);
            let (_, text) = files.iter().find(|(path, _)| *path == Manifest::NAME)?;
            let manifest = Manifest::parse(text)?.for_manager(manager, |_| false);
            let is_there = |name| Manifest::installed(to, folder, name).is_some();
            let is_missing = !manifest.needed().all(is_there);
            (is_missing && Manager::of(&files).is_none()).then_some(Installation { folder, manager, files })
        });
        all.collect()
    }

    /// The files in a folder that a manager reads.
    fn files(tree: &'t Checkout, folder: &str) -> Vec<(&'t str, &'t str)> {
        let manifests = tree.manifests.iter().filter(|(path, _)| Npm::is_manifest(path.file_name()));
        let inside = manifests.filter_map(|(path, text)| Some((path.as_str().inside(folder)?, text.as_str())));
        inside.collect()
    }

    fn has_packages(&self) -> bool {
        let manifests = self.files.iter().filter(|(path, _)| path.file_name() == Manifest::NAME);
        let mut manifests = manifests.filter_map(|(_, text)| Manifest::parse(text));
        manifests.any(|manifest| manifest.names().next().is_some())
    }

    /// The name of the packages in a message.
    pub(super) fn part(&self) -> String {
        if self.folder.is_empty() {
            "packages".to_string()
        } else {
            format!("packages of `{}`", self.folder)
        }
    }

    /// Writes the files of the installation in its folder `to`.
    pub(super) fn write(&self, to: &Path) -> Result<()> {
        let is_package = |folder: &str| self.files.iter().any(|(path, _)| path.inside(folder) == Some(Manifest::NAME));
        self.files.iter().try_for_each(|(path, text)| {
            let text = if path.file_name() == Manifest::NAME {
                let is_there = |other: &str| path.folder().join(other).is_some_and(|other| is_package(&other));
                let manifest = Manifest::parse(text).map(|manifest| manifest.for_manager(self.manager, is_there));
                manifest.map_or_default(|manifest| manifest.to_string())
            } else if [Settings::PNPM, Settings::YARN].contains(&path.file_name()) {
                Settings(text).to_string()
            } else {
                (*text).to_string()
            };
            Checkout::write_file(&to.join(path), &text)
        })
    }
}
