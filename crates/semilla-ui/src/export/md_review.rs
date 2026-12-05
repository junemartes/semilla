//! [R152-4] The review of each step with a tree intent file in the Markdown and the HTML
//! report: the head of the view and the quality notes, the contents with a link to each
//! statement, then each statement with its anchor, its heading, the outline of a new file, its
//! lines as the library prints them (a new file folded), its judgment, and its notes. The two
//! reports read the same stored data.

use std::fmt::Write as _;

use semilla_core::StepReport;
use semilla_core::treeform::TreeForm;
use semilla_core::treereview::{OutlineItem, RowKind, RowSide, StatementReview};

use super::{Model, code, esc, esc_block, fence, md};

/// The review of one step.
pub(super) struct MdReview<'r> {
    step: &'r StepReport,
    form: &'r TreeForm,
}

impl<'r> MdReview<'r> {
    /// The review of each step with a tree intent file, in the order of the steps.
    fn steps(model: &'r Model) -> Vec<MdReview<'r>> {
        model
            .report()
            .steps
            .iter()
            .filter_map(|step| {
                Some(MdReview {
                    step,
                    form: step.tree.as_ref()?,
                })
            })
            .filter(|review| !review.form.statements_view().is_empty())
            .collect()
    }
}

impl MdReview<'_> {
    /// The Markdown part of each step with a tree intent file.
    pub(super) fn all(out: &mut String, model: &Model) {
        let steps = MdReview::steps(model);
        if steps.is_empty() {
            return;
        }
        out.push_str("## Review by statement\n\n");
        for review in &steps {
            review.write(out);
        }
    }

    /// The HTML part of each step with a tree intent file.
    pub(super) fn all_html(out: &mut String, model: &Model) {
        let steps = MdReview::steps(model);
        if steps.is_empty() {
            return;
        }
        out.push_str("<h2 id=\"statements\">Review by statement</h2>\n");
        for review in &steps {
            review.write_html(out);
        }
    }

    /// The head lines of the step: the count of the notes, each note on a step, and the head of
    /// the view.
    fn head(&self) -> Vec<String> {
        let notes = self.form.notes_head().into_iter().chain(self.form.notes_of(None)).map(str::to_string);
        notes.chain(self.form.view_head().iter().cloned()).collect()
    }

    fn title(&self) -> String {
        format!("Step {}: {}", self.step.step, semilla_core::text::quoted(&self.step.intent))
    }

    fn write(&self, out: &mut String) {
        let _ = writeln!(out, "### {}\n", md(&self.title()));
        out.push_str(&fence("text", &self.head().join("\n"), ""));
        out.push_str("\nContents:\n\n");
        self.form.statements_view().iter().for_each(|statement| {
            if let Some(step) = &statement.step {
                let _ = writeln!(out, "- step {}", md(&semilla_core::text::quoted(step)));
            }
            let counts = if statement.counts.is_empty() {
                String::new()
            } else {
                format!(" ({})", md(&statement.counts))
            };
            let _ = writeln!(
                out,
                "  - [{}](#{}){counts}",
                code(&format!("[{}] {}", statement.number, statement.summary)),
                self.anchor(statement.number)
            );
        });
        out.push('\n');
        self.form.statements_view().iter().for_each(|statement| self.statement(out, statement));
        out.push_str(&fence("text", &self.form.tail().join("\n"), ""));
        out.push('\n');
    }

    /// The anchor of a statement of the step.
    fn anchor(&self, number: usize) -> String {
        format!("step-{}-statement-{number}", self.step.step)
    }

