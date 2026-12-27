//! The control structures of each language, read from the common tree (see
//! [`semilla_syntax::lang`]).
//!
//! The accessors of a Rust node find its parts by their order. Some structures of JavaScript
//! and Python have the same parts in another order, or parts that Rust does not have: the value
//! of `a if b else c` comes before its condition, a loop has an `else`, a `try` has handlers.

use semilla_syntax::lang::{Layout, TRY_STMT};
use semilla_syntax::rs::{
    AstNode, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken,
    ast::{self, Expr},
};

use crate::source::Source;

type Span = (usize, usize);

/// The header of an `if`, or of a conditional expression.
pub(crate) struct Choice {
    /// The tokens from the keyword to the end of the condition.
    pub(crate) head: Span,
    /// The keyword, or the `?` of a conditional expression.
    pub(crate) anchor: usize,
}

/// How the right operand of a logical operator depends on the left one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Logic {
    /// `&&`, `and`: it runs when the left one is true.
    And,
    /// `||`, `or`: it runs when the left one is false.
    Or,
    /// `??`: it runs when the left one is `null` or `undefined`.
    Default,
}

impl Logic {
    /// The operator of a logical expression.
    pub(crate) fn of(item: &ast::BinExpr) -> Option<(Logic, SyntaxToken)> {
        let tokens = item.syntax().children_with_tokens().filter_map(NodeOrToken::into_token);
        tokens.into_iter().find_map(|token| {
            let logic = match token.text() {
                "&&" | "and" => Logic::And,
                "||" | "or" => Logic::Or,
                "??" => Logic::Default,
                _ => return None,
            };
            Some((logic, token))
        })
    }

    /// The value of the left operand for which the right one runs.
    pub(crate) fn state(self) -> &'static str {
        match self {
            Logic::And => "true",
            Logic::Or => "false",
            Logic::Default => "null",
        }
    }
}

impl Source {
    fn span(&self, node: &SyntaxNode) -> Span {
        self.tok_range(&node.clone().into())
    }

    fn token(&self, token: SyntaxToken) -> usize {
        self.tok_range(&token.into()).0
    }

    fn text_at(&self, at: usize) -> &str {
        self.tokens.toks.get(at).map_or("", |tok| tok.text.as_str())
    }

    /// The token children of a node.
    fn words(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
        node.children_with_tokens().filter_map(NodeOrToken::into_token)
    }

    /// The token that names a function in a graph: its keyword. A method of JavaScript has no
    /// keyword, so it has its name.
    pub(crate) fn fn_anchor(&self, function: &ast::Fn) -> Option<usize> {
        let name = || function.syntax().children().find(|node| node.kind() == SyntaxKind::NAME);
        function.fn_token().map(|token| self.token(token)).or_else(|| Some(self.span(&name()?).0))
    }

    /// The end of a header that ends with the expression `value`: after the `)` of
    /// `if (value)` and the `?` of `value ? a : b` in JavaScript.
    pub(crate) fn header_end(&self, value: &SyntaxNode) -> usize {
        let end = self.span(value).1;
        end + usize::from(self.lang.flow().brackets && matches!(self.text_at(end), ")" | "?"))
    }

    /// The end of the header before a block, with no `:` of Python.
    pub(crate) fn before_block(&self, block: &ast::BlockExpr) -> usize {
        self.before_body(block.syntax())
    }

    fn before_body(&self, body: &SyntaxNode) -> usize {
        let end = self.span(body).0;
        end - usize::from(self.lang.layout() == Layout::Blocks && end > 0 && self.text_at(end - 1) == ":")
    }

    /// The header of a loop or of a switch in a language other than Rust: from its keyword to its
    /// body. A loop of Go has the word `for` for each kind of loop.
    pub(crate) fn headed(&self, node: &SyntaxNode) -> Option<Span> {
        let keyword = Source::words(node).find(|token| token.text() != "async")?;
        let body = node
            .children()
            .find(|part| matches!(part.kind(), SyntaxKind::BLOCK_EXPR | SyntaxKind::MATCH_ARM_LIST))?;
        Some((self.token(keyword), self.before_body(&body)))
    }

    /// The end of the head of an arm of a switch, before its last `:` or its `->`.
    pub(crate) fn arm_end(&self, arm: &ast::MatchArm) -> Option<usize> {
        let marks = Source::words(arm.syntax()).filter(|token| matches!(token.text(), ":" | "->"));
        marks.last().map(|token| self.token(token))
    }

