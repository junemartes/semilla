//! [R138-2] The form of a step with a tree intent file (design 138): the result line of the check
//! of the file and the frame of its review view. Each reader of a stored step prints this form
//! for such a step, and no typed statement, no proposal, and no map of Semilla.

use serde::{Deserialize, Serialize};

/// The line of a result with no compiled level (phase 1, or a check with no build): the
/// statements have no judgment yet.
pub const NOT_CONNECTED: &str = "note: this result has no compiled level (phase 1, or a check with no build): the statements have no judgment yet";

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
    /// [R142-4] Each statement of the file with its pairs: the change tree of the step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<TreeStatement>,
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
                    .map_or_else(|| vec![NOT_CONNECTED.to_string()], crate::treejudge::Judgment::lines),
            )
            .collect()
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
        // Negative: the form has no typed statement and no proposal.
        assert!(!lines.iter().any(|line| line.contains("`s.") || line.contains("proposed by Semilla")));
    }
}
