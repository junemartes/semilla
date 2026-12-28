//! The packages that the sources of a project import.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::described::Checkout;
use super::program::Workplace;

/// A program that gets the packages of a project.
pub(super) trait Installer: Clone + std::fmt::Debug {
    /// True when the program connects to a registry. Then it runs only in a full sandbox, and only
    /// in a command that can run code of the project: the project names what the program reads.
    const USES_NETWORK: bool;

    /// Finds the program on this computer.
    fn find() -> Result<Self>;

    /// The version text of the program. It is a part of the identity of the facts.
    fn version(&self) -> String;

    /// True for the name of a file that tells which packages a project needs.
    fn is_manifest(name: &str) -> bool;

    /// Gets the packages of some trees. The program writes them to the folder of each tree. The
    /// result has one text for each part of a project that has no packages.
    fn install(&self, place: &Workplace, trees: &[(&Path, &Checkout)], progress: &impl Fn(&str)) -> Result<Vec<String>>;

    /// The packages of the tree in `folder`.
    fn packages(place: &Workplace, folder: &Path, tree: &Checkout) -> Packages;
}

/// The parts of an installation that failed.
pub(super) struct Report<'p, P> {
    /// The name of the installer.
    name: &'static str,
    progress: &'p P,
    pub(super) problems: Vec<String>,
}

impl<'p, P: Fn(&str)> Report<'p, P> {
    pub(super) fn new(name: &'static str, progress: &'p P) -> Report<'p, P> {
        Report {
            name,
            progress,
            problems: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, part: &str, result: Result<()>) {
        if let Err(error) = result {
            (self.progress)(&format!("no {part}: {error:#}"));
            self.problems.push(format!("{} did not get the {part}.", self.name));
        }
    }
}

/// The installer of a language whose packages Semilla does not get.
#[derive(Clone, Copy, Debug)]
pub(super) struct NoInstaller;

impl Installer for NoInstaller {
    const USES_NETWORK: bool = false;

    fn find() -> Result<NoInstaller> {
        Ok(NoInstaller)
    }

    fn version(&self) -> String {
        String::new()
    }

    fn is_manifest(_: &str) -> bool {
        false
    }

    fn install(&self, _: &Workplace, _: &[(&Path, &Checkout)], _: &impl Fn(&str)) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn packages(_: &Workplace, _: &Path, _: &Checkout) -> Packages {
        Packages::default()
    }
}

/// The packages of one tree. The facts name the file of a package by the name and the version of
/// the package: `/packages/react@19.2.1/index.d.ts`. So the name does not depend on the folders of
/// the package manager, and two versions have two names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Packages {
    /// The name of each package, by its folder.
    names: BTreeMap<PathBuf, String>,
    /// One folder of each name. Each folder of a name has the same files.
    folders: BTreeMap<String, PathBuf>,
}

impl Packages {
    /// The first folder of each path in the facts.
    const START: &str = "/packages";

    pub(super) fn add(&mut self, folder: PathBuf, name: &str, version: &str) {
        let name = format!("{}/{name}@{version}", Packages::START);
        self.folders.entry(name.clone()).or_insert_with(|| folder.clone());
        self.names.insert(folder, name);
    }

    /// The path in the facts of a file of the computer.
    pub(super) fn path(&self, full: &Path) -> Option<String> {
        let (folder, name) = full.ancestors().find_map(|folder| self.names.get_key_value(folder))?;
        Some(format!("{name}/{}", full.strip_prefix(folder).ok()?.to_str()?))
    }

    /// The place on the computer of a path in the facts.
    pub(super) fn file(&self, path: &str) -> Option<PathBuf> {
        let mut folders = Path::new(path).ancestors();
        let (name, folder) = folders.find_map(|name| self.folders.get_key_value(name.to_str()?))?;
        Some(folder.join(Path::new(path).strip_prefix(name).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Packages;

    #[test]
    fn a_file_of_a_package_has_a_name_with_the_version() {
        let mut packages = Packages::default();
        packages.add("/t/node_modules/a".into(), "a", "1.0.0");
        packages.add("/t/node_modules/a/node_modules/@b/c".into(), "@b/c", "2.0.0");
        packages.add("/t/x/node_modules/a".into(), "a", "1.0.0");
        let path = |full: &str| packages.path(Path::new(full));
        assert_eq!(path("/t/node_modules/a/lib/x.d.ts").unwrap(), "/packages/a@1.0.0/lib/x.d.ts");
        assert_eq!(path("/t/x/node_modules/a/x.d.ts").unwrap(), "/packages/a@1.0.0/x.d.ts");
        let inner = "/t/node_modules/a/node_modules/@b/c/x.d.ts";
        assert_eq!(path(inner).unwrap(), "/packages/@b/c@2.0.0/x.d.ts");
        assert_eq!(packages.file("/packages/@b/c@2.0.0/x.d.ts").unwrap(), Path::new(inner));
        assert_eq!((path("/t/src/a.ts"), packages.file("/typescript/lib/a.d.ts")), (None, None));
    }
}
