//! The check of Go, with the command `go list`.
//!
//! The command compiles each package of a module with its tests, and it links nothing. It gives the
//! errors of all packages, also when one of them does not compile. It starts the compiler of C for a
//! package that has C code, as a build of the author does.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use semilla_normal::sandbox::OwnGroup;
use serde::Deserialize;

use super::{Checker, Findings, Kind, Problem, Tree};
use crate::go::{Settings, Toolchain};
use crate::paths::TreePath;

/// The file at the top of each module.
const MANIFEST: &str = "go.mod";

/// The place of an error at the start of its line: `kit/kit.go:3:17: `.
static PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?\.\w+):(\d+(?::\d+)?)(?:: (.*))?$").expect("a correct pattern"));

/// A path in quotes.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]+)""#).expect("a correct pattern"));

/// The name of a module in its manifest, and the name of a module that a folder replaces. A module of
/// the tree that has no such line comes from the author, with the version of the manifest.
static OWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^module\s+"?([^\s"]+)|^[ \t]*(?:replace[ \t]+)?"?([^\s"(]+)"?[^\n=]*=>[ \t]*"?\.{1,2}/"#).expect("a correct pattern")
});

/// The program `go`.
pub struct GoList(Toolchain);

/// One package in the answer.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Package {
    /// The path of the package. A package with its tests has the form `a/b [a/b.test]`.
    import_path: String,
    dir: String,
    go_files: Vec<String>,
    cgo_files: Vec<String>,
    test_go_files: Vec<String>,
    #[serde(rename = "XTestGoFiles")]
    outer_test_files: Vec<String>,
    error: Option<Failure>,
    deps_errors: Vec<Failure>,
}

/// Why a package does not compile.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Failure {
    pos: String,
    err: String,
}

/// The answer for one module.
struct Module<'t> {
    tree: &'t Tree,
    folder: &'t str,
    /// The names of the modules that the program reads from the tree and not from the author.
    own: BTreeSet<String>,
}

impl<'t> Module<'t> {
    fn of(tree: &'t Tree, manifest: &'t str) -> Module<'t> {
        let text = tree.text(manifest).unwrap_or_default();
        let names = OWN.captures_iter(&text).filter_map(|found| found.get(1).or(found.get(2)));
        Module {
            tree,
            folder: manifest.folder(),
            own: names.map(|name| name.as_str().to_string()).collect(),
        }
    }

    /// The errors of a package. The first line of the compiler errors names the package, and each
    /// error of the compiler has its place. A line with a tab belongs to the line before it.
    fn problems(&self, package: &Package) -> Vec<Problem> {
        let part = package.import_path.split(' ').next().unwrap_or_default();
        let failures = package.error.iter().chain(&package.deps_errors);
        let all = failures.flat_map(|Failure { pos, err }| match err.strip_prefix("# ") {
            None => vec![self.import(part, pos, err.trim_end())],
            Some(compiler) => {
                let (first, lines) = compiler.split_once('\n').unwrap_or((compiler, ""));
                let part = first.split(' ').next().unwrap_or_default();
                let errors = lines.trim_end().split('\n').fold(Vec::new(), |mut all: Vec<String>, line| {
                    match all.last_mut().filter(|_| line.starts_with(['\t', ' '])) {
                        Some(last) => last.extend(["\n", line]),
                        None => all.push(line.to_string()),
                    }
                    all
                });
                errors.iter().map(|error| self.problem(part, error)).collect()
            }
        });
        all.collect()
    }

    /// One error of the compiler: `kit/kit.go:3:17: undefined: x`.
    fn problem(&self, part: &str, error: &str) -> Problem {
        let (first, more) = error.split_once('\n').map_or((error, None), |(first, more)| (first, Some(more)));
        let place = PLACE.captures(first);
        let part_of = |index: usize| place.as_ref().and_then(|place| place.get(index)).map(|found| found.as_str());
        let text = part_of(3).unwrap_or(if place.is_some() { "" } else { first });
        Problem {
            part: part.to_string(),
            file: part_of(1).and_then(|file| self.tree.path(self.folder, file)).unwrap_or_default(),
            place: part_of(2).unwrap_or_default().to_string(),
            rule: String::new(),
            text: std::iter::once(text).chain(more).collect::<Vec<_>>().join("\n"),
            kind: if text.starts_with("undefined: ") { Kind::Name } else { Kind::Error },
        }
    }

    /// An error of an import. The text can have no name, so the name comes from the line of the import.
    /// The author can have no copy of a module, but each package of the tree itself is there.
    fn import(&self, part: &str, place: &str, text: &str) -> Problem {
        let problem = self.problem(part, place);
        let line = problem
            .place
            .split(':')
            .next()
            .and_then(|line| line.parse::<usize>().ok()?.checked_sub(1));
        let line = line.and_then(|line| self.tree.text(&problem.file)?.lines().nth(line).map(str::to_string));
        let name = line.and_then(|line| Some(QUOTED.captures(&line)?[1].to_string())).filter(|name| {
            let is_own = |module: &String| name == module || name.inside(module).is_some();
            let is_library = !name.split('/').next().unwrap_or_default().contains('.');
            !is_library && !self.own.iter().any(is_own)
        });
        Problem {
            kind: name.map_or(Kind::Certain, Kind::Unknown),
            text: text.to_string(),
            ..problem
        }
    }

    /// The files of a package, by their paths in the tree.
    fn files(&self, package: &Package) -> Vec<String> {
        let folder = self.tree.path("", &package.dir);
        let names = package.go_files.iter().chain(&package.cgo_files);
        let names = names.chain(&package.test_go_files).chain(&package.outer_test_files);
        names.filter_map(|name| folder.as_ref()?.join(name)).collect()
    }
}

