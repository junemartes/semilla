//! One file: its text, its syntax tree, and its facts.

use std::collections::HashSet;

use semilla_syntax::lang::{Lang, Reading, TRY_STMT};
use semilla_syntax::rs::ast::HasArgList as _;
use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, ast};

use super::facts::FlowFacts;
use super::source::{LineText, NodeExt as _, Source};
use crate::tree::FileTree;

pub(super) struct Code<'a> {
    pub(super) source: Source<'a>,
    pub(super) root: SyntaxNode,
    pub(super) lang: Lang,
    pub(super) facts: &'a FlowFacts<'a>,
    /// The calls that only borrow, copy, or convert a value: they do not show.
    quiet: HashSet<SyntaxNode>,
}

impl<'a> Code<'a> {
    pub(super) fn new(text: &'a LineText<'a>, tree: &'a FileTree, facts: &'a FlowFacts<'a>) -> Code<'a> {
        let (source, root, lang) = (Source::new(text, tree), tree.root.clone(), tree.lang);
        let quiet = (lang.reading() == Reading::Signs).then_some(&root);
        let quiet = quiet
            .into_iter()
            .flat_map(SyntaxNode::descendants)
            .filter_map(ast::MethodCallExpr::cast)
            .filter(|call| Self::keeps_value(call, &source, facts))
            .map(|call| call.syntax().clone())
            .collect();
        Code {
            source,
            root,
            lang,
            facts,
            quiet,
        }
    }

    fn keeps_value(call: &ast::MethodCallExpr, source: &Source, facts: &FlowFacts) -> bool {
        let node = call.syntax();
        let plain = call.arg_list().is_none_or(|list| list.args().next().is_none()) && !node.has(SyntaxKind::COMMENT);
        let parts = node.first_child().zip(call.name_ref()).filter(|_| plain);
        parts.is_some_and(|(value, name)| {
            let name = name.syntax().text_range();
            facts.keeps_value(
                source.text(name),
                source.column(name.start()),
                source.bytes(value.text_range()),
                source.bytes(node.text_range()),
            )
        })
    }

    pub(super) fn is_quiet(&self, call: &SyntaxNode) -> bool {
        self.quiet.contains(call)
    }

    /// The line and the byte column of a node.
    pub(super) fn place(&self, node: &SyntaxNode) -> (u32, u32) {
        self.source.column(node.text_range().start())
    }

    /// The bytes of a node in the file.
    pub(super) fn bytes(&self, node: &SyntaxNode) -> (u32, u32) {
        self.source.bytes(node.text_range())
    }

    /// The closure of `let name = |args| body`.
    pub(super) fn named_closure(node: &SyntaxNode) -> Option<ast::ClosureExpr> {
        let binding = ast::LetStmt::cast(node.clone())?;
        match (binding.pat()?, binding.initializer()?) {
            (ast::Pat::IdentPat(_), ast::Expr::ClosureExpr(closure)) => Some(closure),
            _ => None,
        }
    }

    /// The `if` and each `else if` after it.
    pub(super) fn branches(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
        std::iter::successors(Some(node.clone()), |branch| match Self::other(branch)? {
            ast::ElseBranch::IfExpr(other) => Some(other.syntax().clone()),
            ast::ElseBranch::Block(_) => None,
        })
    }

    fn other(branch: &SyntaxNode) -> Option<ast::ElseBranch> {
        ast::IfExpr::cast(branch.clone())?.else_branch()
    }

    /// The block after the condition of one `if`. The condition can have a block too.
    pub(super) fn then(branch: &SyntaxNode) -> Option<SyntaxNode> {
        let then = ast::IfExpr::cast(branch.clone())?.then_branch()?;
        Some(then.syntax().clone())
    }

    /// The block after the last `else` of one `if`.
    pub(super) fn otherwise(branch: &SyntaxNode) -> Option<SyntaxNode> {
        match Self::other(branch)? {
            ast::ElseBranch::Block(other) => Some(other.syntax().clone()),
            ast::ElseBranch::IfExpr(_) => None,
        }
    }

    /// The body of a loop or of a function: the last block before an `else`. A block before it is a
    /// part of the head. Only the loop with its condition at the end has a part after its body.
    pub(super) fn body(node: &SyntaxNode) -> Option<SyntaxNode> {
        if node.kind() == SyntaxKind::LOOP_EXPR {
            return node.kid(SyntaxKind::BLOCK_EXPR);
        }
        let parts = node.children_with_tokens().take_while(|part| part.kind() != SyntaxKind::ELSE_KW);
        let last = parts.filter_map(SyntaxElement::into_node).last();
        last.filter(|body| body.kind() == SyntaxKind::BLOCK_EXPR)
    }

    /// The body of a closure. A closure can have other expressions before it: the captures of C++.
    pub(super) fn closure_body(closure: &ast::ClosureExpr) -> Option<SyntaxNode> {
        closure.syntax().last_child().filter(|body| ast::Expr::can_cast(body.kind()))
    }

    /// True for a statement that is a block with a head, and that is no decision and no loop: `try`
    /// with its handlers, `with`, or `synchronized`. In Rust, the kinds are the operator `?` and a
    /// plain block.
    pub(super) fn is_scope(node: &SyntaxNode) -> bool {
        let words = match node.kind() {
            SyntaxKind::BLOCK_EXPR => [SyntaxKind::DO_KW, SyntaxKind::BUILTIN_KW],
            kind if kind == TRY_STMT => [SyntaxKind::TRY_KW; 2],
            _ => return false,
        };
        words.into_iter().any(|word| node.has(word))
    }

    /// The blocks and the handlers of a scope. The block of `with` can be the scope itself.
    pub(super) fn scope_parts(node: &SyntaxNode) -> Vec<SyntaxNode> {
        let is_part = |part: &SyntaxNode| matches!(part.kind(), SyntaxKind::BLOCK_EXPR | SyntaxKind::MATCH_ARM);
        let own = node.has(SyntaxKind::STMT_LIST).then(|| node.clone());
        own.into_iter().chain(node.children().filter(is_part)).collect()
    }

    /// True for a `match` with its cases on their own lines.
    pub(super) fn has_open_cases(&self, node: &SyntaxNode) -> bool {
        let arms = node.kid(SyntaxKind::MATCH_ARM_LIST);
        arms.is_some_and(|arms| !self.source.one_line(&arms))
    }

    /// True for a block whose content has lines of its own.
    pub(super) fn is_open(&self, block: &SyntaxNode) -> bool {
        let content = block.kid(SyntaxKind::STMT_LIST).unwrap_or_else(|| block.clone());
        let [open, close] = block.braces();
        let before = content.first_token().filter(|_| open.is_empty()).and_then(|first| Self::before(&first));
        let first = self.source.spot(before.map_or(open.start(), |before| before.text_range().start())).line;
        let last = self.source.is_brace(close).then(|| self.source.spot(close.start()).line);
        let own_lines = |kid: SyntaxNode| {
            let (from, to) = self.source.lines(kid.text_range());
            from > first && last.is_none_or(|last| to < last)
        };
        let has_rows = last.map_or_else(|| content.first_child().is_some(), |last| last - first > 1);
        block.kind() == SyntaxKind::BLOCK_EXPR && has_rows && content.children().all(own_lines)
    }

    /// The token before a token that is not white space and not a comment.
    fn before(token: &SyntaxToken) -> Option<SyntaxToken> {
        std::iter::successors(token.prev_token(), SyntaxToken::prev_token).find(|token| !token.kind().is_trivia())
    }
}
