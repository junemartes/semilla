//! One file: its text, its syntax tree, and its facts.

use std::collections::HashSet;

use semilla_syntax::rs::ast::HasArgList as _;
use semilla_syntax::rs::{AstNode as _, Edition, SyntaxKind, SyntaxNode, ast};

use super::facts::FlowFacts;
use super::source::{LineText, NodeExt as _, Source};

pub(super) struct Code<'a> {
    pub(super) source: Source<'a>,
    pub(super) root: SyntaxNode,
    pub(super) facts: &'a FlowFacts<'a>,
    /// The calls that only borrow, copy, or convert a value: they do not show.
    quiet: HashSet<SyntaxNode>,
}

impl<'a> Code<'a> {
    pub(super) fn new(text: &'a LineText<'a>, facts: &'a FlowFacts<'a>) -> Code<'a> {
        let source = Source::new(text);
        let root = ast::SourceFile::parse(text.text(), Edition::Edition2021).syntax_node();
        let quiet = root
            .descendants()
            .filter_map(ast::MethodCallExpr::cast)
            .filter(|call| Self::keeps_value(call, &source, facts))
            .map(|call| call.syntax().clone())
            .collect();
        Code { source, root, facts, quiet }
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

    /// The body of a loop or of a function: the last block. A block before it is a part of the
    /// head.
    pub(super) fn body(node: &SyntaxNode) -> Option<SyntaxNode> {
        node.last_child().filter(|body| body.kind() == SyntaxKind::BLOCK_EXPR)
    }

    /// True for a `match` with its cases on their own lines.
    pub(super) fn has_open_cases(&self, node: &SyntaxNode) -> bool {
        let arms = node.kid(SyntaxKind::MATCH_ARM_LIST);
        arms.is_some_and(|arms| !self.source.one_line(&arms))
    }

    /// True for a block whose content has lines of its own.
    pub(super) fn is_open(&self, block: &SyntaxNode) -> bool {
        let (first, last) = self.source.lines(block.text_range());
        let content = block.kid(SyntaxKind::STMT_LIST).unwrap_or_else(|| block.clone());
        let own_lines = |kid: SyntaxNode| {
            let (from, to) = self.source.lines(kid.text_range());
            from > first && to < last
        };
        block.kind() == SyntaxKind::BLOCK_EXPR && last - first > 1 && content.children().all(own_lines)
    }
}
