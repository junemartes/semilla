//! [R138-2] The form of a step with a tree intent file (design 138): the result line of the check
//! of the file and the frame of its review view. Each reader of a stored step prints this form
//! for such a step, and no typed statement, no proposal, and no map of Semilla.

use serde::{Deserialize, Serialize};

/// The line of a result with no compiled level (phase 1, or a check with no build): the
/// statements have no judgment yet.
pub const NOT_CONNECTED: &str = "note: this result has no compiled level (phase 1, or a check with no build): the statements have no judgment yet";

/// The line of a result for a tree with no package: no command gives a judgment later.
pub const NO_PACKAGE: &str = "note: the tree has no `Cargo.toml` at its root, so there is no compiled level: the statements get no judgment, and only the two syntax trees are checked";

/// The form of a step with a tree intent file, from the check of the stored trees and the
/// stored text of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeForm {
    /// The path of the intent file in the repository folder.
    pub path: String,
    /// The result line of the check: `result: EQUAL: …`.
    pub result: String,
    /// The frame of the review view: its head (the counts and the flags) and its contents
    /// (each step of the file with its sentence, each statement with the counts of its lines).
    pub frame: String,
    /// The count of the changed lines of the step. An accepted file states each of them.
    pub changed_lines: usize,
    /// [R140-2] The number of each statement of the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statements: Vec<usize>,
    /// [R138-6] The judgment of each statement by the compiled level. `None`: the result has
    /// no compiled level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgment: Option<crate::treejudge::Judgment>,
    /// True if the new tree has no `Cargo.toml` at its root, so that no check of it has a
    /// compiled level.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_package: bool,
    /// [R142-4] Each statement of the file with its pairs: the change tree of the step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TreeStatement>,
    /// [R152-1] The review of each statement from the data of the library, for each fold of
    /// the view.
    #[serde(default, skip_serializing_if = "crate::treereview::Review::is_missing")]
    pub review: crate::treereview::Review,
    /// [R152-3] The fold of the review that the readers print.
    #[serde(skip)]
    pub fold: crate::treereview::ReviewFold,
    /// [R152-7] The quality notes of the intent file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::treereview::ReviewNote>,
    /// [R152-7] The head line of the notes, as the library prints it: their count.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes_line: String,
    /// Whole-method control flow on both sides of the intent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub method_graphs: Vec<crate::methodflow::MethodGraph>,
    /// Navigation index for the interactive review of this pair of trees.
    #[serde(default, skip_serializing_if = "crate::methodflow::ProjectFlow::is_empty")]
    pub project: crate::methodflow::ProjectFlow,
    /// Signed Rust control changes by statement, shared by every fold.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub control_flow: std::collections::BTreeMap<usize, Vec<String>>,
}

/// [R142-4] One statement of a tree intent file in the change tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeStatement {
    pub number: usize,
    /// The sentence of the step of the statement.
    pub step: String,
    /// The text of the statement as the file writes it.
    pub text: String,
    /// Each pair that is not kept, as `KIND OLD -> NEW` with the file, the lines, and the label
    /// of each side.
    pub pairs: Vec<TreePairLine>,
}

/// [R142-4] One pair of a statement in the change tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreePairLine {
    /// `added`, `removed`, `changed`, `moved`, `copied`, or `group`.
    pub kind: String,
    pub old: Vec<String>,
    pub new: Vec<String>,
}

