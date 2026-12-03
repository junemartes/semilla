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
        };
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
