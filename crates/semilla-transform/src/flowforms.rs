//! The control structures of each language, read from the common tree (see
//! [`semilla_syntax::lang`]).
//!
//! The accessors of a Rust node find its parts by their order. Some structures of JavaScript
//! and Python have the same parts in another order, or parts that Rust does not have: the value
//! of `a if b else c` comes before its condition, a loop has an `else`, a `try` has handlers.

use semilla_syntax::lang::{Layout, TRY_STMT};
use semilla_syntax::rs::{
    AstNode, NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken,
    ast::{self, Expr, HasLoopBody},
};

use crate::source::Source;

type Span = (usize, usize);

/// An `if`, or a conditional expression.
pub(crate) struct Choice {
    /// The tokens from the keyword to the end of the condition.
    pub(crate) head: Span,
    /// The keyword, or the `?` of a conditional expression.
    pub(crate) anchor: usize,
    pub(crate) condition: Expr,
    pub(crate) yes: Option<ast::BlockExpr>,
    pub(crate) no: Option<ast::ElseBranch>,
}

/// A `try` statement of JavaScript or Python.
pub(crate) struct Attempt {
    pub(crate) keyword: usize,
    pub(crate) body: ast::BlockExpr,
    pub(crate) handlers: Vec<Handler>,
    /// The `else` block of Python: it runs when the body raises nothing.
    pub(crate) other: Option<ast::BlockExpr>,
    /// The keyword and the block of `finally`.
    pub(crate) last: Option<(usize, ast::BlockExpr)>,
}

