//! The names and the types of a page, from the language servers or from the store.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use semilla_graph::facts::{self, Analyzer as _, Clang, FactSource, Facts, Go, Java, LanguageServer, Python, TypeScript};
use semilla_graph::flows::changed_files;
use semilla_ui::graphview::FactsState;

use super::{GraphPage, GraphStep, Names};
use crate::app::App;

/// The count of the stored results. A result of a large project has about 100 MB of text.
const STORED: usize = 8;

/// How a command gets the names and the types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Analyzer {
    Off,
    On {
        /// True when the build scripts and the procedural macros of the project can run.
        project_code: bool,
        /// The folder that keeps the results and the built macros. Without it, each run starts
        /// from nothing.
        folder: Option<PathBuf>,
        /// The folder where the author works, when it is known.
        author: Option<PathBuf>,
    },
}

impl App {
    pub(crate) fn analyzer(&self, off: bool) -> Analyzer {
        if off {
            return Analyzer::Off;
        }
        Analyzer::On {
            project_code: self.mode.runs_build_code(),
            folder: Some(self.repo.cache_dir().join("analyzer")),
            author: Some(self.repo.root.clone()),
        }
    }
}

impl Analyzer {
    pub(super) fn off_note(&self) -> Option<String> {
        (*self == Self::Off).then(|| "The names and the types are off: the command had the option --no-analyzer.".into())
    }

    /// The names of each step. A failure gives a page with no names and a note.
    pub(super) fn names(&self, page: &GraphPage) -> Names {
        let Self::On {
            project_code,
            folder,
            author,
        } = self
        else {
            return Names::none(FactsState::None, self.off_note());
        };
        let asking = Asking {
            project_code: *project_code,
            folder: folder.as_deref(),
            author: author.as_deref(),
        };
        let steps = page.steps.iter().map(|step| Ok((step.step, step.names(asking)?)));
        match steps.collect::<Result<BTreeMap<usize, StepNames>>>() {
            Ok(steps) => Names::of(steps),
            Err(error) => {
                eprintln!("the graph page has no names and no types: {error:#}");
                Names::none(
                    FactsState::None,
                    Some("The names and the types are not available. The terminal shows the cause.".into()),
                )
            }
        }
    }
}

impl Names {
    /// The names of some steps. The page is ready when each step has the facts of a program.
    fn of(steps: BTreeMap<usize, StepNames>) -> Self {
        let missing: BTreeSet<&String> = steps.values().flat_map(|names| &names.missing).collect();
        let limits: BTreeSet<&String> = steps.values().filter_map(|names| names.facts.limit.as_ref()).collect();
        let notes: Vec<String> = missing.into_iter().chain(limits).cloned().collect();
        let note = (!notes.is_empty()).then(|| notes.join("\n"));
        if !steps.values().all(StepNames::is_known) {
            return Self::none(FactsState::None, note);
        }
        Self {
            state: FactsState::Ready,
            note,
            steps: steps.into_iter().map(|(step, names)| (step, names.facts)).collect(),
        }
    }
}

/// The work folder of the programs. Two runs never use one folder at the same time.
enum Work {
    Kept { folder: PathBuf, _lock: File },
    Temporary(tempfile::TempDir),
}

impl Work {
    /// The work folder in `folder`. It waits for a different run that uses the folder.
    fn of(folder: Option<&Path>) -> Result<Self> {
        let Some(folder) = folder else {
            return Ok(Self::Temporary(tempfile::Builder::new().prefix("semilla-graph-").tempdir()?));
        };
        std::fs::create_dir_all(folder)?;
        let lock = File::create(folder.join("work.lock"))?;
        lock.lock()?;
        Ok(Self::Kept {
            folder: folder.join("work"),
            _lock: lock,
        })
    }

    fn path(&self) -> &Path {
        match self {
            Self::Kept { folder, .. } => folder,
            Self::Temporary(folder) => folder.path(),
        }
    }
}

/// The settings of the programs for one page.
#[derive(Clone, Copy)]
struct Asking<'a> {
    project_code: bool,
    /// The folder that keeps the results.
    folder: Option<&'a Path>,
    /// The folder where the author works.
    author: Option<&'a Path>,
}

/// The facts of one step.
#[derive(Default)]
struct StepNames {
    facts: Facts,
    /// True when a program gave facts.
    found: bool,
    /// One line for each program that gave none.
    missing: Vec<String>,
}

