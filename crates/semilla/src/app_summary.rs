//! The result line of a report: the verdict, the steps, and the statements.

use semilla_core::Report;
use semilla_core::report::{BuildCodeNote, StepReport};
use semilla_core::text::put_line;
use std::collections::BTreeSet;

/// A report, with the steps that have a check.
struct Summary<'a> {
    report: &'a Report,
    /// The note of the changed build code, if the build code changes.
    note: Option<&'a BuildCodeNote>,
    /// The steps with a check (design 28).
    checked: Vec<&'a StepReport>,
}

/// The result line (brief 5f, D1): the verdict, the steps, and the statements. It has no score.
pub(crate) fn summary_line(report: &Report) -> String {
    // The steps with no check (design 28). The counts of the line are the counts of the other
    // steps: a step with no check gives no result.
    let note = report.build_code.as_ref().filter(|note| !note.changes.is_empty());
    let skipped: BTreeSet<usize> = note.map_or_default(BuildCodeNote::not_checked).into_iter().collect();
    let checked: Vec<&StepReport> = report.steps.iter().filter(|step| !skipped.contains(&step.step)).collect();
    let summary = Summary { report, note, checked };
    let mut text = summary.result_line(summary.verdict());
    summary.put_notes(&mut text);
    text
}

impl Summary<'_> {
    /// The verdict word of the result.
    fn verdict(&self) -> &'static str {
        let report = self.report;
        let good = report.organization.is_empty() && report.steps.iter().all(StepReport::accepted);
        if report.not_complete() && good {
            // A result that is not complete, with no other problem.
            "not complete"
        } else if report.accepted && report.phase == "syntax" {
            // Phase 2 (the MIR checks) did not run: phase 1 is not the final result.
            "phase 1 ok; phase 2 (the MIR checks) is necessary: run `semilla status --wait`"
        } else if report.accepted {
            "accepted"
        } else {
            "rejected"
        }
    }

    /// The first line of the result, with its end of line. [R140-2] It counts the statements of
    /// the tree intent files.
    fn result_line(&self, verdict: &str) -> String {
        let steps = self.report.steps.len();
        let head = format!(
            "{steps} step{} · {}",
            if steps == 1 { "" } else { "s" },
            Self::statements(self.report.steps.iter())
        );
        let mut text = match self.note {
            // A4.3: the result of the checked steps, then the steps with no check and the cause.
            Some(note) if !note.ran => {
                let numbers: Vec<usize> = self.checked.iter().map(|step| step.step).collect();
                // The count of the checked steps only. The line names the other steps.
                let done = if numbers.is_empty() {
                    String::new()
                } else {
                    let count = Self::statements(self.checked.iter().copied());
                    format!(" · {}: {count}", semilla_core::report::step_ranges(&numbers))
                };
                format!("result: {verdict}{done} · {}", note.not_checked_text())
            }
            // A4.2: the result ran the changed build code.
            Some(note) => format!("result: {verdict} · {head} · {}", note.tag_text()),
            None => format!("result: {verdict} · {head}"),
        };
        text.push('\n');
        text
    }

    /// The count of the statements of the steps, with its noun.
    fn statements<'s>(steps: impl Iterator<Item = &'s StepReport>) -> String {
        let count: usize = steps.filter_map(|step| step.tree.as_ref()).map(|form| form.statements.len()).sum();
        format!("{count} statement{}", if count == 1 { "" } else { "s" })
    }

    /// The lines after the result line: the problems of the change set and the warnings.
    fn put_notes(&self, text: &mut String) {
        let report = self.report;
        for error in &report.organization {
            put_line(text, &format!("  ✗ {error}"));
        }
        for warning in &report.warnings {
            put_line(text, &format!("  ! {warning}"));
        }
    }
}
