//! [R152-5] The review of each statement of a step with a tree intent file, as data of the UI:
//! the stored data of the library for each line of the statement (its kind, its print, its
//! side, its file and number, its text, the marks of its statements, the target of a `see`
//! line), the outline of a new file, the judgment, and the quality notes of the statement.

use serde::Serialize;

use semilla_core::treeform::TreeForm;
use semilla_core::treereview::{OutlineItem, ReviewNote, ReviewRow, StatementReview, Substep};

/// One statement of a step with its lines and its judgment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StatementView {
    pub step: usize,
    pub number: usize,
    /// One-based position within this stored step's intent file.
    pub intent_step: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub control_flow: Vec<String>,
    /// All lines of the checked statement heading, without its number.
    pub head: String,
    /// The review contents use a short title and counts even when code is folded.
    pub summary: String,
    pub counts: String,
    /// The sentence of the step, on the first statement of the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_text: Option<String>,
    /// The `file` and `in` scopes of the statement.
    pub scopes: Vec<String>,
    /// The substeps around the statement, from the outer one to the inner one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub substeps: Vec<Substep>,
    /// [R152-8] The outline of the new Rust file that the statement adds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<OutlineItem>,
    /// [R152-8] True for a statement that adds a new Rust file: its lines are folded at the
    /// start.
    pub new_file: bool,
    pub lines: Vec<ReviewRow>,
    /// The head of the judgment (`2 bodies: …`); empty with no compiled level.
    pub judgment: String,
    /// The lines of the judgment under its head.
    pub details: Vec<String>,
    /// [R152-7] The quality notes of the statement.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// [R152-7] The quality notes of one step.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StepNotes {
    pub step: usize,
    /// The head line of the notes: their count, as the library prints it.
    pub head: String,
    /// Each note with its statement; a note on a step has no statement.
    pub notes: Vec<ReviewNote>,
}

impl StatementView {
    /// The statements of each step of the report, in the order of the steps.
    #[must_use]
    pub fn of(report: &semilla_core::Report) -> Vec<StatementView> {
        report
            .steps
            .iter()
            .filter_map(|step| Some((step.step, step.tree.as_ref()?)))
            .flat_map(|(step, form)| {
                form.statements_view()
                    .iter()
                    .map(move |statement| StatementView::one(step, form, statement))
            })
            .collect()
    }

    /// [R152-7] The quality notes of each step with notes, in the order of the steps.
    #[must_use]
    pub fn notes(report: &semilla_core::Report) -> Vec<StepNotes> {
        report
            .steps
            .iter()
            .filter_map(|step| {
                let form = step.tree.as_ref()?;
                Some(StepNotes {
                    step: step.step,
                    head: form.notes_head()?.to_string(),
                    notes: form.notes.clone(),
                })
            })
            .collect()
    }

    pub(crate) fn one(step: usize, form: &TreeForm, statement: &StatementReview) -> StatementView {
        let judgment = form.judgment_of(statement.number);
        StatementView {
            step,
            number: statement.number,
            intent_step: statement.intent_step,
            control_flow: form.control_flow.get(&statement.number).cloned().unwrap_or_default(),
            head: statement.head.join("\n"),
            summary: statement.summary.clone(),
            counts: statement.counts.clone(),
            step_text: statement.step.clone(),
            scopes: statement.scopes.clone(),
            substeps: statement.substeps.clone(),
            outline: statement.outline.clone(),
            new_file: statement.new_file(),
            lines: statement.lines.clone(),
            judgment: judgment.map_or_default(semilla_core::treejudge::StatementJudgment::head),
            details: judgment.map_or_default(semilla_core::treejudge::StatementJudgment::details),
            notes: form.notes_of(Some(statement.number)).map(str::to_string).collect(),
        }
    }
}
