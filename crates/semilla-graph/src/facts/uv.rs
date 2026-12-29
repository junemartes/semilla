//! The packages of Python, with the program `uv`.
//!
//! The files of a project name packages, and a lock file has the version of each of them. The change
//! set can choose the text of all these files, and the build of a package can run any code. So Semilla
//! writes the list for the installation itself (see [`requirements`]), and `uv` gets only packages that
//! are ready. Such a package is an archive, and an installation runs no code of it. The program runs in
//! the sandbox of a check build. It writes only the folder of the packages, its home folder, and the
//! folder of the downloads, and it connects only to the port of HTTPS.

mod requirements;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use semilla_tools::paths::TreePath;
use semilla_tools::setup::Setup;
use semilla_tools::wanted::Wanted;

use self::requirements::Requirements;
use super::described::{Checkout, Described};
use super::packages::{Installer, Packages, Problem, Report};
use super::program::Workplace;
use super::python::Python;

const UV: Wanted = Wanted {
    name: "uv",
    setting: "SEMILLA_UV",
    install: "Install the package `uv`",
};

/// The folder of the packages of one tree. It is not in the tree: the project has no such folder.
pub(super) struct Environment(PathBuf);

impl Environment {
    /// The place of the packages, as in a virtual environment.
    const PACKAGES: &str = "lib/python3.14/site-packages";

    /// The environment of a tree. Two trees that need the same packages have one.
    pub(super) fn of(tree: &Path) -> Environment {
        let own = Environment::own(tree);
        Environment(std::fs::canonicalize(&own).unwrap_or(own))
    }

    /// The path that leads to the environment of a tree.
    fn own(tree: &Path) -> PathBuf {
        tree.with_extension("environment")
    }

    pub(super) fn folder(&self) -> &Path {
        &self.0
    }

    pub(super) fn packages(&self) -> PathBuf {
        self.0.join(Environment::PACKAGES)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Uv {
    path: PathBuf,
    version: String,
}

impl Uv {
    /// The exit code when no set of ready packages fits. A different one is a problem of the connection
    /// or of the computer.
    const NO_SOLUTION: i32 = 1;

    fn at(path: PathBuf) -> Result<Uv> {
        let version = Setup::version(&path, "--version")?;
        Ok(Uv { path, version })
    }

    fn search(named: Option<&OsStr>, folders: &OsStr) -> Result<Uv> {
        UV.search(named, folders, Uv::at)
    }

    /// Gets the packages of `texts` with the versions of `locked`. The result is false when no set of
    /// ready packages fits.
    fn run<'t>(
        &self,
        place: &Workplace,
        to: &Environment,
        texts: impl Iterator<Item = &'t String>,
        needs: &Requirements,
        locked: &[String],
    ) -> Result<bool> {
        let [wanted, versions] = ["wanted.txt", "locked.txt"].map(|name| to.folder().join(name));
        let texts: Vec<&str> = texts.map(String::as_str).collect();
        Checkout::write_file(&wanted, &texts.join("\n"))?;
        Checkout::write_file(&versions, &locked.join("\n"))?;
        let words = ["pip", "install", "--only-binary", ":all:", "--python-version", &needs.python];
        let files = [("--target", to.packages()), ("--requirements", wanted), ("--constraints", versions)];
        let setup = Setup {
            program: self.path.clone(),
            arguments: words
                .map(OsString::from)
                .into_iter()
                .chain(files.into_iter().flat_map(|(name, path)| [name.into(), path.into()]))
                .collect(),
            environment: vec![
                ("UV_CACHE_DIR", place.downloads.join("uv").into()),
                ("UV_NO_CONFIG", "1".into()),
                ("UV_PYTHON_DOWNLOADS", "never".into()),
                ("UV_HTTP_RETRIES", "1".into()),
                // The sandbox lets no program link a file of the downloads.
                ("UV_LINK_MODE", "copy".into()),
                // The other forms of this package have gigabytes of files for a graphics card.
                ("UV_TORCH_BACKEND", "cpu".into()),
            ],
            ..Setup::default()
        };
        let (status, text) = place.attempt(&setup, to.folder(), UV.name)?;
        if !status.success() && status.code() != Some(Uv::NO_SOLUTION) {
            bail!("{} failed ({status}):\n{text}", UV.name);
        }
        Ok(status.success())
    }

    /// Gets the packages of a tree. One package that is not ready must not take the others away, so
    /// each one then gets a run of its own: with the version of the lock file, and with any version.
    fn get(&self, place: &Workplace, to: &Environment, needs: &Requirements, report: &mut Report<'_, impl Fn(&str)>) -> Result<()> {
        std::fs::create_dir_all(to.packages())?;
        if self.run(place, to, needs.wanted.values().flatten(), needs, &needs.locked)? {
            return Ok(());
        }
        needs.wanted.iter().try_for_each(|(name, texts)| {
            let mut versions = [needs.locked.as_slice(), &[]].into_iter();
            let is_there = versions.try_fold(false, |found, locked| {
                anyhow::Ok(found || self.run(place, to, texts.iter(), needs, locked)?)
            })?;
            if !is_there {
                report.lacks(&format!("package `{name}`: no ready package fits Python {}", needs.python));
            }
            Ok(())
        })
    }
}

impl Installer for Uv {
    const USES_NETWORK: bool = true;

