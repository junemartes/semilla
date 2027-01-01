//! The change-set summary (design sections 11.2 and 11.3): the result, the counts, the problems,
//! the review of each statement, and the groups in the order of their first step.

use serde::Serialize;

use semilla_core::{Group, Report};

use crate::ctx::Ctx;

/// The data of the first view of the UI (`/api/changeset`).
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ChangeSetSummary {
    pub base_tree: String,
    pub head_tree: String,
    pub accepted: bool,
    /// True if a step has no check: it uses build code that the change set changes, and the
    /// command had `--no-build-code` (design 28). The result word is then `not complete`.
    pub not_complete: bool,
    pub step_count: usize,
    /// The statements of the tree intent files of all steps.
    pub statement_count: usize,
    pub organization: Vec<String>,
    pub warnings: Vec<String>,
    /// The base commit of the change set and its Semilla check (design 25.2).
    pub notices: Vec<String>,
    #[serde(flatten)]
    pub intent: semilla_view::IntentView,
    pub groups: Vec<GroupSummary>,
}

/// One group with its steps.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct GroupSummary {
    pub id: String,
    pub title: String,
    pub why: String,
    pub steps: Vec<StepLine>,
    /// True for the group that Semilla makes for the steps with no group.
    pub synthetic: bool,
}

/// One step of a group.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct StepLine {
    pub index: usize,
    pub intent: String,
    pub errors: Vec<String>,
}

impl ChangeSetSummary {
    /// The summary of the change set of `ctx`.
    #[must_use]
    pub(crate) fn of(ctx: &Ctx) -> ChangeSetSummary {
        let (set, report) = (&ctx.data.changeset, &ctx.data.report);
        let mut groups: Vec<&Group> = ctx.groups.iter().collect();
        // The order of the change set is the order of the steps, as numbers: the list of the
        // groups can have the order of the ID texts (`G1`, `G10`, `G2`).
        groups.sort_by_key(|group| group.steps.iter().min().copied().unwrap_or(usize::MAX));
        ChangeSetSummary {
            base_tree: set.base_tree.clone(),
            head_tree: set.head_tree.clone(),
            accepted: report.accepted,
            not_complete: report.not_complete(),
            step_count: set.steps.len(),
            statement_count: report
                .steps
                .iter()
                .filter_map(|step| step.tree.as_ref())
                .map(|form| form.statements.len())
                .sum(),
            organization: report.organization.clone(),
            warnings: report.warnings.clone(),
            notices: report.notices.clone(),
            intent: semilla_view::IntentView::of(report).for_report(),
            groups: groups.into_iter().map(|group| GroupSummary::of(ctx, group)).collect(),
        }
    }

    /// The result word of the change set. A step with no check gives `not complete` (design 28):
    /// the first notice gives the steps and the cause.
    #[must_use]
    pub(crate) fn result_word(&self) -> &'static str {
        match (self.accepted, self.not_complete) {
            (true, _) => "accepted",
            (false, true) => "not complete",
            (false, false) => "rejected",
        }
    }
}

impl GroupSummary {
    fn of(ctx: &Ctx, group: &Group) -> GroupSummary {
        GroupSummary {
            id: group.id.clone(),
            title: group.title.clone(),
            why: group.why.clone(),
            steps: group.steps.iter().map(|index| StepLine::of(ctx, *index)).collect(),
            synthetic: group.id == crate::ctx::UNGROUPED,
        }
    }
}

impl StepLine {
    fn of(ctx: &Ctx, index: usize) -> StepLine {
        let report: &Report = &ctx.data.report;
        let step = ctx.data.changeset.steps.iter().find(|step| step.index == index);
        StepLine {
            index,
            intent: step.map_or_default(|step| step.intent.clone()),
            errors: report
                .steps
                .iter()
                .find(|report| report.step == index)
                .map_or_default(|report| report.errors.clone()),
        }
    }
}
