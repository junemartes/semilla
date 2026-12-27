//! The code that says only who owns a value, or that has no effect on the behavior. The compiler
//! checks it, and the flow does not need it.

use std::iter;

use semilla_syntax::rs::{AstNode as _, Direction, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, ast};

use super::code::Code;
use super::marks::Mark;
use super::signs::Signs;
use super::source::{NodeExt, Placed};

/// The built-in attributes of the Rust reference for diagnostics and for the code generation. They
/// have no definition that the facts could have.
const NO_EFFECT: [&str; 9] = ["allow", "expect", "warn", "deny", "forbid", "must_use", "inline", "cold", "track_caller"];

impl Signs<'_> {
    pub(super) fn quiet_code(&mut self, nodes: &[SyntaxNode]) {
        for node in nodes {
            self.quiet_node(node);
        }
        nodes
            .iter()
            .filter_map(|node| ast::RecordExprField::cast(node.clone()))
            .for_each(|field| self.same_field(&field));
    }

    fn quiet_node(&mut self, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::METHOD_CALL_EXPR if self.code.is_quiet(node) => self.quiet_call(node),
            SyntaxKind::REF_EXPR | SyntaxKind::REF_PAT if !node.has(SyntaxKind::RAW_KW) && !Self::is_unsafe(node) => {
                self.quiet(node.place_of(SyntaxKind::AMP));
            }
            SyntaxKind::PREFIX_EXPR if !Self::is_unsafe(node) => self.quiet(node.place_of(SyntaxKind::STAR)),
            SyntaxKind::TOKEN_TREE if !Self::is_unsafe(node) => self.quiet_arguments(node),
            // A tap on a name shows its full path.
            SyntaxKind::USE if node.ancestors().any(|scope| scope.kind() == SyntaxKind::FN) => self.quiet_tokens(node),
            SyntaxKind::ATTR if Self::has_no_effect(node) => self.quiet_tokens(node),
            SyntaxKind::MACRO_EXPR if self.code.facts.is_text(self.code.bytes(node)) => self.text_macro(node),
            SyntaxKind::LET_ELSE if self.code.source.one_line(node) => {
                self.quiet(node.place_of(SyntaxKind::ELSE_KW));
                self.quiet(node.kid(SyntaxKind::BLOCK_EXPR).iter().flat_map(NodeExt::braces));
            }
            SyntaxKind::IF_EXPR if self.code.source.one_line(node) => self.short_decision(node),
            _ => {}
        }
    }

    fn quiet(&mut self, parts: impl IntoIterator<Item = impl Placed>) {
        self.marks.set(parts, &Mark::Quiet);
    }

    /// The call after its value: the dot, the name, the types, and the brackets.
    fn quiet_call(&mut self, node: &SyntaxNode) {
        let dot = ast::MethodCallExpr::cast(node.clone()).and_then(|call| call.dot_token());
        let end = node.text_range().end();
        let after = iter::successors(dot, SyntaxToken::next_token).take_while(|token| token.text_range().end() <= end);
        self.quiet(after.filter(|token| token.kind() != SyntaxKind::WHITESPACE));
    }

    fn quiet_tokens(&mut self, node: &SyntaxNode) {
        self.quiet(node.tokens().filter(|token| token.kind() != SyntaxKind::COMMENT));
    }

    /// A pointer in `unsafe` code is not a reference.
    fn is_unsafe(node: &SyntaxNode) -> bool {
        node.ancestors()
            .any(|scope| matches!(scope.kind(), SyntaxKind::FN | SyntaxKind::BLOCK_EXPR) && scope.has(SyntaxKind::UNSAFE_KW))
    }

    fn has_no_effect(node: &SyntaxNode) -> bool {
        let name = ast::Attr::cast(node.clone()).and_then(|attribute| attribute.simple_name());
        name.is_some_and(|name| NO_EFFECT.contains(&name.as_str()))
    }

    /// The signs `&` and `*` before the arguments of a macro.
    fn quiet_arguments(&mut self, tree: &SyntaxNode) {
        let signs = tree.children_with_tokens().filter_map(SyntaxElement::into_token);
        let signs = signs.filter(|sign| matches!(sign.kind(), SyntaxKind::AMP | SyntaxKind::STAR) && Self::is_prefix(sign));
        let in_definition = |scope: SyntaxNode| matches!(scope.kind(), SyntaxKind::MACRO_RULES | SyntaxKind::MACRO_DEF);
        let signs: Vec<SyntaxToken> = signs.collect();
        if !signs.is_empty() && !tree.ancestors().any(in_definition) {
            self.quiet(signs);
        }
    }

    /// True for `&x` or `*x` at the start of an argument.
    fn is_prefix(sign: &SyntaxToken) -> bool {
        let before = sign.siblings_with_tokens(Direction::Prev).skip(1).find(|kid| !kid.kind().is_trivia());
        let starts = before.is_some_and(|before| matches!(before.kind(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACK | SyntaxKind::COMMA));
        let after = sign.next_sibling_or_token().map(|after| after.kind());
        // A sign alone is not an operator: `*` in `name!(*)`.
        let is_alone = matches!(
            after,
            None | Some(SyntaxKind::COMMA | SyntaxKind::R_PAREN | SyntaxKind::R_BRACK | SyntaxKind::R_CURLY)
        );
        starts && !is_alone
    }

    /// A macro that only makes a text from its first argument: `format!("…")` is the text.
    fn text_macro(&mut self, node: &SyntaxNode) {
        let call = ast::MacroExpr::cast(node.clone()).and_then(|value| value.macro_call());
        let Some((call, tree)) = call.and_then(|call| Some((call.syntax().clone(), call.token_tree()?.syntax().clone()))) else {
            return;
        };
        let first = tree.children_with_tokens().skip(1).find(|kid| kid.kind() != SyntaxKind::WHITESPACE);
        if first.is_some_and(|first| first.kind() == SyntaxKind::STRING) {
            let arguments = tree.text_range().start();
            self.quiet(call.tokens().take_while(|token| token.text_range().start() < arguments));
            self.quiet(tree.brackets());
        }
    }

    /// `if a { b } else { c }` on one line shows its words and no brace.
    fn short_decision(&mut self, node: &SyntaxNode) {
        let is_else = |before: SyntaxNode| Code::branches(&before).nth(1).as_ref() == Some(node);
        if node.parent().is_some_and(is_else) {
            return;
        }
        Code::branches(node).for_each(|branch| {
            let then = Code::then(&branch).map(|block| block.braces());
            let other = Code::otherwise(&branch).map(|block| block.braces());
            self.quiet(then.into_iter().chain(other).flatten());
            self.marks.set(then.map(|[open, _]| open), &Mark::Word("then"));
        });
    }

    /// `name: name.clone()` is `name`.
    fn same_field(&mut self, field: &ast::RecordExprField) {
        let parts = field.name_ref().zip(field.colon_token()).zip(field.syntax().last_child());
        let Some(((name, colon), value)) = parts.filter(|((name, _), value)| name.syntax() != value) else {
            return;
        };
        let shown: Vec<SyntaxToken> = value.tokens().filter(|token| !self.marks.is_quiet(token.text_range())).collect();
        let name_text = self.code.source.text(name.syntax().text_range());
        if matches!(shown.as_slice(), [only] if only.kind() == SyntaxKind::IDENT && only.text() == name_text) {
            self.quiet_tokens(name.syntax());
            self.quiet([colon]);
        }
    }
}
