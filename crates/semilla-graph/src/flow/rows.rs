//! The code that stays in one row, because it is short after the change of its signs.

use semilla_syntax::rs::{SyntaxElement, SyntaxKind, SyntaxNode, TextRange};

use super::marks::Marks;
use super::signs::Signs;
use super::source::{NodeExt as _, Part, ROW, Step};
use super::tokens::Tokens;

/// The width of the text that shows.
struct Widths<'a> {
    tokens: &'a Tokens,
    /// For each token, the width of the text before it.
    before: Vec<usize>,
    /// For each token, the width of the space directly before it.
    spaces: Vec<usize>,
}

impl<'a> Widths<'a> {
    fn new(tokens: &'a Tokens, marks: &Marks) -> Widths<'a> {
        let is_hidden = |at: usize| marks.is_hidden(tokens.all()[at].range);
        let space = |at: usize| {
            let after = at
                .checked_sub(1)
                .filter(|before| !tokens.joins_next(*before) && !is_hidden(*before) && !is_hidden(at));
            usize::from(after.is_some())
        };
        let spaces: Vec<usize> = (0..tokens.all().len()).map(space).collect();
        let widths = spaces.iter().enumerate().map(|(at, space)| {
            if is_hidden(at) {
                0
            } else {
                usize::from(tokens.all()[at].range.len()) + space
            }
        });
        let before = widths.chain([0]).scan(0, |sum, width| {
            let before = *sum;
            *sum += width;
            Some(before)
        });
        Widths {
            tokens,
            before: before.collect(),
            spaces,
        }
    }

    /// The characters of a part that show.
    fn of(&self, range: TextRange) -> usize {
        let numbers = self.tokens.within(range);
        let space = self.spaces.get(numbers.start).filter(|_| !numbers.is_empty());
        self.before[numbers.end] - self.before[numbers.start] - space.copied().unwrap_or_default()
    }
}

impl Signs<'_> {
    /// Short code goes in one row, and each part of a long condition goes in one row.
    pub(super) fn short_rows(&mut self, tokens: &Tokens) {
        let widths = Widths::new(tokens, &self.marks);
        let root = self.code.root.clone();
        root.walk(|node| self.short_row(node, &widths));
    }

    fn short_row(&mut self, node: &SyntaxNode, widths: &Widths) -> Step {
        let range = node.text_range();
        if Self::can_be_row(node.kind()) && widths.of(range) <= ROW.into() && Self::has_no_rows(node) {
            self.marks.keep_row(range);
            return Step::Skip;
        }
        if node.is_condition() {
            let parts: Vec<SyntaxElement> = node.solid().collect();
            if let [left, operator, right] = parts.as_slice() {
                self.condition_row(left.text_range(), left, widths);
                self.condition_row(operator.text_range(), right, widths);
            }
        }
        Step::Enter
    }

    /// Keeps an operand of a condition in one row, from the operator before it.
    fn condition_row(&mut self, first: TextRange, operand: &SyntaxElement, widths: &Widths) {
        let fits = |node: &&SyntaxNode| {
            // A condition in the operand has rows for its own parts.
            !node.is_condition() && Self::has_no_rows(node) && widths.of(node.text_range()) * 2 <= usize::from(ROW) * 3
        };
        if let Some(node) = operand.as_node().filter(fits) {
            self.marks.keep_row(Part::new(first.start(), node.text_range().end()));
        }
    }

    /// True for code with nothing that has rows of its own.
    fn has_no_rows(node: &SyntaxNode) -> bool {
        !node.descendants_with_tokens().any(|part| {
            matches!(
                part.kind(),
                SyntaxKind::BLOCK_EXPR | SyntaxKind::MATCH_EXPR | SyntaxKind::CLOSURE_EXPR | SyntaxKind::COMMENT | SyntaxKind::RECORD_EXPR
            )
        })
    }

    fn can_be_row(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::CALL_EXPR
                | SyntaxKind::METHOD_CALL_EXPR
                | SyntaxKind::PATH_EXPR
                | SyntaxKind::PATH_TYPE
                | SyntaxKind::BIN_EXPR
                | SyntaxKind::PREFIX_EXPR
                | SyntaxKind::TRY_EXPR
                | SyntaxKind::REF_EXPR
                | SyntaxKind::PAREN_EXPR
                | SyntaxKind::TUPLE_EXPR
                | SyntaxKind::MACRO_EXPR
                | SyntaxKind::TUPLE_STRUCT_PAT
                | SyntaxKind::LET_EXPR
                | SyntaxKind::FIELD_EXPR
                | SyntaxKind::INDEX_EXPR
                | SyntaxKind::LET_STMT
                | SyntaxKind::EXPR_STMT
                | SyntaxKind::RETURN_EXPR
                | SyntaxKind::ARRAY_EXPR
                | SyntaxKind::CAST_EXPR
                | SyntaxKind::RANGE_EXPR
        )
    }
}
