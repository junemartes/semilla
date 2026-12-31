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
