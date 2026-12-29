//! The check of TypeScript and JavaScript, with the compiler `tsc`.
//!
//! The compiler builds each project of the tree with the settings of the project. A project can need
//! the declarations that the build of a different one gives, so a check with no output is not
//! possible. The output goes to the copy of the tree.

mod packages;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use self::packages::Packages;
use super::{Checker, Findings, Kind, Problem, Tree};
use crate::paths::TreePath;
use crate::setup::Setup;
use crate::typescript::{Package, TSC};
use crate::wanted::Wanted;

/// The names of a file with the settings of a project.
const PROJECTS: [&str; 2] = ["tsconfig.json", "jsconfig.json"];

/// The errors about a module, a configuration, or a list of types that the compiler does not find.
/// The text has its name in quotes.
const IMPORTS: &[&str] = &["TS2307", "TS2688", "TS2792", "TS2882", "TS6053", "TS7016"];

/// The errors about a name, a namespace, or a member that the compiler does not know.
const NAMES: &[&str] = &["TS2304", "TS2339", "TS2503", "TS2551", "TS2552"];

/// The error about an output file that the sandbox does not let the compiler write.
const OUTPUT: &str = "TS5033";

/// The end of the name of a source.
static SOURCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.[cm]?[jt]sx?$").expect("a correct pattern"));

/// The name of a file with settings: `tsconfig.app.json`, `package.json`.
static MANIFEST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[jt]sconfig.*|package)\.json$").expect("a correct pattern"));

/// The start of the block of a project.
static PROJECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" - Building project '(.+)'\.\.\.$").expect("a correct pattern"));

/// An error: the file with its place, the number, and the text.
static ERROR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(.+)\((\d+),(\d+)\): )?error (TS\d+): (.*)$").expect("a correct pattern"));

/// A name in quotes.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'([^']+)'").expect("a correct pattern"));

/// The name of a package, with or without a path in it. An alias of a project can have a different
/// form: `@/cart` or `~/cart`.
static PACKAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:@[\w-][\w.-]*/)?[\w-][\w.-]*(?:/|$)").expect("a correct pattern"));

const NODE: Wanted = Wanted {
    name: "node",
    setting: "SEMILLA_NODE",
    install: "Install Node.js",
};

/// The compiler `tsc`.
pub struct Tsc {
    setup: Setup,
    version: String,
}

impl Tsc {
    /// The compiler that `path` starts. A version before 7 is a script, and a script engine runs it.
    fn at(path: &Path) -> Result<Tsc> {
        let setup = match Package::native(path) {
            Some(program) => Setup {
                read: program.parent().map(Path::to_path_buf).into_iter().collect(),
                program,
                ..Setup::default()
            },
            None => Tsc::script(path)?,
        };
        let asking = Setup {
            arguments: setup.arguments.iter().cloned().chain(["--version".into()]).collect(),
            ..setup.clone()
        };
        let version = asking.version_text()?;
        Ok(Tsc {
            setup,
            version: version.rsplit(' ').next().unwrap_or(&version).to_string(),
        })
    }

    fn script(path: &Path) -> Result<Setup> {
        let real = std::fs::canonicalize(path).with_context(|| format!("cannot find {}", path.display()))?;
        let package = real.ancestors().nth(2).unwrap_or(&real);
        let script = package.join("lib/tsc.js");
        if !script.is_file() {
            bail!("{} is not a script of the package `typescript`", path.display());
        }
        let (named, folders) = NODE.places();
        let shown = || Setup::NETWORK.iter().map(Into::into).chain([package.to_path_buf()]).collect();
        let node = NODE.search(named.as_deref(), &folders, |path| {
            let program = std::fs::canonicalize(&path)?;
            let setup = Setup {
                program,
                arguments: vec!["--version".into()],
                // With no access to the settings of the encryption, the script engine does not start.
                read: shown(),
                ..Setup::default()
            };
            // The path can lead to a script of a version manager.
            if !setup.version_text()?.starts_with('v') {
                bail!("{} is not the script engine", path.display());
            }
            Ok(setup)
        })?;
        Ok(Setup {
            arguments: vec![script.into()],
            ..node
        })
    }
}

impl Checker for Tsc {
    const NAME: &'static str = TSC.name;

    fn is_source(path: &str) -> bool {
        SOURCE.is_match(path)
    }

    fn is_manifest(path: &str) -> bool {
        MANIFEST.is_match(path.file_name())
    }

    fn find(tree: &Tree) -> Result<Tsc> {
        if PROJECTS.iter().all(|name| tree.named(name).next().is_none()) {
            bail!("the tree has no `{}`", PROJECTS[0]);
        }
        let own = tree.installed(Packages::FOLDER).map(|folder| folder.join("typescript/bin/tsc"));
        if let Some(own) = own.filter(|own| own.is_file()) {
            return Tsc::at(&own);
        }
        let (named, folders) = TSC.places();
        TSC.search(named.as_deref(), &folders, |path| Tsc::at(&path))
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn key(&self, tree: &Tree) -> Option<String> {
        Some(format!("{}\n{}", self.version, Packages::times(tree)))
    }

    fn check(&self, tree: &Tree) -> Result<Findings> {
        let packages = Packages::show(tree)?;
        let projects = PROJECTS.iter().flat_map(|name| tree.named(name));
        let options = ["--pretty", "false", "--verbose", "--listFiles"];
        let mut setup = self.setup.clone();
        setup.arguments.push("--build".into());
        setup.arguments.extend(projects.map(Into::into));
        setup.arguments.extend(options.map(Into::into));
        setup.read.extend(packages.folders.iter().cloned());
        let output = tree.run(&setup, "", &[&tree.copy])?;
        let report = Report::read(tree, &packages, &output.text);
        if report.part.is_empty() {
            bail!("{} built no project: {}", TSC.name, output.cause());
        }
        Ok(report.findings())
    }
}

/// The output of the compiler.
struct Report<'t> {
    tree: &'t Tree,
    packages: &'t Packages,
    /// The project of the current block.
    part: String,
    problems: Vec<Problem>,
    /// The projects of each file of the tree.
    files: BTreeMap<String, BTreeSet<String>>,
    /// True after a line of an error: the next lines with a space at the start belong to it.
    is_open: bool,
}

