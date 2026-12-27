//! The names and the types of a page, from rust-analyzer or from the store.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;
use semilla_graph::facts::{FactSource, Facts, Program};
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
        }
    }
}

impl Analyzer {
    pub(super) fn off_note(&self) -> Option<String> {
        (*self == Self::Off).then(|| "The names and the types are off: the command had the option --no-analyzer.".into())
    }

    /// The names of each step. A failure gives a page with no names and a note.
    pub(super) fn names(&self, page: &GraphPage) -> Names {
        let Self::On { project_code, folder } = self else {
            return Names::none(FactsState::None, self.off_note());
        };
        let steps = page.steps.iter().map(|step| {
            let facts = step.facts(*project_code, folder.as_deref())?;
            Ok((step.step, facts))
        });
        match steps.collect::<Result<_>>() {
            Ok(steps) => Names::ready(steps),
            Err(error) => {
                eprintln!("the graph page has no names and no types: {error:#}");
                Names::none(
                    FactsState::None,
                    Some("The names and the types are not available: rust-analyzer did not complete. The terminal shows the cause.".into()),
                )
            }
        }
    }
}

/// The work folder of rust-analyzer. Two runs never use one folder at the same time.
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

impl GraphStep {
    fn facts(&self, project_code: bool, folder: Option<&Path>) -> Result<Facts> {
        let work = Work::of(folder)?;
        let source = FactSource {
            program: Program::find()?,
            old: self.old.folder.clone(),
            new: self.new.folder.clone(),
            old_files: changed_files(&self.old.files, &self.new.files)
                .map(|(path, _)| path.to_string())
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
        // A failed write only costs time: the next command asks rust-analyzer again.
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
