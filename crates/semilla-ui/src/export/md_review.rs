//! [R152-4] The review of each step with a tree intent file as Markdown: the head and the
//! contents of the view with a link to each statement, then each statement as a heading with
//! its lines from the view of the library in a `diff` code block, and its judgment.

use std::fmt::Write as _;

use semilla_core::StepReport;
use semilla_core::treeform::{TreeForm, ViewBlock};

use super::{Model, code, fence, md};

/// The review of one step.
pub(super) struct MdReview<'r> {
    step: &'r StepReport,
    form: &'r TreeForm,
}

impl MdReview<'_> {
    /// The review of each step with a tree intent file, in the order of the steps.
    pub(super) fn all(out: &mut String, model: &Model) {
        let steps: Vec<MdReview> = model
            .report()
            .steps
            .iter()
            .filter_map(|step| {
                Some(MdReview {
                    step,
                    form: step.tree.as_ref()?,
                })
            })
            .filter(|review| !review.form.view.is_empty())
            .collect();
        if steps.is_empty() {
            return;
        }
        out.push_str("## Review by statement\n\n");
        for review in &steps {
            review.write(out);
        }
    }

    fn write(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "### Step {}: {}\n",
            self.step.step,
            md(&semilla_core::text::quoted(&self.step.intent))
        );
        let head: Vec<&str> = self.form.frame.lines().take_while(|line| *line != "contents:").collect();
        out.push_str(&fence("text", head.join("\n").trim_end(), ""));
        out.push_str("\nContents:\n\n");
        self.form
            .frame
            .lines()
            .skip_while(|line| *line != "contents:")
            .skip(1)
            .for_each(|line| self.contents_line(out, line));
        out.push('\n');
        for block in &self.form.view {
            self.statement(out, block, self.form.judgment_of(block.number));
        }
        let tail = self.form.tail();
        out.push_str(&fence("text", &tail.join("\n"), ""));
        out.push('\n');
    }

    /// The anchor of a statement of the step.
    fn anchor(&self, number: usize) -> String {
        format!("step-{}-statement-{number}", self.step.step)
    }

    /// One line of the contents as a list item: a step with its sentence, or a statement with a
    /// link to its heading and the counts of its lines.
    fn contents_line(&self, out: &mut String, line: &str) {
        let text = line.trim_start();
        if text.is_empty() {
            return;
        }
        let indent = " ".repeat(line.len() - text.len());
        let statement = text
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("] "))
            .and_then(|(number, rest)| Some((number.parse::<usize>().ok()?, rest)));
        let _ = match statement {
            Some((number, rest)) => {
                let (head, counts) = rest.rsplit_once("  (").map_or((rest, ""), |(head, counts)| (head, counts));
                let counts = if counts.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", md(counts.trim_end_matches(')')))
                };
                writeln!(
                    out,
                    "{indent}- [{}](#{}){counts}",
                    code(&format!("[{number}] {head}")),
                    self.anchor(number)
                )
            }
            None => writeln!(out, "{indent}- {}", md(text)),
        };
    }

    /// One statement: the lines of the view before it, its heading with its anchor, its lines,
    /// and its judgment.
    fn statement(&self, out: &mut String, block: &ViewBlock, judgment: Option<&semilla_core::treejudge::StatementJudgment>) {
        block
            .before
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .for_each(|line| {
                let _ = writeln!(out, "**{}**\n", md(line));
            });
        let _ = writeln!(out, "<a id=\"{}\"></a>\n", self.anchor(block.number));
        let _ = writeln!(out, "#### {}\n", code(&format!("[{}] {}", block.number, block.head())));
        let under = block.under();
        if !under.is_empty() {
            out.push_str(&fence("diff", &under.join("\n"), ""));
            out.push('\n');
        }
        if let Some(judgment) = judgment {
            let _ = writeln!(out, "Judgment: {}\n", md(&judgment.head()));
            let details = judgment.details();
            if !details.is_empty() {
                out.push_str(&fence("text", &details.join("\n"), ""));
                out.push('\n');
            }
        }
    }
}