impl TreeForm {
    /// The lines of the form in the output of a reader, with no indent.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let head = [
            format!("intent file `{}` (a list of transformations of the old syntax tree):", self.path),
            self.result.clone(),
        ];
        head.into_iter()
            .chain(self.frame.lines().filter(|line| !line.is_empty()).map(str::to_string))
            .chain([self.remaining_line()])
            .chain(
                self.judgment
                    .as_ref()
                    .map_or_else(|| vec![self.not_judged().to_string()], crate::treejudge::Judgment::lines),
            )
            .collect()
    }

    /// [R152-2] The review of the step: the lines of [`TreeForm::view_lines`], then the line of
    /// the map check. No indent.
    #[must_use]
    pub fn review_lines(&self) -> Vec<String> {
        self.view_lines().into_iter().chain(self.tail()).collect()
    }

    /// [R152-2] The judgment of the statement `number`; `None` with no compiled level.
    #[must_use]
    pub fn judgment_of(&self, number: usize) -> Option<&crate::treejudge::StatementJudgment> {
        self.judgment
            .iter()
            .flat_map(|judgment| &judgment.statements)
            .find(|statement| statement.number == number)
    }

    /// [R152-2] The lines after the statements: the map check and each difference that is not in
    /// a statement, or the line of a result with no compiled level.
    #[must_use]
    pub fn tail(&self) -> Vec<String> {
        self.judgment
            .as_ref()
            .map_or_else(|| vec![self.not_judged().to_string()], crate::treejudge::Judgment::tail)
    }

    /// The line of a result with no judgment, with its cause.
    fn not_judged(&self) -> &'static str {
        if self.no_package { NO_PACKAGE } else { NOT_CONNECTED }
    }

    /// [R138-3] The line of the remaining diff: an accepted file states each changed line, so
    /// no changed line is without a statement.
    #[must_use]
    pub fn remaining_line(&self) -> String {
        format!(
            "remaining diff: 0 hunk(s), 0 of {} changed line(s) with no statement (an accepted tree intent file states each changed line)",
            self.changed_lines
        )
    }
}

/// [R152-2] The review of the steps of a change set with a tree intent file.
pub struct StepsReview<'s> {
    pub steps: &'s [crate::StepReport],
}

impl StepsReview<'_> {
    /// The terminal text, in the order of the steps: for each step its head line and the lines
    /// of [`TreeForm::review_lines`], each as the library prints it.
    #[must_use]
    pub fn text(&self) -> String {
        self.steps
            .iter()
            .filter_map(|step| Some((step, step.tree.as_ref()?)))
            .fold(String::new(), |mut out, (step, form)| {
                crate::text::put_line(&mut out, &format!("step {}  {}", step.step, crate::text::quoted(&step.intent)));
                form.review_lines()
                    .iter()
                    .for_each(|line| crate::text::put_line(&mut out, &if line.is_empty() { String::new() } else { format!("  {line}") }));
                out.push('\n');
                out
            })
    }
}

/// [R142-4] The change tree of a change set whose steps each have a tree intent file: each step,
/// each statement of its file with its judgment, and each pair of the statement.
pub struct FormTree<'f> {
    /// The forms of the steps, with the number of each step.
    pub forms: Vec<(usize, &'f TreeForm)>,
}

impl FormTree<'_> {
    /// The root node of the change tree.
    #[must_use]
    pub fn tree(&self) -> crate::view::TreeNode {
        let steps = self.forms.iter().map(|(step, form)| form.step_node(*step)).collect();
        FormTree::node("change set".into(), "change set".into(), crate::view::Status::Changed, steps)
    }

    fn node(id: String, label: String, status: crate::view::Status, children: Vec<crate::view::TreeNode>) -> crate::view::TreeNode {
        crate::view::TreeNode {
            id,
            label,
            status,
            category: None,
            compare: None,
            build_code: None,
            claims: Vec::new(),
            diff: None,
            summary: None,
            steps: Vec::new(),
            children,
        }
    }
}

impl TreeForm {
    /// [R142-4] The node of one step: each statement with the head line of its judgment, and each
    /// pair of the statement.
    fn step_node(&self, step: usize) -> crate::view::TreeNode {
        let judged: std::collections::BTreeMap<usize, String> = self
            .judgment
            .iter()
            .flat_map(|judgment| &judgment.statements)
            .map(|statement| (statement.number, statement.head()))
            .collect();
        let statements = self
            .items
            .iter()
            .map(|statement| {
                let pairs = statement
                    .pairs
                    .iter()
                    .enumerate()
                    .map(|(at, pair)| pair.node(&format!("step {step} [{}] pair {at}", statement.number)))
                    .collect();
                let mut node = FormTree::node(
                    format!("step {step} [{}]", statement.number),
                    format!("[{}] {}", statement.number, statement.text),
                    crate::view::Status::Changed,
                    pairs,
                );
                node.summary = judged.get(&statement.number).cloned();
                node
            })
            .collect();
        let title = self.items.first().map_or_default(|statement| statement.step.clone());
        FormTree::node(
            format!("step {step}"),
            format!("step {step} \"{title}\""),
            crate::view::Status::Changed,
            statements,
        )
    }
}

