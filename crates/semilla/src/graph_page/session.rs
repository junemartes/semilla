//! The graph page of a recorded change set.

use std::path::Path;

use anyhow::{Context as _, Result};
use semilla_ui::UiData;
use semilla_ui::graphview::PageLink;
use semilla_view::IntentView;

use super::{GraphPage, GraphStep, StepTree};
use crate::app::App;

impl App {
    /// The graph page of a change set, or `None` when no step has a tree intent file. `target`
    /// is the commit, or `session`.
    pub(crate) fn graph_page(&self, target: &str, data: &UiData) -> Result<Option<GraphPage>> {
        let steps = data
            .report
            .steps
            .iter()
            .filter(|report| report.tree.is_some())
            .filter_map(|report| {
                let step = data.changeset.steps.iter().find(|step| step.index == report.step)?;
                Some((step, report))
            })
            .map(|(step, report)| {
                let one = semilla_core::Report {
                    steps: vec![report.clone()],
                    ..semilla_core::Report::default()
                };
                Ok(GraphStep {
                    step: step.index,
                    title: step.intent.clone(),
                    view: IntentView::of(&one),
                    old: StepTree::load(&self.repo.materialize(&step.tree_before)?)?,
                    new: StepTree::load(&self.repo.materialize(&step.tree_after)?)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if steps.is_empty() {
            return Ok(None);
        }
        // The session keeps its marks when a new step comes, so its key is its base.
        let (title, key) = if target == "session" {
            ("Session".to_string(), data.changeset.base_tree.clone())
        } else {
            (self.repo.git(&["log", "-1", "--format=%s", target])?, target.to_string())
        };
        Ok(Some(GraphPage {
            title,
            key,
            links: vec![PageLink {
                label: "Report".into(),
                href: "/report/".into(),
            }],
            steps,
        }))
    }
}

impl GraphPage {
    /// The page of an intent file and two folders. `view` is the review of the checked file.
    pub(crate) fn of_folders(old: &Path, new: &Path, intent: &Path, view: IntentView) -> Result<Self> {
        let text = std::fs::read(intent).with_context(|| format!("cannot read {}", intent.display()))?;
        let title = intent.file_stem().unwrap_or(intent.as_os_str()).to_string_lossy().into_owned();
        Ok(Self {
            title: title.clone(),
            key: format!("{:016x}", semilla_repo::store::stable_hash(&text)),
            links: Vec::new(),
            steps: vec![GraphStep {
                step: semilla_view::OFFLINE_STEP,
                title,
                view,
                old: StepTree::load(old)?,
                new: StepTree::load(new)?,
            }],
        })
    }
}
