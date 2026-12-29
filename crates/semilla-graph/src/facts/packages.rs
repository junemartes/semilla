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
    /// result has one problem for each part of a project that has no packages.
    fn install(&self, place: &Workplace, trees: &[(&Path, &Checkout)], progress: &impl Fn(&str)) -> Result<Vec<Problem>>;

    /// The packages of the tree in `folder`.
    fn packages(place: &Workplace, folder: &Path, tree: &Checkout) -> Packages;
}

/// A part of a project that has no packages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Problem {
    /// The text for the reviewer.
    pub(super) text: String,
    /// True when a new try gives the same result.
    pub(super) stays: bool,
}

/// The parts of an installation that failed.
pub(super) struct Report<'p, P> {
    /// The name of the installer.
    name: &'static str,
    progress: &'p P,
    pub(super) problems: Vec<Problem>,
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
            self.lose(part, false);
        }
    }

    /// Adds a part that no registry has.
    pub(super) fn lacks(&mut self, part: &str) {
        self.lose(part, true);
    }

    fn lose(&mut self, part: &str, stays: bool) {
        let text = format!("{} did not get the {part}.", self.name);
        self.problems.push(Problem { text, stays });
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

    fn install(&self, _: &Workplace, _: &[(&Path, &Checkout)], _: &impl Fn(&str)) -> Result<Vec<Problem>> {
        Ok(Vec::new())
    }

    fn packages(_: &Workplace, _: &Path, _: &Checkout) -> Packages {
        Packages::default()
    }
}

/// The packages of one tree. The facts name the file of a package by the name and the version of
/// the package: `/packages/react@19.2.1/index.d.ts`. So the name does not depend on the folders of
/// the package manager, and two versions have two names. A package of Python can have more than one
/// folder, and it can be one file: `/packages/six@1.17.0/six.py`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Packages {
    /// The name of each package, by its folder or by its file.
    names: BTreeMap<PathBuf, String>,
    /// One folder of each name. Each folder of a name has the same files.
    folders: BTreeMap<String, PathBuf>,
}

impl Packages {
    /// The first folder of each path in the facts.
    const START: &str = "/packages";

    /// Adds a package with the name `react@19.2.1`.
    pub(super) fn add(&mut self, folder: PathBuf, name: &str) {
        let name = format!("{}/{name}", Packages::START);
        self.folders.entry(name.clone()).or_insert_with(|| folder.clone());
        self.names.insert(folder, name);
    }

    /// The path in the facts of a file of the computer.
    pub(super) fn path(&self, full: &Path) -> Option<String> {
        let (folder, name) = full.ancestors().find_map(|folder| self.names.get_key_value(folder))?;
        Some(Packages::moved(full, folder, Path::new(name))?.to_str()?.to_string())
    }

    /// The place on the computer of a path in the facts.
    pub(super) fn file(&self, path: &str) -> Option<PathBuf> {
        let mut folders = Path::new(path).ancestors();
        let (name, folder) = folders.find_map(|name| self.folders.get_key_value(name.to_str()?))?;
        Packages::moved(Path::new(path), Path::new(name), folder)
    }

    /// The path with `to` in the place of its start `from`. A path that is `from` itself gets no `/` at
    /// its end.
    fn moved(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
        let rest = path.strip_prefix(from).ok()?;
        Some(to.join(rest).components().collect())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Packages;

    #[test]
    fn a_file_of_a_package_has_a_name_with_the_version() {
        let mut packages = Packages::default();
        packages.add("/t/node_modules/a".into(), "a@1.0.0");
        packages.add("/t/node_modules/a/node_modules/@b/c".into(), "@b/c@2.0.0");
        packages.add("/t/x/node_modules/a".into(), "a@1.0.0");
        packages.add("/t/six.py".into(), "six@1.17.0/six.py");
        let path = |full: &str| packages.path(Path::new(full));
        assert_eq!(path("/t/node_modules/a/lib/x.d.ts").unwrap(), "/packages/a@1.0.0/lib/x.d.ts");
        assert_eq!(path("/t/x/node_modules/a/x.d.ts").unwrap(), "/packages/a@1.0.0/x.d.ts");
        let inner = "/t/node_modules/a/node_modules/@b/c/x.d.ts";
        assert_eq!(path(inner).unwrap(), "/packages/@b/c@2.0.0/x.d.ts");
        assert_eq!(packages.file("/packages/@b/c@2.0.0/x.d.ts").unwrap(), Path::new(inner));
        assert_eq!(path("/t/six.py").unwrap(), "/packages/six@1.17.0/six.py");
        assert_eq!(packages.file("/packages/six@1.17.0/six.py").unwrap().to_str(), Some("/t/six.py"));
        assert_eq!((path("/t/src/a.ts"), packages.file("/typescript/lib/a.d.ts")), (None, None));
    }
}