impl<'t> Report<'t> {
    fn read(tree: &'t Tree, packages: &'t Packages, text: &str) -> Report<'t> {
        let empty = Report {
            tree,
            packages,
            part: String::new(),
            problems: Vec::new(),
            files: BTreeMap::new(),
            is_open: false,
        };
        text.lines().fold(empty, Report::line)
    }

    fn line(mut self, line: &str) -> Report<'t> {
        let last = self.problems.last_mut().filter(|_| self.is_open && line.starts_with(' '));
        if let Some(last) = last {
            last.text.extend(["\n", line]);
            return self;
        }
        self.is_open = false;
        if let Some(found) = PROJECT.captures(line) {
            self.part = self.tree.path("", &found[1]).unwrap_or_default();
        } else if let Some(found) = ERROR.captures(line) {
            self.is_open = true;
            let part_of = |index: usize| found.get(index).map_or("", |found| found.as_str());
            let file = self.tree.path("", part_of(1)).unwrap_or_default();
            self.problems.push(Problem {
                part: self.part.clone(),
                kind: self.kind(&file, part_of(4), part_of(5)),
                file,
                place: [part_of(2), part_of(3)].join(":").trim_matches(':').to_string(),
                rule: part_of(4).to_string(),
                text: part_of(5).to_string(),
            });
        } else if let Ok(path) = Path::new(line).strip_prefix(&self.tree.copy) {
            let path = path.to_string_lossy().into_owned();
            self.files.entry(path).or_default().insert(self.part.clone());
        }
        self
    }

    /// The kind of an error in `file`. The compiler knows each file of the tree, so an import with a
    /// relative path or with an alias is an error.
    fn kind(&self, file: &str, rule: &str, text: &str) -> Kind {
        let own = if NAMES.contains(&rule) { Kind::Name } else { Kind::Error };
        let Some(name) = QUOTED.captures(text).map(|found| found[1].to_string()) else {
            return own;
        };
        // The names of a script engine or of a test program come from a package with their types.
        if text.contains("Do you need to install type definitions") {
            return Kind::Unknown(name);
        }
        if !IMPORTS.contains(&rule) {
            return own;
        }
        let is_relative = name.starts_with('.');
        let stem = || TreePath::join(file.folder(), &name);
        let is_made = || stem().is_some_and(|stem| self.tree.is_made(&stem));
        let is_package = PACKAGE.is_match(&name) && !self.packages.is_shown(&name);
        if (is_relative && is_made()) || (!is_relative && is_package) {
            Kind::Unknown(name)
        } else {
            Kind::Certain
        }
    }

    /// The count of the folders above the settings of a project, for a project whose folder has the
    /// file.
    fn depth(file: &str, project: &str) -> Option<usize> {
        file.inside(project.folder()).map(|_| project.names().len())
    }

    /// A file can be in more than one project. An editor uses the project in the nearest folder, and
    /// the settings of a different one can be wrong for the file.
    fn is_nearest(&self, problem: &Problem) -> bool {
        let projects = self.files.get(&problem.file).into_iter().flatten();
        let nearest = projects.filter_map(|project| Report::depth(&problem.file, project)).max();
        nearest.is_none() || Report::depth(&problem.file, &problem.part) == nearest
    }

    /// An error with no file, or in the settings of a project, can hide each error of the project. With
    /// such an error, the errors that the compiler shows can be wrong too.
    fn findings(mut self) -> Findings {
        self.problems.retain(|problem| problem.rule != OUTPUT);
        let is_settings = |problem: &Problem| problem.file.is_empty() || Path::new(&problem.file).extension().is_some_and(|end| end == "json");
        let broken = self.problems.iter().filter(|problem| is_settings(problem));
        let hidden: BTreeSet<String> = broken.map(|problem| problem.part.clone()).collect();
        let problems = self.problems.iter().filter(|problem| self.is_nearest(problem)).map(|problem| {
            let kind = match &problem.kind {
                Kind::Unknown(name) => Kind::Unknown(name.clone()),
                _ if is_settings(problem) => Kind::Certain,
                _ if hidden.contains(&problem.part) => Kind::Misread,
                own => own.clone(),
            };
            Problem { kind, ..problem.clone() }
        });
        let problems = problems.fold(Vec::new(), |mut all: Vec<Problem>, problem| {
            if !all.iter().any(|known| known.is_same(&problem)) {
                all.push(problem);
            }
            all
        });
        Findings {
            problems,
            hidden,
            files: Some(self.files.into_keys().collect()),
            gaps: Vec::new(),
        }
    }
}
