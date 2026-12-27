//! Source syntax shared by the checked overlay and the deferred method view.

use super::{Method, Point, Span};
use semilla_core::methodflow::NodeLabel;
use semilla_syntax::lang::{Lang, OTHER_EXPR, marks};
use semilla_syntax::rs::{
    AstNode, SyntaxKind, SyntaxNode,
    ast::{self, Expr, HasLoopBody},
};

use crate::flowforms::Logic;

impl Method<'_> {
    /// Keep a compact caption for pairing. Once paired, show the original
    /// source between tokens and record edit offsets in that same text.
    /// Embedded branches retain their own nodes and a placeholder here.
    pub(super) fn highlight(&self, point: &Point, label: &mut NodeLabel) {
        let tokens = &self.src.tokens;
        let Some(&(lo, _)) = point.spans.first() else { return };
        let start = tokens.toks[lo].start;
        let line = tokens.text[..start].rsplit('\n').next().unwrap_or_default();
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut text = String::new();
        if label.text.starts_with("… ") {
            text.push_str("… ");
        }
        let mut previous = start;
        let ids = point
            .spans
            .iter()
            .enumerate()
            .flat_map(|(i, &(lo, hi))| (lo..hi).map(move |id| (id, i > 0 && id == lo)));
        ids.for_each(|(id, masked)| {
            let token = &tokens.toks[id];
            if tokens.is_mark(id) {
                return;
            }
            let gap = marks::strip(&tokens.text[previous..token.start]);
            if masked {
                text.push_str(" … ");
            } else if let Some((_, tail)) = gap.rsplit_once('\n') {
                text.push('\n');
                let spaces = &tail[..tail.len() - tail.trim_start().len()];
                text.push_str(spaces.strip_prefix(indent).unwrap_or(spaces));
            } else if !gap.is_empty() {
                text.push(' ');
            }
            let from = text.len();
            text.push_str(&token.text);
            if !self.owners((id, id + 1)).is_empty() {
                label.edits.push((from, text.len()));
            }
            previous = token.end;
        });
        if label.text.ends_with(" …") {
            text.push_str(" …");
        }
        label.text = text;
    }

    pub(super) fn sections(&self, (start, end): Span, inputs: &[Expr]) -> Vec<Span> {
        let mut at = start;
        inputs
            .iter()
            .map(|expr| self.span(expr.syntax()))
            .chain(std::iter::once((end, end)))
            .map(|(lo, hi)| {
                let range = (at, lo);
                at = hi;
                range
            })
            .collect()
    }

    pub(super) fn caption(&self, sections: &[Span]) -> String {
        sections
            .iter()
            .map(|&range| self.src.flow_label(range))
            .collect::<Vec<_>>()
            .join(" … ")
            .trim()
            .to_string()
    }

    pub(super) fn block_header(&self, body: &ast::BlockExpr) -> Option<Vec<Span>> {
        let standalone = body
            .syntax()
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), SyntaxKind::EXPR_STMT | SyntaxKind::STMT_LIST));
        let list = body.stmt_list()?;
        let (start, end) = self.span(body.syntax());
        let (Some(left), Some(right)) = (list.l_curly_token(), list.r_curly_token()) else {
            return None;
        };
        let open = self.src.tok_range(&left.into());
        if !standalone && start == open.0 {
            return None;
        }
        let close = self.src.tok_range(&right.into());
        if self.src.tokens.is_mark(open.0) {
            return Some(vec![(start, self.src.with_no_colon(open.0))]);
        }
        Some(vec![(start, open.1), (close.0, end)])
    }

    pub(super) fn logical(item: &ast::BinExpr) -> Option<bool> {
        match Logic::of(item)?.0 {
            Logic::And => Some(true),
            Logic::Or => Some(false),
            Logic::Default => None,
        }
    }

    /// True for `a ?? b`.
    pub(super) fn defaults(item: &ast::BinExpr) -> bool {
        Logic::of(item).is_some_and(|(logic, _)| logic == Logic::Default)
    }

    /// The tokens of a pattern, with the keyword of a `case` left out.
    pub(super) fn pattern_span(&self, pattern: &ast::Pat) -> Span {
        self.span(pattern.syntax())
    }

    /// The tokens of a statement. The `;` of a declaration is optional in JavaScript, so its
    /// label leaves the `;` out.
    pub(super) fn statement_span(&self, node: &SyntaxNode) -> Span {
        let (start, end) = self.span(node);
        let ends = self.src.lang != Lang::Rust && start + 1 < end && self.src.tokens.toks[end - 1].text == ";";
        (start, end - usize::from(ends))
    }

    /// The branches in the header of a loop: in its value or its condition, or in one of the
    /// three parts of a `for` of JavaScript.
    pub(super) fn loop_inputs(item: &impl HasLoopBody, test: Option<&Expr>) -> Vec<Expr> {
        if let Some(test) = test {
            return Self::inputs(test.syntax(), true);
        }
        let header = item.syntax().children().take_while(|child| child.kind() != SyntaxKind::BLOCK_EXPR);
        header.flat_map(|child| Self::inputs(&child, true)).collect()
    }

    /// A closure, async block or nested item defines another execution
    /// context. Its exits must never lead to this method's exit.
    pub(super) fn inputs(node: &SyntaxNode, include: bool) -> Vec<Expr> {
        let expr = Expr::cast(node.clone());
        if ast::Item::can_cast(node.kind())
            || matches!(expr, Some(Expr::ClosureExpr(_)))
            || matches!(&expr, Some(Expr::BlockExpr(block)) if block.async_token().is_some())
            // The parts of a comprehension run for each item.
            || (node.kind() == OTHER_EXPR && node.children_with_tokens().any(|child| child.kind() == SyntaxKind::FOR_KW))
        {
            return Vec::new();
        }
        if include && let Some(input) = expr {
            let control = match &input {
                Expr::BinExpr(item) => Logic::of(item).is_some(),
                Expr::IfExpr(_)
                | Expr::MatchExpr(_)
                | Expr::TryExpr(_)
                | Expr::YeetExpr(_)
                | Expr::LoopExpr(_)
                | Expr::WhileExpr(_)
                | Expr::ForExpr(_)
                | Expr::ReturnExpr(_)
                | Expr::BreakExpr(_)
                | Expr::ContinueExpr(_)
                | Expr::BlockExpr(_) => true,
                _ => false,
            };
            if control {
                return vec![input];
            }
        }
        node.children().flat_map(|child| Self::inputs(&child, true)).collect()
    }
}