    /// The header of an `if`: the value of `a if b else c` comes before its condition.
    pub(crate) fn choice(&self, item: &ast::IfExpr) -> Option<Choice> {
        let node = item.syntax();
        let is_directive = |token: &SyntaxToken| token.text().starts_with('#');
        let mark = Source::words(node).find(|token| matches!(token.text(), "?" | "if" | "elif") || is_directive(token))?;
        let (ternary, directive) = (mark.text() == "?", is_directive(&mark));
        let anchor = self.token(mark);
        if directive {
            // The line of an `#if` of C ends with a mark.
            let end = (anchor..self.tokens.toks.len()).find(|at| self.tokens.is_mark(*at))?;
            return Some(Choice { head: (anchor, end), anchor });
        }
        // `a if b else c`: the first block is before the keyword.
        let first = node
            .children()
            .find_map(ast::BlockExpr::cast)
            .filter(|block| self.span(block.syntax()).0 < anchor);
        if first.is_none() {
            let condition = item.condition()?;
            let start = if ternary { self.span(condition.syntax()).0 } else { self.span(node).0 };
            let head = (start, self.header_end(condition.syntax()));
            return Some(Choice { head, anchor });
        }
        let condition = node.children().filter_map(Expr::cast).nth(1)?;
        let head = (anchor, self.span(condition.syntax()).1);
        Some(Choice { head, anchor })
    }

    /// The tokens of the `while (condition)` after the body of a `do`.
    pub(crate) fn repeats_while(&self, item: &ast::LoopExpr) -> Option<Span> {
        let keyword = Source::words(item.syntax()).find(|token| token.kind() == SyntaxKind::WHILE_KW)?;
        let condition = item.syntax().children().filter_map(Expr::cast).last()?;
        Some((self.token(keyword), self.header_end(condition.syntax())))
    }

    /// The keyword of a `try` statement. The operator `?` of Rust has the same node and none.
    pub(crate) fn attempt(&self, node: &SyntaxNode) -> Option<usize> {
        if !self.lang.is_lowered() || node.kind() != TRY_STMT {
            return None;
        }
        Source::words(node).find(|token| token.text() == "try").map(|token| self.token(token))
    }

    /// The word and the start of each part of a structure after its first body (`else`,
    /// `finally`), in order. An `elif` is a structure of its own in the place of an `else`.
    pub(crate) fn sections(&self, node: &SyntaxNode) -> Vec<(&'static str, usize)> {
        let ternary = Source::words(node).any(|token| token.text() == "?");
        node.children_with_tokens()
            .filter_map(|part| {
                let word = match (part.kind(), part.as_token().map(SyntaxToken::text)) {
                    (_, Some("else" | "#else")) => "else",
                    (_, Some("finally")) => "finally",
                    (SyntaxKind::COLON, _) if ternary => "else",
                    (SyntaxKind::IF_EXPR, _) if part.as_node()?.first_token()?.text().trim_start_matches('#').starts_with("elif") => "else",
                    _ => return None,
                };
                Some((word, self.tok_range(&part).0))
            })
            .collect()
    }

    /// True for a declaration or a statement of a module or a class body that has code to run
    /// (`const run = () => …`, `app.get(…, () => …)`, `if (…) …`). Rust has such code only in
    /// functions.
    pub(crate) fn is_module_code(&self, node: &SyntaxNode) -> bool {
        let own = matches!(
            node.kind(),
            SyntaxKind::CONST | SyntaxKind::STATIC | SyntaxKind::LET_STMT | SyntaxKind::RECORD_FIELD | SyntaxKind::EXPR_STMT
        );
        let inside = node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                SyntaxKind::SOURCE_FILE | SyntaxKind::ITEM_LIST | SyntaxKind::ASSOC_ITEM_LIST
            )
        });
        if !self.lang.is_lowered() || !own || !inside {
            return false;
        }
        let runs = |node: SyntaxNode| {
            matches!(
                node.kind(),
                SyntaxKind::CLOSURE_EXPR
                    | SyntaxKind::IF_EXPR
                    | SyntaxKind::MATCH_EXPR
                    | SyntaxKind::FOR_EXPR
                    | SyntaxKind::WHILE_EXPR
                    | SyntaxKind::LOOP_EXPR
                    | SyntaxKind::TRY_EXPR
            ) || ast::BinExpr::cast(node).is_some_and(|item| Logic::of(&item).is_some())
        };
        let value = node.children().filter_map(Expr::cast).last();
        value.is_some_and(|value| value.syntax().descendants().any(runs))
    }
}
