//! Filter the finished review. The complete intent is checked first so that
//! moves, edits of shared lines and nested statements retain their owners.

use std::collections::BTreeSet;

use crate::{ControlFlow, LineSide, ReviewBlock, ReviewLine, ReviewStatement, ReviewStep, Verdict, ViewFold, view_escape};

/// Presentation options for an intent diff.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReviewOptions {
    /// Include changed Rust decisions and exits above the lines of their statement.
    pub flow: bool,
    /// The one-based position in the ordered steps of the review.
    pub step: Option<usize>,
    /// How much of the source to display.
    pub fold: ViewFold,
}

impl Verdict<'_> {
    /// Render a complete mapping with optional control flow and step filtering.
    ///
    /// # Errors
    /// The two trees do not replay, or the requested step does not exist.
    pub fn review_selected(&self, options: ReviewOptions) -> Result<String, String> {
        if !self.accepted() {
            return Err(self.report().to_string());
        }
        let mut data = self.review_data(options.fold).ok_or_else(|| self.report())?;
        let count = data.steps.len();
        if let Some(number) = options.step {
            let Some(index) = number.checked_sub(1).filter(|index| *index < count) else {
                return Err(format!("no intent step {number} in this review ({count} steps, numbered from 1)"));
            };
            let mut step = data.steps.remove(index);
            step.hide_other_changes(&data.steps);
            let shown = step.statements.len();
            let noun = if shown == 1 { "statement" } else { "statements" };
            data.head = vec![format!("review: intent step {number} of {count}, {shown} {noun}")];
            data.steps = vec![step];
        }
        if options.flow {
            let mut flow = self.control_flow().unwrap_or_default();
            let shown = data
                .steps
                .iter_mut()
                .enumerate()
                .map(|(index, step)| {
                    if options.step.is_none() {
                        let number = index + 1;
                        if let (Some(text), Some(first)) = (&step.text, step.contents.first_mut()) {
                            *first = format!("intent step {number} \"{text}\"");
                        } else {
                            step.contents.insert(0, format!("intent step {number}"));
                        }
                    }
                    step.statements.iter_mut().filter_map(|stmt| stmt.show_control(&mut flow)).count()
                })
                .sum::<usize>();
            let summary = if shown == 0 {
                "control flow: no changed Rust decisions or exits identified".into()
            } else {
                let noun = if shown == 1 { "statement" } else { "statements" };
                format!("control flow: Rust decisions or exits changed in {shown} {noun}")
            };
            data.head.push(summary);
        }
        Ok(view_escape(&data.text()))
    }
}

impl ReviewStep {
    /// A context line is from the new revision. Do not present an edit of
    /// another step as unchanged context here. Keep shared signed lines intact.
    fn hide_other_changes(&mut self, others: &[Self]) {
        let mut hidden = BTreeSet::new();
        others.iter().flat_map(|step| &step.statements).for_each(|statement| {
            statement.count_lines(|sign, file, line| sign == '+' && hidden.insert((file, line)));
        });
        self.statements.iter_mut().flat_map(|stmt| &mut stmt.blocks).for_each(|block| {
            block.lines.iter_mut().for_each(|row| {
                if let ReviewLine::Code {
                    side: LineSide::Both,
                    file,
                    line,
                    ..
                } = row
                    && hidden.contains(&(file.as_str(), *line))
                {
                    *row = ReviewLine::Gap;
                }
            });
            block.lines.dedup_by(|a, b| matches!((a, b), (ReviewLine::Gap, ReviewLine::Gap)));
        });
    }
}

impl ReviewStatement {
    fn show_control(&mut self, flow: &mut ControlFlow) -> Option<()> {
        let changes = flow.remove(&self.number)?;
        let lines = std::iter::once("Control flow".to_string()).chain(changes).map(ReviewLine::Note).collect();
        self.blocks.insert(
            0,
            ReviewBlock {
                indent: self.indent(),
                place: None,
                lines,
            },
        );
        Some(())
    }
}
