//! The type check of a step, for a language that cargo does not build.
//!
//! A [`Checker`] is the compiler or the type checker of one language. It checks a copy of a tree with
//! the packages that the author has, and it downloads nothing. So it answers the question "does the
//! compiler accept this tree for the author?". [`Comparison::of`] compares its answers for the tree
//! before the step and for the tree after it: only an error that the step makes is a cause for a
//! reject.
//!
//! The program runs in the sandbox of a check build with no network. It writes only the copy of the
//! tree and its own folders.

mod compare;
mod go;
mod python;
mod store;
#[cfg(test)]
mod tests;
mod typescript;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use semilla_normal::sandbox::Network;
use serde::{Deserialize, Serialize};

pub use self::compare::{Comparison, Step};
pub use self::go::GoList;
pub use self::python::Ty;
pub use self::typescript::Tsc;
use crate::paths::TreePath;
use crate::setup::Setup;

/// A program that finds the errors of a project.
pub trait Checker: Sized {
    /// The name of the program in an output.
    const NAME: &'static str;

    /// True for the path of a file with code.
    fn is_source(path: &str) -> bool;

    /// True for the path of a file that describes a project.
    fn is_manifest(path: &str) -> bool;

    /// Finds the program for the project in a tree: the version that the project has, or the version
    /// of this computer.
    ///
    /// # Errors
    /// Returns the cause when the tree has no project for the program, or when no place has it.
    fn find(tree: &Tree) -> Result<Self>;

    /// The number of the version: `7.1.2`.
    fn version(&self) -> &str;

    /// What the answer for a tree depends on beside the tree: the version, and the times of the folders
    /// with packages. It is for a slow program. The answers of a program with no key are not stored.
    fn key(&self, _tree: &Tree) -> Option<String> {
        None
    }

    /// Checks each project of the tree. The copy of the tree has its files.
    ///
    /// # Errors
    /// Returns the cause when the program does not start or gives no answer.
    fn check(&self, tree: &Tree) -> Result<Findings>;
}

/// One tree, and the folder where the author works.
#[derive(Clone, Debug)]
pub struct Tree {
    /// The hash of the tree.
    pub hash: String,
    /// The folder for a copy of the files. The two trees of a step can have one folder.
    pub copy: PathBuf,
    /// The path of each file in the tree.
    pub files: BTreeSet<String>,
    /// The folder of the author. It has the packages that the author installed.
    pub author: PathBuf,
    /// The folder for the files of the programs. It stays for the next check.
    pub work: PathBuf,
}

/// What a program wrote until its end.
struct Output {
    status: ExitStatus,
    text: String,
    errors: String,
}

impl Output {
    /// The count of the lines about an error that a cause shows.
    const SHOWN: usize = 4;

    /// The first lines about an error, in one line.
    fn cause(&self) -> String {
        let lines = self.errors.lines().chain(self.text.lines()).map(str::trim);
        let lines: Vec<&str> = lines.filter(|line| !line.is_empty()).take(Output::SHOWN).collect();
        if lines.is_empty() { self.status.to_string() } else { lines.join(" ") }
    }
}

impl Tree {
    /// The time for the end of a program that closed its output.
    const END: Duration = Duration::from_mins(1);

