//! The views that the UI and the CLI show: the source texts and the text report.

use std::fmt::Write as _;

use semilla_core::{StepReport, text};

mod netmap;

pub use netmap::{NetMap, Sources};

/// The text report of the steps (design section 8.15): for each step its head line, the form of
/// its tree intent file ([R138-2]), the command that gives its hunks, and its errors.
#[must_use]
pub fn text_report(steps: &[StepReport]) -> String {
    steps.iter().fold(String::new(), |mut out, step| {
        // Each line can hold text of the agent or of the repository: `put_line` shows each hidden
        // character of a line as an escape, so no text starts a new line (5k, A2).
        text::put_line(&mut out, &format!("step {}  {}", step.step, text::quoted(&step.intent)));
        let form = step.tree.iter().flat_map(semilla_core::treeform::TreeForm::lines);
        for line in form.chain(step.hunk_lines()) {
            text::put_line(&mut out, &format!("  {line}"));
        }
        for error in &step.errors {
            // The output of a tool has more than one line: each next line gets an indent.
            let _ = writeln!(out, "  ✗ error: {}", text::block_indent(error, "      "));
        }
        out.push('\n');
        out
    })
}

#[cfg(test)]
mod tests {
    use semilla_core::{StepReport, report::DiffHunk};

    /// A step with one hunk: line 3 of `src/lib.rs` becomes lines 3 and 4.
    fn step(own_diff: bool, errors: &[&str]) -> StepReport {
        StepReport {
            step: 2,
            intent: "Add the discount".into(),
            errors: errors.iter().map(ToString::to_string).collect(),
            hunks: vec![DiffHunk {
                file: "src/lib.rs".into(),
                old_start: 3,
                old_count: 1,
                new_start: 3,
                new_count: 2,
            }],
            own_diff,
            diff_trees: vec!["aaaa".into(), "bbbb".into()],
            ..StepReport::default()
        }
    }

    #[test]
    fn the_text_of_a_step_has_its_head_its_diff_command_and_its_errors() {
        let text = super::text_report(&[step(false, &["the build failed\nat src/lib.rs:3"])]);
        let diff = semilla_core::report::LINE_DIFF_COMMAND;
        assert_eq!(
            text,
            format!("step 2  \"Add the discount\"\n  hunks: `{diff} aaaa bbbb`\n  ✗ error: the build failed\n      at src/lib.rs:3\n\n")
        );
    }

    #[test]
    fn a_step_with_no_diff_of_git_lists_the_hunks_of_semilla() {
        let text = super::text_report(&[step(true, &[])]);
        assert!(text.contains("git gave no line diff of this step; the 1 hunk(s)"), "{text}");
        assert!(text.contains("\n    src/lib.rs @@ -3 +3,2 @@\n"), "{text}");
    }
}
