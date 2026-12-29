//! The builder of the review data: the view writes each step, scope, statement, place, and
//! line into it in the order of the text.

use crate::viewdata::{LineSide, ReviewBlock, ReviewData, ReviewLine, ReviewOutline, ReviewPlace, ReviewStatement, ReviewStep, ReviewSubstep};
use crate::viewlines::Line;

/// The review data while the view writes it.
#[derive(Default)]
pub(crate) struct Sink {
    pub(crate) data: ReviewData,
    /// The header lines of the scopes that the next statement prints before it.
    scopes: Vec<String>,
    /// The substeps around the next statement.
    substeps: Vec<ReviewSubstep>,
    /// The count of the started substeps in the last step, then in each substep around the next
    /// statement.
    started: Vec<usize>,
}

impl Sink {
    /// Starts a step.
    pub(crate) fn step(&mut self, text: Option<String>) {
        self.started = vec![0];
        self.data.steps.push(ReviewStep {
            text,
            ..ReviewStep::default()
        });
    }

    /// True if the last step is a step with no text.
    pub(crate) fn in_loose_step(&self) -> bool {
        self.data.steps.last().is_some_and(|step| step.text.is_none())
    }

    /// Keeps a header line of a scope for the next statement.
    pub(crate) fn scope(&mut self, line: String) {
        self.scopes.push(line);
    }

    /// Starts a substep of the last step.
    pub(crate) fn open_substep(&mut self, text: &str) {
        let number = self.started.pop().unwrap_or_default() + 1;
        self.started.extend([number, 0]);
        let text = text.to_string();
        self.substeps.push(ReviewSubstep { number, text });
    }

    /// Ends the last substep.
    pub(crate) fn close_substep(&mut self) {
        self.started.pop();
        self.substeps.pop();
    }

    /// Starts a statement of the last step.
    pub(crate) fn statement(&mut self, number: usize, depth: usize, head: Vec<String>) {
        let scopes = std::mem::take(&mut self.scopes);
        let statement = ReviewStatement {
            number,
            depth,
            scopes,
            substeps: self.substeps.clone(),
            head,
            ..ReviewStatement::default()
        };
        if let Some(step) = self.data.steps.last_mut() {
            step.statements.push(statement);
        }
    }

    /// Sets the outline of the last statement.
    pub(crate) fn outline(&mut self, outline: Vec<ReviewOutline>) {
        if let Some(stmt) = self.data.steps.last_mut().and_then(|step| step.statements.last_mut()) {
            stmt.outline = outline;
        }
    }

    /// The blocks of the last statement.
    fn blocks(&mut self) -> Option<&mut Vec<ReviewBlock>> {
        self.data.steps.last_mut()?.statements.last_mut().map(|stmt| &mut stmt.blocks)
    }

    /// Starts a block with a place line.
    pub(crate) fn place(&mut self, indent: usize, place: ReviewPlace) {
        if let Some(blocks) = self.blocks() {
            blocks.push(ReviewBlock {
                indent,
                place: Some(place),
                lines: Vec::new(),
            });
        }
    }

    /// Adds the lines of code of one write: to the last block when it has the same indent and
    /// no lines of an earlier write, else to a new block.
    pub(crate) fn code(&mut self, indent: usize, lines: Vec<ReviewLine>) {
        if lines.is_empty() {
            return;
        }
        let written = |block: &ReviewBlock| {
            block.indent != indent
                || block
                    .lines
                    .iter()
                    .any(|line| !matches!(line, ReviewLine::See { .. } | ReviewLine::Flag(_)))
        };
        if let Some(block) = self.block_for(indent, written) {
            block.lines.extend(lines);
        }
    }

    /// Adds a `see` line or a flag line: to the last block when it has the same indent.
    pub(crate) fn line(&mut self, indent: usize, line: ReviewLine) {
        if let Some(block) = self.block_for(indent, |block: &ReviewBlock| block.indent != indent) {
            block.lines.push(line);
        }
    }

    /// Adds a block of `see` lines to the statement `number` that the view wrote before:
    /// its lines print under later statements.
    pub(crate) fn see_later(&mut self, number: usize, sees: Vec<ReviewLine>) {
        let statements = self.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        if let Some(stmt) = statements.filter(|stmt| stmt.number == number).last() {
            stmt.blocks.push(ReviewBlock {
                indent: stmt.indent(),
                place: None,
                lines: sees,
            });
        }
    }

    /// The last block, or a new block with no place when `fresh` holds for the last block.
    fn block_for(&mut self, indent: usize, fresh: impl Fn(&ReviewBlock) -> bool) -> Option<&mut ReviewBlock> {
        let blocks = self.blocks()?;
        if blocks.last().is_none_or(fresh) {
            blocks.push(ReviewBlock {
                indent,
                ..ReviewBlock::default()
            });
        }
        blocks.last_mut()
    }
}

impl Line {
    /// The line as a line of the review data, with the statements that change it.
    pub(crate) fn data(&self, marks: Vec<usize>) -> ReviewLine {
        let counted = |spots: &[(char, crate::viewlines::Spot)]| spots.iter().map(|(sign, spot)| (*sign, spot.file.clone(), spot.line)).collect();
        match self {
            Line::Code(sign, spot, text) => ReviewLine::Code {
                side: LineSide::of(*sign),
                file: spot.file.clone(),
                line: spot.line,
                text: text.clone(),
                marks,
                changed: Vec::new(),
            },
            Line::Note(note) if note == "…" => ReviewLine::Gap,
            Line::Note(note) => ReviewLine::Note(note.clone()),
            Line::Fold(text, spots) => ReviewLine::Fold {
                text: text.clone(),
                counted: counted(spots),
            },
            Line::Same(text, spots) => ReviewLine::Same {
                text: text.clone(),
                counted: counted(spots),
            },
        }
    }
}
