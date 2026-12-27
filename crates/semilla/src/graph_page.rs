//! [R155-9] The graph page of a review (design 155).
//!
//! The page opens in two parts. The first data has no names and no types, because
//! rust-analyzer needs time to load a project. The full data comes when the facts are ready.
//! A failure of rust-analyzer never stops a review: the page tells the reviewer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use semilla_graph::build::{Flows, GraphSource};
use semilla_graph::facts::Facts;
use semilla_transform::Files;
use semilla_ui::graphview::{DataFolder, FactsState, GraphData, GraphFeed, PageLink, PageState, StepTitle};
use semilla_view::IntentView;

mod names;
mod session;

pub(crate) use names::Analyzer;

/// One step of the page, with its two trees.
pub(crate) struct GraphStep {
    pub step: usize,
    pub title: String,
    pub view: IntentView,
    pub old: StepTree,
    pub new: StepTree,
}

/// The files of one tree, and the folder that has them.
pub(crate) struct StepTree {
    pub folder: PathBuf,
    pub files: Files,
}

impl StepTree {
    pub(crate) fn load(folder: &Path) -> Result<Self> {
        let files = Files::load(folder).with_context(|| format!("cannot read the files of {}", folder.display()))?;
        Ok(Self {
            folder: folder.to_path_buf(),
            files,
        })
    }
}

/// A review that can become a page.
pub(crate) struct GraphPage {
    pub title: String,
    /// The browser keeps the read marks of the reviewer under this text.
    pub key: String,
    pub links: Vec<PageLink>,
    pub steps: Vec<GraphStep>,
}

/// The names and the types of each step, or the reason why the page has none.
struct Names {
    state: FactsState,
    note: Option<String>,
    steps: BTreeMap<usize, Facts>,
}

impl Names {
    fn none(state: FactsState, note: Option<String>) -> Self {
        Self {
            state,
            note,
            steps: BTreeMap::new(),
        }
    }

    fn ready(steps: BTreeMap<usize, Facts>) -> Self {
        Self {
            state: FactsState::Ready,
            note: steps.values().find_map(|facts| facts.limit.clone()),
            steps,
        }
    }
}

impl GraphPage {
    fn data(&self, folder: DataFolder, names: &Names) -> Result<GraphData> {
        let empty = Facts::default();
        let mut files = BTreeMap::new();
        for step in &self.steps {
            let facts = names.steps.get(&step.step).unwrap_or(&empty);
            let flows = Flows::of(&step.old.files, &step.new.files, facts);
            let page = GraphSource {
                title: &self.title,
                step: step.step,
                view: &step.view,
                old: &step.old.files,
                new: &step.new.files,
                facts,
                flows: &flows,
            }
            .page()
            .with_context(|| format!("cannot make the graph page of step {}", step.step))?;
            files.extend(page.files.into_iter().map(|(name, text)| (format!("{}/{name}", step.step), text)));
        }
        Ok(GraphData {
            state: PageState {
                title: self.title.clone(),
                key: self.key.clone(),
                steps: self
                    .steps
                    .iter()
                    .map(|step| StepTitle {
                        step: step.step,
                        title: step.title.clone(),
                    })
                    .collect(),
                facts: names.state,
                data: folder,
                note: names.note.clone(),
                links: self.links.clone(),
            },
            files,
        })
    }

    /// The complete page. This call waits for rust-analyzer.
    pub(crate) fn complete(&self, analyzer: &Analyzer) -> Result<GraphData> {
        let names = analyzer.names(self);
        let folder = if names.state == FactsState::Ready {
            DataFolder::Full
        } else {
            DataFolder::First
        };
        self.data(folder, &names)
    }

    /// The page for a server: the first data now, and the full data from a thread.
    pub(crate) fn feed(self, analyzer: Analyzer) -> Result<GraphFeed> {
        let state = if analyzer == Analyzer::Off {
            FactsState::None
        } else {
            FactsState::Working
        };
        let first = self.data(DataFolder::First, &Names::none(state, analyzer.off_note()))?.packed()?;
        let (feed, sender) = GraphFeed::new(first);
        if state == FactsState::Working {
            std::thread::spawn(move || {
                let next = self.complete(&analyzer).and_then(|data| Ok(data.packed()?));
                match next {
                    // A closed channel means that the server stopped.
                    Ok(graph) => drop(sender.send(Arc::new(graph))),
                    Err(error) => eprintln!("the graph page stays without names: {error:#}"),
                }
            });
        }
        Ok(feed)
    }
}