impl TreePairLine {
    /// The node of the pair: its kind gives the marker; the label names its two sides.
    fn node(&self, id: &str) -> crate::view::TreeNode {
        let status = match self.kind.as_str() {
            "added" => crate::view::Status::Added,
            "removed" => crate::view::Status::Removed,
            "moved" | "copied" => crate::view::Status::Moved,
            _ => crate::view::Status::Changed,
        };
        let label = match (self.old.is_empty(), self.new.is_empty()) {
            (true, _) => self.new.join(", "),
            (_, true) => self.old.join(", "),
            _ => format!("{} -> {}", self.old.join(", "), self.new.join(", ")),
        };
        FormTree::node(id.to_string(), format!("{} {label}", self.kind), status, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_has_the_result_line_the_frame_and_no_proposal() {
        let form = TreeForm {
            path: ".semilla/intent/step.intent".into(),
            result: "result: EQUAL: 1 statements, 0 false; 0 errors of the intent file; 0 files differ".into(),
            frame: "review: 1 files; 1 statements (rewrite 1)\n\ncontents:\nstep \"Raise.\"\n  [1] rewrite { 2 } => { 3 }  (changed -1 +1)\n".into(),
            changed_lines: 2,
            judgment: None,
            statements: vec![1],
            items: vec![TreeStatement {
                number: 1,
                step: "Raise.".into(),
                text: "rewrite { 2 } => { 3 }".into(),
                pairs: vec![TreePairLine {
                    kind: "changed".into(),
                    old: vec!["src/lib.rs:2-2 fn a".into()],
                    new: vec!["src/lib.rs:2-2 fn a".into()],
                }],
            }],
            ..TreeForm::default()
        };
        // [R142-4] The change tree is the tree of the file: the step, the statement, the pair.
        let tree = FormTree { forms: vec![(0, &form)] }.tree().render();
        assert!(tree.contains("~ step 0 \"Raise.\""), "{tree}");
        assert!(tree.contains("~ [1] rewrite { 2 } => { 3 }"), "{tree}");
        assert!(tree.contains("~ changed src/lib.rs:2-2 fn a -> src/lib.rs:2-2 fn a"), "{tree}");
        let lines = form.lines();
        assert_eq!(lines[1], form.result);
        assert!(lines.iter().any(|line| line == "  [1] rewrite { 2 } => { 3 }  (changed -1 +1)"));
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("remaining diff: 0 hunk(s), 0 of 2 changed line(s) with no statement"))
        );
        assert_eq!(lines.last().map(String::as_str), Some(NOT_CONNECTED));
        // A tree with no package gets no judgment from a later check, and the form says so.
        let bare = TreeForm {
            no_package: true,
            ..form.clone()
        };
        assert_eq!(bare.lines().last().map(String::as_str), Some(NO_PACKAGE));
        assert_eq!(bare.tail(), [NO_PACKAGE]);
        // Negative: the form has no typed statement and no proposal.
        assert!(!lines.iter().any(|line| line.contains("`s.") || line.contains("proposed by Semilla")));
    }

