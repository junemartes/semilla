//! One file: its text, its syntax tree, and its facts.

use std::collections::HashSet;

use semilla_syntax::rs::ast::HasArgList as _;
use semilla_syntax::rs::{AstNode as _, Edition, SyntaxKind, SyntaxNode, ast};

use super::FlowInput;
use super::facts::FlowFacts;
use super::source::{NodeExt as _, Source};

pub(super) struct Code<'a> {
    pub(super) source: Source<'a>,
    pub(super) root: SyntaxNode,
    pub(super) facts: &'a FlowFacts<'a>,
    /// The calls that only borrow, copy, or convert a value: they do not show.
    quiet: HashSet<SyntaxNode>,
}

impl<'a> Code<'a> {
    pub(super) fn new(input: &'a FlowInput<'a>) -> Code<'a> {
        let source = Source::new(input.text);
        let root = ast::SourceFile::parse(input.text, Edition::Edition2021).syntax_node();
        let quiet = root
            .descendants()
            .filter_map(ast::MethodCallExpr::cast)
            .filter(|call| Self::keeps_value(call, &source, &input.facts))
            .map(|call| call.syntax().clone())
            .collect();
        Code {
            source,
            root,
            facts: &input.facts,
            quiet,
        }
    }

    fn keeps_value(call: &ast::MethodCallExpr, source: &Source, facts: &FlowFacts) -> bool {
        let node = call.syntax();
        let plain = call.arg_list().is_none_or(|list| list.args().next().is_none()) && !node.has(SyntaxKind::COMMENT);
        let parts = node.first_child().zip(call.name_ref()).filter(|_| plain);
        parts.is_some_and(|(value, name)| facts.keeps_value(source.text(name.syntax().text_range()), value.text_range(), node.text_range()))
    }

    pub(super) fn is_quiet(&self, call: &SyntaxNode) -> bool {
        self.quiet.contains(call)
    }

    /// The line and the byte column of a node.
    pub(super) fn place(&self, node: &SyntaxNode) -> (u32, u32) {
        self.source.column(node.text_range().start())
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
        std::iter::successors(Some(node.clone()), |branch| {
            let last = branch.kid(SyntaxKind::IF_EXPR)?;
            branch.has(SyntaxKind::ELSE_KW).then_some(last)
        })
    }

    /// The blocks of one `if`, in the order of the text.
    pub(super) fn blocks(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
        node.children().filter(|kid| kid.kind() == SyntaxKind::BLOCK_EXPR)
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