    fn text(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.copy.join(path)).ok()
    }

    /// The files with this name, in each folder of the tree.
    fn named(&self, name: &str) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str).filter(move |path| path.file_name() == name)
    }

    /// A folder that the author installed: packages or programs. A folder of the tree itself is `None`.
    /// Each commit can hold such a folder, or a link to a private one, so it gives no program and no
    /// access to a file outside the tree.
    fn installed(&self, folder: &str) -> Option<PathBuf> {
        let is_tracked = self.files.iter().any(|path| path == folder || path.inside(folder).is_some());
        let path = self.author.join(folder);
        (!is_tracked && path.is_dir()).then_some(path)
    }

    /// The path in the tree of a path that a program writes from the folder `folder` of the tree.
    fn path(&self, folder: &str, written: &str) -> Option<String> {
        match Path::new(written).strip_prefix(&self.copy) {
            Ok(path) => path.to_str().map(str::to_string),
            Err(_) => folder.join(written),
        }
    }

    /// True when only the author has the file or the folder `stem`, with each end of its name. A tool
    /// made it, and git ignores it.
    fn is_made(&self, stem: &str) -> bool {
        let name = stem.file_name();
        let is_it = |other: &str| other.strip_prefix(name).is_some_and(|end| end.is_empty() || end.starts_with('.'));
        let entries = std::fs::read_dir(self.author.join(stem.folder())).into_iter().flatten().flatten();
        !name.is_empty() && entries.into_iter().any(|entry| entry.file_name().to_str().is_some_and(is_it))
    }

    /// The home folder of the programs.
    fn home(&self) -> Result<PathBuf> {
        let home = self.work.join("home");
        std::fs::create_dir_all(&home).with_context(|| format!("cannot make the folder {}", home.display()))?;
        Ok(home)
    }

    /// Runs a program until its end, in the folder `folder` of the tree. It writes its home folder and
    /// the folders of `writes`.
    fn run(&self, setup: &Setup, folder: &str, writes: &[&Path]) -> Result<Output> {
        let (home, log) = (self.home()?, self.work.join("errors.log"));
        let folders: Vec<&Path> = std::iter::once(home.as_path()).chain(writes.iter().copied()).collect();
        let errors = std::fs::File::create(&log).with_context(|| format!("cannot write {}", log.display()))?;
        let mut command = setup.command(Some(&self.copy), &folders, Network::None)?;
        command
            .current_dir(self.copy.join(folder))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(errors);
        let mut child = command.start().with_context(|| format!("cannot start {}", setup.program.display()))?;
        let text = child.output().map(std::io::read_to_string).transpose()?.unwrap_or_default();
        let status = child.wait(Tree::END)?;
        let output = Output {
            status: status.with_context(|| format!("{} does not end", setup.program.display()))?,
            text,
            errors: std::fs::read_to_string(&log).unwrap_or_default(),
        };
        // A signal stops a program in the middle of its answer.
        if output.status.code().is_none() {
            bail!("{} stopped: {}", setup.program.display(), output.cause());
        }
        Ok(output)
    }
}

/// How sure an error is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// The code is wrong with any packages: a syntax error, wrong settings, or an import of a part of
    /// the project that is not there.
    Certain,
    /// The code is wrong when the program knows each import of the file.
    Error,
    /// The code uses a name that the program does not know. When a declaration is missing, each use of
    /// the name has this error.
    Name,
    /// The code uses a name that the project itself must define: an import that the program does not
    /// know is no cause.
    Undefined,
    /// The program does not know an import with this name. The author can have no copy of the package,
    /// so the code can be right.
    Unknown(String),
    /// The settings of the project have an error, so the program can read the code in a wrong way.
    Misread,
    /// The project does not use the program, and the code can run with this error.
    Advice,
}

/// One error that a program reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// The part of the project that the program checks at one time: a configuration or a package.
    pub part: String,
    /// The path in the tree, or an empty text for an error with no place.
    pub file: String,
    /// The line and the column: `4:9`.
    pub place: String,
    /// The name or the number of the rule, for a program that has one.
    pub rule: String,
    pub text: String,
    pub kind: Kind,
}

impl Problem {
    /// True for one error that two parts of the project give.
    fn is_same(&self, other: &Problem) -> bool {
        let key = |problem: &Problem| (problem.file.clone(), problem.place.clone(), problem.text.clone());
        key(self) == key(other)
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let place = [self.file.as_str(), self.place.as_str()];
        let parts = [place.join(":"), self.rule.clone(), self.text.clone()];
        let parts: Vec<&str> = parts.iter().map(|part| part.trim_matches(':')).filter(|part| !part.is_empty()).collect();
        to.write_str(&parts.join(": "))
    }
}

/// The answer of a program for one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Findings {
    pub problems: Vec<Problem>,
    /// The parts where an error can hide other ones. The program did not check them in full.
    pub hidden: BTreeSet<String>,
    /// The files that the program read, or `None` for a program that does not tell it.
    pub files: Option<BTreeSet<String>>,
    /// What the program could not check, in one sentence for each cause.
    pub gaps: Vec<String>,
}