impl StepNames {
    /// Asks a program that has work in the step. A failure leaves the facts of the other programs.
    fn ask<P: Reader>(mut self, step: &GraphStep, asking: Asking<'_>) -> Result<Self> {
        if !P::is_needed(step) {
            return Ok(self);
        }
        match step.collect::<P>(asking) {
            Ok(facts) => {
                self.found = true;
                self.facts.add(facts)?;
            }
            Err(error) => {
                eprintln!("the graph page has no names and no types from {}: {error:#}", P::NAME);
                self.missing.push(format!(
                    "The names and the types of the {} files are not available: {} did not complete. The terminal shows the cause.",
                    P::FILES,
                    P::NAME
                ));
            }
        }
        Ok(self)
    }

    /// False when each program that has work in the step failed.
    fn is_known(&self) -> bool {
        self.found || self.missing.is_empty()
    }
}

/// A program that gives a review the names and the types of some files.
trait Reader: facts::Analyzer {
    /// The languages of the files in a message.
    const FILES: &'static str;

    /// True when the program has work in a step.
    fn is_needed(step: &GraphStep) -> bool {
        step.changes(Self::reads)
    }
}

/// The page also shows the parts of a project with no change, so a Rust project always has work.
impl Reader for facts::Program {
    const FILES: &'static str = "Rust";

    fn is_needed(step: &GraphStep) -> bool {
        step.new.files.text("Cargo.toml").is_some() || step.changes(Self::reads)
    }
}

impl Reader for LanguageServer<TypeScript> {
    const FILES: &'static str = "TypeScript and JavaScript";
}

impl Reader for LanguageServer<Python> {
    const FILES: &'static str = "Python";
}

impl Reader for LanguageServer<Go> {
    const FILES: &'static str = "Go";
}

impl Reader for LanguageServer<Java> {
    const FILES: &'static str = "Java";
}

impl Reader for LanguageServer<Clang> {
    const FILES: &'static str = "C and C++";
}

impl GraphStep {
    /// The names and the types of all languages.
    fn names(&self, asking: Asking<'_>) -> Result<StepNames> {
        StepNames::default()
            .ask::<facts::Program>(self, asking)?
            .ask::<LanguageServer<TypeScript>>(self, asking)?
            .ask::<LanguageServer<Python>>(self, asking)?
            .ask::<LanguageServer<Go>>(self, asking)?
            .ask::<LanguageServer<Java>>(self, asking)?
            .ask::<LanguageServer<Clang>>(self, asking)
    }

    /// True when the step adds, changes, or removes a file whose path `reads` accepts.
    fn changes(&self, reads: impl Fn(&str) -> bool) -> bool {
        let (old, new) = (&self.old.files, &self.new.files);
        let mut changed = changed_files(old, new).chain(changed_files(new, old));
        changed.any(|(path, _)| reads(path))
    }

    fn collect<P: Reader>(
        &self,
        Asking {
            project_code,
            folder,
            author,
        }: Asking<'_>,
    ) -> Result<Facts> {
        let work = Work::of(folder)?;
        let source = FactSource {
            program: P::find()?,
            old: self.old.folder.clone(),
            new: self.new.folder.clone(),
            author: author.map(Path::to_path_buf),
            old_files: changed_files(&self.old.files, &self.new.files)
                .map(|(path, _)| path)
                .filter(|path| P::reads(path))
                .map(str::to_string)
                .collect(),
            project_code,
            work: work.path().to_path_buf(),
        };
        let collect = || source.collect(|line| eprintln!("step {}: {line}", self.step));
        let Some(folder) = folder else {
            return collect();
        };
        let store = folder.join("facts");
        let file = store.join(format!("{}.json", source.key()?));
        // A stored result that does not read is made again.
        if let Some(facts) = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
            return Ok(facts);
        }
        let facts = collect()?;
        // A part of the work can fail for a short time only, for example with no network.
        if facts.is_partial {
            return Ok(facts);
        }
        // A failed write only costs time: the next command asks the program again.
        if let Err(error) = store_facts(&store, &file, &facts) {
            eprintln!("cannot store the names and the types: {error:#}");
        }
        Ok(facts)
    }
}

/// Writes one result and removes the oldest results above the limit.
fn store_facts(store: &Path, file: &Path, facts: &Facts) -> Result<()> {
    std::fs::create_dir_all(store)?;
    // A reader never sees a part of the file: the write goes to a new name first.
    let mut part = tempfile::NamedTempFile::new_in(store)?;
    part.write_all(&serde_json::to_vec(facts)?)?;
    part.persist(file)?;
    let mut stored = std::fs::read_dir(store)?
        .map(|entry| {
            let entry = entry?;
            Ok((entry.metadata()?.modified()?, entry.path()))
        })
        .collect::<Result<Vec<_>>>()?;
    stored.sort();
    let old = stored.len().saturating_sub(STORED);
    stored.iter().take(old).try_for_each(|(_, path)| Ok(std::fs::remove_file(path)?))
}
