//! The check of Python, with the type checker `ty`.
//!
//! Python runs a program that has an error of the types. So such an error is a cause for a reject only
//! in a project that has settings of `ty`. In each project, code that cannot run is a cause: a syntax
//! error, a name with no definition, and an import of a part of the project that is not there.

mod modules;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use self::modules::Modules;
use super::{Checker, Findings, Kind, Problem, Tree};
use crate::python::{Roots, TY};
use crate::setup::Setup;

/// The file with the settings of `ty`, and the file that can have them for more than one program.
const SETTINGS: &str = "ty.toml";
const MANIFEST: &str = "pyproject.toml";

/// The program `ty`.
pub struct Ty {
    program: PathBuf,
    version: String,
}

/// One entry in the answer. The program writes it for the code quality reports of GitLab.
#[derive(Deserialize)]
struct Entry {
    check_name: String,
    description: String,
    severity: String,
    location: Location,
}

#[derive(Deserialize)]
struct Location {
    path: String,
    positions: Positions,
}

#[derive(Deserialize)]
struct Positions {
    begin: Position,
}

#[derive(Deserialize)]
struct Position {
    line: usize,
    column: usize,
}

impl Entry {
    fn is_error(&self) -> bool {
        self.severity == "major" || self.severity == "critical"
    }

    /// `is_used` is true for a project that itself uses the program.
    fn problem(self, modules: &Modules<'_>, is_used: bool) -> Problem {
        let (rule, file) = (self.check_name, self.location.path);
        let text = self.description.strip_prefix(&format!("{rule}: ")).unwrap_or(&self.description);
        let Position { line, column } = self.location.positions.begin;
        let known = match (rule.as_str(), text.split('`').nth(1)) {
            (Ty::SYNTAX, _) => Some(Kind::Certain),
            (Ty::REFERENCE, _) => Some(modules.name(&file)),
            // The code itself can expect that the import fails.
            _ if modules.is_tried(&file, line) => None,
            (Ty::IMPORT, Some(name)) => Some(modules.import(&file, name)),
            (_, Some(name)) if text.starts_with("Module `") => modules.member(name),
            _ => None,
        };
        Problem {
            part: String::new(),
            kind: known.unwrap_or(if is_used { Kind::Error } else { Kind::Advice }),
            place: format!("{line}:{column}"),
            text: text.to_string(),
            file,
            rule,
        }
    }
}

/// The environment with the packages of the project.
struct Environment {
    folder: PathBuf,
    /// The folder of the program `python` that made the environment.
    base: Option<PathBuf>,
}

impl Environment {
    /// The folders where a project has its environment.
    const FOLDERS: [&'static str; 2] = [".venv", "venv"];

    fn own(tree: &Tree) -> impl Iterator<Item = PathBuf> {
        Environment::FOLDERS.iter().filter_map(|name| tree.installed(name))
    }

    /// The environment of the project, or the one that is active for the author, or a new one with no
    /// package. With no environment, `ty` reads the packages of this computer.
    fn of(tree: &Tree) -> Result<Environment> {
        let active = std::env::var_os("VIRTUAL_ENV").map(PathBuf::from);
        let found = Environment::own(tree).chain(active).find(|folder| folder.join("pyvenv.cfg").is_file());
        if let Some(folder) = found {
            let settings = std::fs::read_to_string(folder.join("pyvenv.cfg")).unwrap_or_default();
            let lines = settings.lines().filter_map(|line| line.split_once('='));
            let home = lines.into_iter().find(|(name, _)| name.trim() == "home");
            let base = home.and_then(|(_, home)| Path::new(home.trim()).parent().map(Path::to_path_buf));
            return Ok(Environment { folder, base });
        }
        let folder = tree.work.join("environment");
        std::fs::create_dir_all(folder.join("lib/python3.14/site-packages")).context("cannot make an environment with no package")?;
        Ok(Environment { folder, base: None })
    }
}

impl Ty {
    const IMPORT: &str = "import-not-found";
    const REFERENCE: &str = "unresolved-reference";
    const SYNTAX: &str = "invalid-syntax";

    fn at(program: &Path) -> Result<Ty> {
        let version = Setup::version(program, "--version")?;
        Ok(Ty {
            program: program.to_path_buf(),
            version: version.split(' ').nth(1).unwrap_or(&version).to_string(),
        })
    }

    /// True when the project itself uses the program.
    fn is_used(tree: &Tree) -> bool {
        let manifest = tree.text(MANIFEST).and_then(|text| text.parse::<toml::Table>().ok());
        let has_table = |manifest: &toml::Table| manifest.get("tool").is_some_and(|tools| tools.get(TY.name).is_some());
        tree.files.contains(SETTINGS) || manifest.as_ref().is_some_and(has_table)
    }

    /// One run. `settings` is the settings file for a project that has none.
    fn run(&self, tree: &Tree, environment: &Environment, settings: Option<&Path>) -> Result<Vec<Entry>> {
        let arguments = ["check", "--no-progress", "--exit-zero", "--output-format", "gitlab", "--python"];
        let arguments = arguments.map(Into::into).into_iter().chain([environment.folder.clone().into()]);
        let named = settings.into_iter().flat_map(|file| ["--config-file".into(), file.into()]);
        let setup = Setup {
            program: self.program.clone(),
            arguments: arguments.chain(named).collect(),
            read: std::iter::once(&environment.folder)
                .chain(&environment.base)
                .cloned()
                .chain(settings.map(Path::to_path_buf))
                .collect(),
            ..Setup::default()
        };
        let output = tree.run(&setup, "", &[])?;
        serde_json::from_str(&output.text).with_context(|| format!("{} gave no answer: {}", TY.name, output.cause()))
    }
}

impl Checker for Ty {
    const NAME: &'static str = TY.name;

    fn is_source(path: &str) -> bool {
        Path::new(path).extension().is_some_and(|end| end == "py" || end == "pyi")
    }

    fn is_manifest(path: &str) -> bool {
        matches!(path, SETTINGS | MANIFEST)
    }

    fn find(tree: &Tree) -> Result<Ty> {
        if !tree.files.iter().any(|path| Ty::is_source(path)) {
            bail!("the tree has no file of Python");
        }
        let own = Environment::own(tree).map(|folder| folder.join("bin").join(TY.name));
        if let Some(own) = own.into_iter().find(|own| own.is_file()) {
            return Ty::at(&own);
        }
        let (named, folders) = TY.places();
        TY.search(named.as_deref(), &folders, |path| Ty::at(&path))
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn check(&self, tree: &Tree) -> Result<Findings> {
        let environment = Environment::of(tree)?;
        let is_used = Ty::is_used(tree);
        let entries = if is_used {
            self.run(tree, &environment, None)?
        } else {
            let sources = tree.files.iter().map(String::as_str).filter(|path| Ty::is_source(path));
            let file = tree.home()?.join(SETTINGS);
            let projects = Roots::projects(sources).into_iter().map(|(imports, files)| {
                std::fs::write(&file, imports.settings("")).with_context(|| format!("cannot write {}", file.display()))?;
                let files: BTreeSet<String> = files.into_iter().collect();
                let entries = self.run(tree, &environment, Some(&file))?.into_iter();
                anyhow::Ok(entries.filter(move |entry| files.contains(&entry.location.path)))
            });
            projects.collect::<Result<Vec<_>>>()?.into_iter().flatten().collect()
        };
        let modules = Modules::of(tree);
        let errors = entries.into_iter().filter(Entry::is_error);
        Ok(Findings {
            problems: errors.map(|entry| entry.problem(&modules, is_used)).collect(),
            ..Findings::default()
        })
    }
}
