//! Build the same intent data for a live report or a standalone review.
//! Only extraction needs the syntax checker. Renderers can consume stored
//! reports with default features disabled.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::methodflow::ProjectItem;
use semilla_core::treeform::TreeForm;
use semilla_core::treereview::FoldReview;
use serde::Serialize;

mod statements;
pub use statements::{StatementView, StepNotes};

#[cfg(feature = "extract")]
mod extract;
#[cfg(feature = "extract")]
mod input;
#[cfg(feature = "extract")]
mod syntax;
#[cfg(feature = "extract")]
pub use extract::StoredReview;
#[cfg(feature = "extract")]
pub use input::IntentSource;
#[cfg(feature = "extract")]
pub use syntax::SyntaxEntry;

/// The statement and source data in a report, keyed by recorded step.
#[derive(Clone, Debug, Serialize)]
pub struct IntentView {
    /// [R152-5] Each statement of each step with a tree intent file, with its lines and its
    /// judgment: the first view of the change set.
    pub statements: Vec<StatementView>,
    /// Each recorded step compares its own two trees.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<usize, semilla_core::methodflow::ProjectFlow>,
    /// [R152-7] The quality notes of each step with notes: the step, the count of the notes, and
    /// each note with its statement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_notes: Vec<StepNotes>,
}

impl IntentView {
    #[must_use]
    pub fn of(report: &semilla_core::Report) -> Self {
        Self {
            statements: StatementView::of(report),
            projects: report
                .steps
                .iter()
                .filter_map(|step| {
                    let project = &step.tree.as_ref()?.project;
                    (!project.is_empty()).then(|| (step.step, project.clone()))
                })
                .collect(),
            review_notes: StatementView::notes(report),
        }
    }

    /// The view for the report by statement. The report reads only the declarations of the files
    /// that its lines name. The graph page reads all of them.
    #[must_use]
    pub fn for_report(mut self) -> Self {
        let rows = self
            .statements
            .iter()
            .flat_map(|statement| statement.lines.iter().map(|row| (statement.step, row)));
        let shown: BTreeSet<(usize, &str)> = rows
            .flat_map(|(step, row)| {
                let sites = row.sites.iter().map(|site| site.file.as_str());
                sites.chain([row.file.as_str()]).map(move |file| (step, file))
            })
            .collect();
        self.projects.iter_mut().for_each(|(step, project)| {
            let is_shown = |item: &ProjectItem| item.old.iter().chain(&item.new).any(|site| shown.contains(&(*step, site.file.as_str())));
            project.items.retain(is_shown);
        });
        self
    }
}

/// The number of the one recorded step of a standalone intent.
pub const OFFLINE_STEP: usize = 1;

/// A standalone intent compares one pair of trees. Filtering happens in
/// the browser, so changing the initial step never discards other steps.
#[derive(Debug, Serialize)]
pub struct OfflineReview {
    #[serde(flatten)]
    pub view: IntentView,
    flow: bool,
    step: Option<usize>,
}

impl OfflineReview {
    /// # Errors
    /// The requested intent step has no statements in the review.
    pub fn new(form: TreeForm, review: &FoldReview, flow: bool, step: Option<usize>) -> Result<Self, String> {
        if let Some(number) = step
            && !review.statements.iter().any(|st| st.intent_step == number)
        {
            return Err(format!("no intent step {number} in this review"));
        }
        let statements = review
            .statements
            .iter()
            .map(|stmt| StatementView::one(OFFLINE_STEP, &form, stmt))
            .collect();
        let review_notes = vec![StepNotes {
            step: OFFLINE_STEP,
            head: form.notes_line,
            notes: form.notes,
        }];
        Ok(Self {
            view: IntentView {
                statements,
                projects: [(OFFLINE_STEP, form.project)].into(),
                review_notes,
            },
            flow,
            step,
        })
    }
}
