//! No repeated code in the review data.
//!
//! - The head of a statement folds when more than [`HEAD_AGAIN`] of its lines print again as
//!   code below it: the head keeps its comments and the statement on one line with each block of
//!   code as `{ … }`, so it keeps each part that is no code of the lines below (the kind, the
//!   scope, the anchor, `except`, `unlike`); the data counts the lines that the fold leaves out.
//! - A `text`, `comment`, or `doc` statement shows only the lines that it changes, with
//!   [`TEXT_CONTEXT`] kept lines before and after them: a long doc, comment, or string does not
//!   print in full under each such statement.

use crate::review::View;
use crate::viewdata::{LineSide, ReviewLine, ReviewStatement};

/// The most lines of a head that can print again as code below it.
pub(crate) const HEAD_AGAIN: usize = 2;

/// The count of kept lines before and after a changed line of a `text`, `comment`, or `doc`
/// statement.
const TEXT_CONTEXT: usize = 2;

/// The least count of characters of a head line that the test of [`ReviewStatement::head_again`]
/// reads: a shorter line (`} => {`, `.collect();`) occurs by chance.
const HEAD_LINE_MIN: usize = 12;

/// The kinds of statement that change a part of a doc, a comment, or a string literal.
const TEXT_KINDS: [&str; 3] = ["text", "comment", "doc"];

impl View<'_> {
    /// Folds the heads that print again below and trims the context of the text statements.
    pub(crate) fn no_repeats(&mut self) {
        let folds = &self.folds;
        let statements = self.out.data.steps.iter_mut().flat_map(|step| &mut step.statements);
        statements.for_each(|stmt| {
            if stmt.head_again() > HEAD_AGAIN {
                let folded = folds.get(&stmt.number).map_or_else(Vec::new, |text| crate::review::Review::wrap(text));
                stmt.fold_head(folded);
            }
            if TEXT_KINDS.contains(&stmt.kind()) {
                stmt.blocks
                    .iter_mut()
                    .for_each(|block| block.lines = ReviewStatement::near(std::mem::take(&mut block.lines)));
                stmt.blocks.retain(|block| block.lines.iter().any(|line| *line != ReviewLine::Gap));
            }
        });
    }
}

impl ReviewStatement {
    /// The count of the lines of the head, other than comments and lines shorter than
    /// [`HEAD_LINE_MIN`], that a line of code below the head holds. The lines of a string literal of
    /// the head (the text of a new comment) count too: `\n` parts them.
    #[must_use]
    pub fn head_again(&self) -> usize {
        let codes: Vec<&str> = self
            .blocks
            .iter()
            .flat_map(|block| &block.lines)
            .filter_map(|line| match line {
                ReviewLine::Code { text, .. } => Some(text.trim()),
                _ => None,
            })
            .collect();
        let again = |line: &&str| line.chars().count() >= HEAD_LINE_MIN && codes.iter().any(|code| code.contains(line));
        let head = || self.head.iter().map(|line| line.trim());
        let lines = head().filter(|line| !line.starts_with("//")).filter(again).count();
        // `\\n` in a string literal is a `\` and an `n`, no line break.
        let text = head().collect::<Vec<_>>().join(" ").replace("\\\\", "  ");
        let in_strings = text.split("\\n").map(str::trim).filter(again).count();
        lines.max(in_strings)
    }

    /// The kind word of the statement: the first word of its head after its comments.
    fn kind(&self) -> &str {
        let line = self.head.iter().map(|line| line.trim()).find(|line| !line.starts_with("//"));
        line.and_then(|line| line.split_whitespace().next()).unwrap_or("")
    }

    /// The head with its comments and the folded lines of the statement in place of its text.
    fn fold_head(&mut self, folded: Vec<String>) {
        let comments: Vec<String> = self.head.iter().take_while(|line| line.trim().starts_with("//")).cloned().collect();
        self.head_folded = self.head.len().saturating_sub(comments.len() + folded.len());
        self.head = comments.into_iter().chain(folded).collect();
    }

    /// The lines of a block with each kept line of code that is more than [`TEXT_CONTEXT`]
    /// lines from a different line left out: a run of left out lines becomes one gap.
    fn near(lines: Vec<ReviewLine>) -> Vec<ReviewLine> {
        let kept = |line: &ReviewLine| matches!(line, ReviewLine::Code { side: LineSide::Both, .. } | ReviewLine::Gap);
        let anchors: Vec<usize> = (0..lines.len()).filter(|k| !kept(&lines[*k])).collect();
        let near = |k: usize| anchors.iter().any(|at| at.abs_diff(k) <= TEXT_CONTEXT);
        let marked: Vec<(bool, ReviewLine)> = lines.into_iter().enumerate().map(|(k, line)| (near(k), line)).collect();
        marked.into_iter().fold(Vec::new(), |mut out, (shown, line)| {
            match (shown, out.last()) {
                (true, _) => out.push(line),
                (false, Some(ReviewLine::Gap)) => {}
                (false, _) => out.push(ReviewLine::Gap),
            }
            out
        })
    }
}
