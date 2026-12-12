//! Source syntax shared by the checked overlay and the deferred method view.

use super::{Method, Span};
use semilla_syntax::rs::{
    AstNode, SyntaxKind, SyntaxNode,
    ast::{self, Expr},
};

impl Method<'_> {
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
        Some(vec![(start, open.1), (close.0, end)])
    }

    pub(super) fn logical(item: &ast::BinExpr) -> Option<bool> {
        match item.op_token()?.text() {
            "&&" => Some(true),
            "||" => Some(false),
            _ => None,
        }
    }

    /// A closure, async block or nested item defines another execution
    /// context. Its exits must never lead to this method's exit.
    pub(super) fn inputs(node: &SyntaxNode, include: bool) -> Vec<Expr> {
        let expr = Expr::cast(node.clone());
        if ast::Item::can_cast(node.kind())
            || matches!(expr, Some(Expr::ClosureExpr(_)))
            || matches!(&expr, Some(Expr::BlockExpr(block)) if block.async_token().is_some())
        {
            return Vec::new();
        }
        if include && let Some(input) = expr {
            let control = match &input {
                Expr::BinExpr(item) => Self::logical(item).is_some(),
                Expr::IfExpr(_)
                | Expr::MatchExpr(_)
                | Expr::TryExpr(_)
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