    fn find() -> Result<Uv> {
        let (named, folders) = UV.places();
        Uv::search(named.as_deref(), &folders)
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    fn is_manifest(name: &str) -> bool {
        Requirements::reads(name)
    }

    fn install(&self, place: &Workplace, trees: &[(&Path, &Checkout)], progress: &impl Fn(&str)) -> Result<Vec<Problem>> {
        let mut report = Report::new(UV.name, progress);
        let trees = trees.iter().map(|(folder, tree)| (*folder, Requirements::of(tree)));
        let trees: Vec<(&Path, Requirements)> = trees.filter(|(_, needs)| !needs.wanted.is_empty()).collect();
        let first = |needs: &Requirements| trees.iter().find(|(_, other)| other == needs).map(|(folder, _)| *folder);
        let all = trees.iter().filter_map(|(folder, needs)| Some((*folder, first(needs)?, needs)));
        let (own, shared): (Vec<_>, Vec<_>) = all.partition(|(folder, first, _)| folder == first);
        for (folder, _, needs) in own {
            progress(&format!("{} gets the packages", UV.name));
            let result = self.get(place, &Environment::of(folder), needs, &mut report);
            report.add("packages", result);
        }
        let mut shared = shared.into_iter();
        shared.try_for_each(|(folder, first, _)| symlink(Environment::own(first), Environment::own(folder)))?;
        Ok(report.problems)
    }

    /// Each package has a folder with the list of its files: `typing_extensions-4.16.0.dist-info`.
    fn packages(_: &Workplace, folder: &Path, _: &Checkout) -> Packages {
        let own = Environment::of(folder).packages();
        let entries = std::fs::read_dir(&own).into_iter().flatten().flatten();
        let parts = entries.filter_map(|entry| {
            let folder = entry.file_name().to_string_lossy().into_owned();
            let (name, version) = folder.strip_suffix(".dist-info")?.rsplit_once('-')?;
            let name = format!("{}@{version}", name.replace('_', "-"));
            let files = std::fs::read_to_string(entry.path().join("RECORD")).ok()?;
            let parts = Uv::roots(&files).into_iter().map(|root| (own.join(root), format!("{name}/{root}")));
            Some(parts.collect::<Vec<_>>())
        });
        parts.flatten().fold(Packages::default(), |mut found, (path, name)| {
            found.add(path, &name);
            found
        })
    }
}

impl Uv {
    /// The modules and the outermost packages in the list of the files of a package. Two packages can
    /// share an outer folder with no source file in it: `google/cloud/storage` and `google/auth`.
    fn roots(files: &str) -> BTreeSet<&str> {
        let paths = files.lines().filter_map(|line| line.split(',').next());
        let sources: Vec<&str> = paths.filter(|path| Python::language(path).is_some()).collect();
        let folders: BTreeSet<&str> = sources.iter().map(|path| path.folder()).collect();
        let root = |path: &str| path.match_indices('/').map(|(at, _)| at).find(|at| folders.contains(&path[..*at]));
        sources.iter().map(|path| root(path).map_or(*path, |at| &path[..at])).collect()
    }
}
