//! [R152-5] The review of each statement of a step with a tree intent file, as data of the UI:
//! the stored data of the library for each line of the statement (its kind, its print, its
//! side, its file and number, its text, the marks of its statements, the target of a `see`
//! line), the outline of a new file, the judgment, and the quality notes of the statement.

use serde::Serialize;

use semilla_core::treeform::TreeForm;
use semilla_core::treereview::{OutlineItem, ReviewNote, ReviewRow, StatementReview};

/// One statement of a step with its lines and its judgment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StatementView {
    pub step: usize,
    pub number: usize,
    /// One-based position within this stored step's intent file.
    pub intent_step: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub control_flow: Vec<String>,
    /// The head of the statement: its first line, with no number.
    pub head: String,
    /// The review contents use a short title and counts even when code is folded.
    pub summary: String,
    pub counts: String,
    /// The sentence of the step, on the first statement of the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_text: Option<String>,
    /// The `file` and `in` scopes of the statement.
    pub scopes: Vec<String>,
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

    fn one(step: usize, form: &TreeForm, statement: &StatementReview) -> StatementView {
        let judgment = form.judgment_of(statement.number);
        StatementView {
            step,
            number: statement.number,
            intent_step: statement.intent_step,
            control_flow: form.control_flow.get(&statement.number).cloned().unwrap_or_default(),
            head: statement.title().to_string(),
            summary: statement.summary.clone(),
            counts: statement.counts.clone(),
            step_text: statement.step.clone(),
            scopes: statement.scopes.clone(),
            outline: statement.outline.clone(),
            new_file: statement.new_file(),
            lines: statement.lines.clone(),
            judgment: judgment.map_or_default(semilla_core::treejudge::StatementJudgment::head),
            details: judgment.map_or_default(semilla_core::treejudge::StatementJudgment::details),
            notes: form.notes_of(Some(statement.number)).map(str::to_string).collect(),
        }
    }
}

impl StatementView {
    /// An offline review of one intent file. It uses the same statement list
    /// and controls as the live review. The requested step is the initial filter.
    ///
    /// # Errors
    /// The selected step has no statements, or the data cannot be encoded.
    pub fn intent_html(form: &TreeForm, review: &semilla_core::treereview::FoldReview, flow: bool, step: Option<usize>) -> anyhow::Result<String> {
        if let Some(number) = step {
            anyhow::ensure!(
                review.statements.iter().any(|st| st.intent_step == number),
                "no intent step {number} in this review"
            );
        }
        let statements: Vec<_> = review.statements.iter().map(|stmt| Self::one(1, form, stmt)).collect();
        let notes = [StepNotes {
            step: 1,
            head: form.notes_line.clone(),
            notes: form.notes.clone(),
        }];
        let data = serde_json::json!({ "statements": statements, "method_graphs": { "1": form.method_graphs }, "projects": { "1": form.project }, "notes": notes, "flow": flow, "step": step });
        // A '<' in repository text must never close the script element.
        let json = serde_json::to_string(&data)?.replace('<', "\\u003c");
        let css = include_str!("../assets/app.css");
        let script = include_str!("../assets/app.js");
        let graph_viewport = include_str!("../assets/graph-viewport.js");
        let structure_flow = include_str!("../assets/structure-flow.js");
        let syntax_tree = include_str!("../assets/syntax-tree.js");
        let graph = include_str!("../assets/method-flow.js");
        let context = include_str!("../assets/context-flow.js");
        let project = include_str!("../assets/project-flow.js");
        let elk = if form.method_graphs.is_empty() && form.project.context.is_empty() {
            ""
        } else {
            include_str!("../assets/vendor/elkjs/elk.bundled.js")
        };
        Ok(format!(
            r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Semilla · Intent review</title><style>{css}</style></head>
<body><main><div class="view" id="intent-review">
<h1>Intent review</h1>
<noscript>Enable JavaScript to filter this review.</noscript></div></main>
<script type="application/json" id="intent-data">{json}</script>
<script>{elk}</script>
<script>{graph_viewport}</script>
<script>{structure_flow}</script>
<script>{syntax_tree}</script>
<script>{graph}</script>
<script>{context}</script>
<script>{project}</script>
<script>{script}</script></body></html>"#
        ))
    }
}