/// An `except` or a `catch`.
pub(crate) struct Handler {
    pub(crate) head: Span,
    pub(crate) body: ast::BlockExpr,
    /// True when it takes each exception.
    pub(crate) all: bool,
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
        self.with_no_colon(self.span(block.syntax()).0)
    }

    /// The end of a header that ends before token `end`, with no `:` of Python.
    pub(crate) fn with_no_colon(&self, end: usize) -> usize {
        end - usize::from(self.lang.layout() == Layout::Blocks && end > 0 && self.text_at(end - 1) == ":")
    }

    pub(crate) fn choice(&self, item: &ast::IfExpr) -> Option<Choice> {
        let node = item.syntax();
        let mark = Source::words(node).find(|token| matches!(token.text(), "?" | "if" | "elif"))?;
        let ternary = mark.text() == "?";
        let anchor = self.token(mark);
        // `a if b else c`: the first block is before the keyword.
        let first = node
            .children()
            .find_map(ast::BlockExpr::cast)
            .filter(|block| self.span(block.syntax()).0 < anchor);
        let Some(yes) = first else {
            let condition = item.condition()?;
            let start = if ternary { self.span(condition.syntax()).0 } else { self.span(node).0 };
            return Some(Choice {
                head: (start, self.header_end(condition.syntax())),
                anchor,
                condition,
                yes: item.then_branch(),
                no: item.else_branch(),
            });
        };
        let condition = node.children().filter_map(Expr::cast).nth(1)?;
        Some(Choice {
            head: (anchor, self.span(condition.syntax()).1),
            anchor,
            condition,
            yes: Some(yes),
            no: node.children().filter_map(ast::BlockExpr::cast).nth(1).map(ast::ElseBranch::Block),
        })
    }

    /// The body of a loop, and the block of its `else`: Python runs it when the loop ends with
    /// no `break`.
    pub(crate) fn loop_blocks(&self, item: &impl HasLoopBody) -> (Option<ast::BlockExpr>, Option<ast::BlockExpr>) {
        if !self.lang.is_lowered() {
            return (item.loop_body(), None);
        }
        let mut blocks = item.syntax().children().filter_map(ast::BlockExpr::cast);
        (blocks.next(), blocks.next())
    }

    /// The condition of `do { … } while (condition)`, and the tokens from its `while`.
    pub(crate) fn repeats_while(&self, item: &ast::LoopExpr) -> Option<(Expr, Span)> {
        let keyword = Source::words(item.syntax()).find(|token| token.kind() == SyntaxKind::WHILE_KW)?;
        let condition = item.syntax().children().filter_map(Expr::cast).last()?;
        let end = self.header_end(condition.syntax());
        Some((condition, (self.token(keyword), end)))
    }

    /// For `for (init; test; next)` of JavaScript: true when it has a test. `None` for a loop
    /// over the items of a value.
    pub(crate) fn counted(item: &ast::ForExpr) -> Option<bool> {
        let parts: Vec<_> = item.syntax().children_with_tokens().filter(|part| !part.kind().is_trivia()).collect();
        let last = parts.iter().rposition(|part| part.kind() == SyntaxKind::SEMICOLON)?;
        let test = parts[..last].last().and_then(|part| part.as_node().cloned());
        Some(test.is_some_and(|node| Expr::can_cast(node.kind())))
    }

    /// The parts of a `try` statement. The operator `?` of Rust has the same node and none.
    pub(crate) fn attempt(&self, node: &SyntaxNode) -> Option<Attempt> {
        if !self.lang.is_lowered() || node.kind() != TRY_STMT {
            return None;
        }
        let keyword = |text: &str| Source::words(node).find(|token| token.text() == text).map(|token| self.token(token));
        let blocks: Vec<ast::BlockExpr> = node.children().filter_map(ast::BlockExpr::cast).collect();
        let after = |at: usize| blocks.iter().find(|block| self.span(block.syntax()).0 > at).cloned();
        Some(Attempt {
            keyword: keyword("try")?,
            body: blocks.first()?.clone(),
            handlers: node
                .children()
                .filter_map(ast::MatchArm::cast)
                .filter_map(|arm| self.handler(&arm))
                .collect(),
            other: keyword("else").and_then(after),
            last: keyword("finally").and_then(|at| Some((at, after(at)?))),
        })
    }

    fn handler(&self, arm: &ast::MatchArm) -> Option<Handler> {
        let body = arm.syntax().children().find_map(ast::BlockExpr::cast)?;
        let start = self.span(arm.syntax()).0;
        let head = (start, self.before_block(&body));
        Some(Handler {
            head,
            // A bare `except:` has only its keyword.
            all: self.lang.flow().catches_all || head.1 == start + 1,
            body,
        })
    }

    /// True for an arm that each value fits: `_`, `default`, and a name in a `case` of Python.
    pub(crate) fn fits_all(&self, pattern: &ast::Pat) -> bool {
        match pattern {
            ast::Pat::WildcardPat(_) => true,
            ast::Pat::IdentPat(name) => self.lang.flow().binds_all && name.pat().is_none(),
            _ => false,
        }
    }

    /// The word and the start of each part of a structure after its first body (`else`,
    /// `finally`), in order. An `elif` is a structure of its own in the place of an `else`.
    pub(crate) fn sections(&self, node: &SyntaxNode) -> Vec<(&'static str, usize)> {
        let ternary = Source::words(node).any(|token| token.text() == "?");
        node.children_with_tokens()
            .filter_map(|part| {
                let word = match (part.kind(), part.as_token().map(SyntaxToken::text)) {
                    (_, Some("else")) => "else",
                    (_, Some("finally")) => "finally",
                    (SyntaxKind::COLON, _) if ternary => "else",
                    (SyntaxKind::IF_EXPR, _) if part.as_node()?.first_token()?.text() == "elif" => "else",
                    _ => return None,
                };
                Some((word, self.tok_range(&part).0))
            })
            .collect()
    }

    /// The value of a declaration or a statement of a module or a class body that has code to
    /// run (`const run = () => …`, `app.get(…, () => …)`, `if (…) …`). Rust has such code only
    /// in functions.
    pub(crate) fn module_code(&self, node: &SyntaxNode) -> Option<Expr> {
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
            return None;
        }
        let value = node.children().filter_map(Expr::cast).last()?;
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
        value.syntax().descendants().any(runs).then_some(value)
    }
}