    /// A stored statement with its print and one line of code.
    fn statement(number: usize, step: Option<&str>, print: &[&str]) -> crate::treereview::StatementReview {
        crate::treereview::StatementReview {
            number,
            step: step.map(str::to_string),
            indent: 6,
            print: print.iter().map(|line| (*line).to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_review_puts_the_judgment_and_the_notes_under_the_print_of_each_statement() {
        use crate::treereview::{FoldReview, Folds, Review, ReviewNote};
        let removed = FoldReview {
            statements: vec![
                statement(
                    1,
                    Some("One."),
                    &["", "step \"One.\"", "  [1] rewrite { 2 } => { 3 }", "      +    2  x(3)"],
                ),
                statement(2, None, &["  [2] add fn b", "      +    6  fn b() {}"]),
            ],
            ..FoldReview::default()
        };
        let form = TreeForm {
            frame: "review: 1 files; 2 statements\n\ncontents:\nstep \"One.\"\n".into(),
            review: Review::Folds(Box::new(Folds { removed, ..Folds::default() })),
            notes: vec![
                ReviewNote {
                    statement: Some(2),
                    text: "note: hidden name: statement 2 (intent line 4): b".into(),
                },
                ReviewNote {
                    statement: None,
                    text: "note: step text: step at intent line 1: short".into(),
                },
            ],
            notes_line: "quality notes: 2 (a note does not change the result)".into(),
            judgment: Some(crate::treejudge::Judgment {
                statements: vec![crate::treejudge::StatementJudgment {
                    number: 1,
                    code: true,
                    equal: vec!["`a` (src/lib.rs:2): equivalent".into()],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..TreeForm::default()
        };
        let lines = form.review_lines();
        let at = |text: &str| lines.iter().position(|line| line == text);
        assert_eq!(
            lines[..3],
            [
                "quality notes: 2 (a note does not change the result)",
                "note: step text: step at intent line 1: short",
                "review: 1 files; 2 statements"
            ]
        );
        assert!(
            at("      +    2  x(3)") < at("      judgment: 1 body: 1 with equal compiled code, 0 with a compiled difference"),
            "{lines:#?}"
        );
        assert!(at("        equal: `a` (src/lib.rs:2): equivalent").is_some(), "{lines:#?}");
        assert!(
            at("      +    6  fn b() {}") < at("      note: hidden name: statement 2 (intent line 4): b"),
            "{lines:#?}"
        );
        assert!(
            lines.last().is_some_and(|line| line.starts_with("map check: 0 compiled difference(s)")),
            "{lines:#?}"
        );
        // Negative: a statement with no judgment gets no judgment line; with no note, the head is the frame.
        assert_eq!(lines.iter().filter(|line| line.contains("judgment:")).count(), 1, "{lines:#?}");
        let plain = TreeForm { notes: Vec::new(), ..form };
        assert_eq!(plain.review_lines().first().map(String::as_str), Some("review: 1 files; 2 statements"));
    }

    #[test]
    fn each_fold_prints_its_own_review_and_a_step_with_no_review_prints_one_line() {
        use crate::treereview::{FoldReview, Folds, MISSING, Review, ReviewFold};
        let fold = |line: &str| FoldReview {
            statements: vec![statement(1, None, &[line])],
            ..FoldReview::default()
        };
        let form = TreeForm {
            frame: "review: 1 files; 1 statements\n".into(),
            review: Review::Folds(Box::new(Folds {
                removed: fold("  [1] removed"),
                carried: fold("  [1] carried"),
                large: fold("  [1] large"),
            })),
            ..TreeForm::default()
        };
        // [R152-3] Each fold of the command prints the review of that fold.
        let shown: Vec<String> = [ReviewFold::Removed, ReviewFold::Carried, ReviewFold::Large]
            .into_iter()
            .flat_map(|fold| {
                let mut form = form.clone();
                form.show_fold(fold);
                form.view_lines().into_iter().skip(1)
            })
            .collect();
        assert_eq!(shown, ["  [1] removed", "  [1] carried", "  [1] large"]);
        // A step of an older version has no review: one line says to check it again.
        let old: TreeForm = serde_json::from_str(r#"{"path":"p","result":"r","frame":"review: 1 files\n","changed_lines":1}"#).unwrap();
        assert_eq!(old.view_lines(), ["review: 1 files", MISSING]);
        assert_eq!(old.statements_view(), &[]);
        // A print that does not cut into its statements gives its message and no statement.
        let wrong = TreeForm {
            review: Review::NotCut("the message".into()),
            ..form
        };
        assert_eq!(wrong.view_lines(), ["review: 1 files; 1 statements", "the message"]);
    }
}