    /// One statement: its step and scopes, its heading with its anchor, the rest of its text,
    /// its outline, its lines, its judgment, and its notes.
    fn statement(&self, out: &mut String, statement: &StatementReview) {
        let step = statement.step.iter().map(|step| format!("step {}", semilla_core::text::quoted(step)));
        step.chain(statement.scopes.iter().cloned()).for_each(|line| {
            let _ = writeln!(out, "**{}**\n", md(&line));
        });
        let _ = writeln!(out, "<a id=\"{}\"></a>\n", self.anchor(statement.number));
        let _ = writeln!(out, "#### {}\n", code(&format!("[{}] {}", statement.number, statement.title())));
        if statement.head.len() > 1 {
            out.push_str(&fence("text", &statement.head.join("\n"), ""));
            out.push('\n');
        }
        if statement.new_file() {
            out.push_str("Outline:\n\n");
            statement.outline.iter().for_each(|item| {
                let _ = writeln!(out, "- {}", md(&Outline(item).text()));
            });
            out.push('\n');
        }
        let lines: Vec<&str> = statement.lines.iter().map(|row| row.print.as_str()).collect();
        if !lines.is_empty() {
            let diff = fence("diff", &lines.join("\n"), "");
            let _ = if statement.new_file() {
                writeln!(
                    out,
                    "<details>\n<summary>{} lines of the new file</summary>\n\n{diff}\n</details>\n",
                    lines.len()
                )
            } else {
                writeln!(out, "{diff}")
            };
        }
        if let Some(judgment) = self.form.judgment_of(statement.number) {
            let _ = writeln!(out, "Judgment: {}\n", md(&judgment.head()));
            let details = judgment.details();
            if !details.is_empty() {
                out.push_str(&fence("text", &details.join("\n"), ""));
                out.push('\n');
            }
        }
        self.form.notes_of(Some(statement.number)).for_each(|note| {
            let _ = writeln!(out, "- {}", md(note));
        });
        out.push('\n');
    }

    fn write_html(&self, out: &mut String) {
        let _ = writeln!(out, "<h3>{}</h3>", esc(&self.title()));
        let _ = writeln!(out, "<pre>{}</pre>", esc_block(&self.head().join("\n")));
        let items = self.form.statements_view().iter().fold(String::new(), |mut items, statement| {
            let _ = writeln!(
                items,
                "<li><a href=\"#{}\"><code>{}</code></a> {}</li>",
                self.anchor(statement.number),
                esc(&format!("[{}] {}", statement.number, statement.summary)),
                esc(&statement.counts)
            );
            items
        });
        let _ = writeln!(out, "<ul class=\"contents\">\n{items}</ul>");
        self.form
            .statements_view()
            .iter()
            .for_each(|statement| self.statement_html(out, statement));
        let _ = writeln!(out, "<pre>{}</pre>", esc_block(&self.form.tail().join("\n")));
    }

    /// One statement in HTML: the parts of [`MdReview::statement`]; a side colors a line.
    fn statement_html(&self, out: &mut String, statement: &StatementReview) {
        let step = statement.step.iter().map(|step| format!("step {}", semilla_core::text::quoted(step)));
        step.chain(statement.scopes.iter().cloned()).for_each(|line| {
            let _ = writeln!(out, "<p><b>{}</b></p>", esc(&line));
        });
        let _ = writeln!(
            out,
            "<h4 id=\"{}\"><code>{}</code></h4>",
            self.anchor(statement.number),
            esc_block(&format!("[{}] {}", statement.number, statement.head.join("\n")))
        );
        if statement.new_file() {
            let items: Vec<String> = statement.outline.iter().map(|item| Outline(item).text()).collect();
            super::html_list(out, "outline", &items);
        }
        let lines = statement.lines.iter().fold(String::new(), |mut lines, row| {
            let class = match (row.kind, row.side) {
                (RowKind::Code, Some(RowSide::New)) => "add",
                (RowKind::Code, Some(RowSide::Old)) => "del",
                (RowKind::Code, _) => "ctx",
                _ => "muted",
            };
            let _ = write!(lines, "<span class=\"{class}\">{}\n</span>", esc_block(&row.print));
            lines
        });
        if !lines.is_empty() {
            let open = if statement.new_file() { "" } else { " open" };
            let _ = writeln!(
                out,
                "<details{open}><summary class=\"muted\">{} lines</summary><pre class=\"diff\">{lines}</pre></details>",
                statement.lines.len()
            );
        }
        if let Some(judgment) = self.form.judgment_of(statement.number) {
            let _ = writeln!(out, "<p>Judgment: {}</p>", esc(&judgment.head()));
            let details = judgment.details();
            if !details.is_empty() {
                let _ = writeln!(out, "<pre>{}</pre>", esc_block(&details.join("\n")));
            }
        }
        let notes: Vec<String> = self.form.notes_of(Some(statement.number)).map(str::to_string).collect();
        if !notes.is_empty() {
            super::html_list(out, "notes", &notes);
        }
    }
}

/// One item of the outline of a new file.
struct Outline<'o>(&'o OutlineItem);

impl Outline<'_> {
    /// The kind, the name, the lines, and the first doc line of the item.
    fn text(&self) -> String {
        let item = self.0;
        let doc = item.doc.as_ref().map_or_else(String::new, |doc| format!(" — {doc}"));
        format!("{} {} (lines {}-{}){doc}", item.kind, item.name, item.first, item.last)
    }
}