impl GoList {
    /// The fields of a package that the check reads.
    const FIELDS: &str = "-json=ImportPath,Dir,GoFiles,CgoFiles,TestGoFiles,XTestGoFiles,Error,DepsErrors";

    fn module(&self, module: &Module<'_>, found: &mut Findings) -> Result<()> {
        let tree = module.tree;
        let cache = tree.work.join("go");
        let modules = Settings::of_user().modules();
        let mut setup = self.0.setup(modules.as_deref().unwrap_or(Path::new("/")));
        setup.arguments = ["list", "-e", "-test", "-export", "-gcflags=-e", GoList::FIELDS, "./..."]
            .map(Into::into)
            .into();
        setup.environment.push(("GOCACHE", cache.clone().into()));
        setup.own_group = OwnGroup::Ignored;
        std::fs::create_dir_all(&cache).with_context(|| format!("cannot make the folder {}", cache.display()))?;
        let output = tree.run(&setup, module.folder, &[&cache])?;
        let packages: Vec<Package> = serde_json::Deserializer::from_str(&output.text).into_iter().collect::<Result<_, _>>()?;
        if packages.is_empty() && !output.status.success() {
            let path = module.folder.join(MANIFEST).unwrap_or_default();
            found
                .gaps
                .push(format!("the program did not check the module of `{path}`: {}", output.cause()));
        }
        let problems = packages.iter().flat_map(|package| module.problems(package));
        problems.for_each(|problem| {
            // A package, its tests, and each package that imports it have the same errors.
            if !found.problems.iter().any(|known| known.is_same(&problem)) {
                found.problems.push(problem);
            }
        });
        let is_import = |failure: &Failure| !failure.err.starts_with("# ");
        let hides = |package: &&Package| !package.deps_errors.is_empty() || package.error.as_ref().is_some_and(is_import);
        let hidden = packages.iter().filter(hides).filter_map(|package| package.import_path.split(' ').next());
        found
            .hidden
            .extend(hidden.filter(|path| path.strip_suffix(".test").is_none()).map(str::to_string));
        let files = packages.iter().flat_map(|package| module.files(package));
        found.files.get_or_insert_default().extend(files);
        Ok(())
    }
}

impl Checker for GoList {
    const NAME: &'static str = "go";

    fn is_source(path: &str) -> bool {
        Path::new(path).extension().is_some_and(|end| end == "go")
    }

    fn is_manifest(path: &str) -> bool {
        matches!(path.file_name(), MANIFEST | "go.sum" | "go.work")
    }

    fn find(tree: &Tree) -> Result<GoList> {
        if tree.named(MANIFEST).next().is_none() {
            bail!("the tree has no `{MANIFEST}`");
        }
        Toolchain::find().map(GoList)
    }

    fn version(&self) -> &str {
        self.0.version.trim_start_matches("go")
    }

    fn check(&self, tree: &Tree) -> Result<Findings> {
        // The program counts its uses with a process that the sandbox does not let it start.
        let counts = tree.home()?.join(".config/go/telemetry");
        let written = std::fs::create_dir_all(&counts).and_then(|()| std::fs::write(counts.join("mode"), "off"));
        written.with_context(|| format!("cannot write {}", counts.display()))?;
        tree.named(MANIFEST).try_fold(Findings::default(), |mut found, path| {
            self.module(&Module::of(tree, path), &mut found)?;
            Ok(found)
        })
    }
}
