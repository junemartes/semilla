//! The explicit types of the variables, and the variables in the text of a format string.

use std::sync::LazyLock;

use regex::{Match, Regex};
use semilla_syntax::rs::ast::HasName as _;
use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::code::Code;
use super::source::NodeExt as _;
use super::{Capture, ExplicitType};

/// `{name}` or `{name:?}`. An even count of braces is text: `{{name}}`.
static CAPTURE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\{+)([a-z_][0-9A-Za-z_]*)[:}]").expect("a correct pattern"));

impl Code<'_> {
    /// Each explicit type of a variable or of an argument that the definition can read without.
    pub(super) fn types(&self) -> Vec<ExplicitType> {
        let nodes = self.root.descendants().filter(|_| self.lang.has_type_after_name());
        nodes.filter_map(|node| self.explicit_type(&node)).collect()
    }

    fn explicit_type(&self, node: &SyntaxNode) -> Option<ExplicitType> {
        let colon = Some(node).filter(|node| matches!(node.kind(), SyntaxKind::PARAM | SyntaxKind::LET_STMT))?;
        let colon = colon.place_of(SyntaxKind::COLON)?;
        let pattern = node.children().find_map(ast::Pat::cast)?;
        let kind = node.solid().map(|kid| kid.text_range()).find(|kid| kid.start() >= colon.end())?;
        let equal = node.place_of(SyntaxKind::EQ);
        // With no value and no word such as `let`, the type is all that makes the definition.
        let is_definition = node.kind() == SyntaxKind::PARAM || node.has(SyntaxKind::LET_KW) || equal.is_some();
        if !is_definition {
            return None;
        }
        let names = Self::names(&pattern).map(|name| self.place(name.syntax()));
        Some(ExplicitType {
            names: names.collect(),
            pattern: self.source.dense(pattern.syntax().text_range()),
            text: self.source.dense(kind),
            span: self.source.span(colon.cover(kind)),
            equal: equal.map(|equal| self.source.spot(equal.start())),
        })
    }

    /// The names that a pattern defines, in the order of the text.
    fn names(pattern: &ast::Pat) -> impl Iterator<Item = ast::Name> + use<> {
        pattern
            .syntax()
            .descendants()
            .filter_map(ast::IdentPat::cast)
            .filter_map(|pattern| pattern.name())
    }

    /// The variables that a format string names in its text.
    pub(super) fn captures(&self) -> Vec<Capture> {
        let tokens = self.root.descendants_with_tokens().filter_map(SyntaxElement::into_token);
        let strings = tokens.filter(|token| token.kind() == SyntaxKind::STRING);
        let strings = strings.filter_map(|string| Some((string.text_range(), string.parent()?)));
        strings
            .filter(|(_, parent)| parent.kind() == SyntaxKind::TOKEN_TREE)
            .flat_map(|(range, arguments)| self.captures_in(range, &arguments))
            .collect()
    }

    fn captures_in(&self, string: TextRange, arguments: &SyntaxNode) -> Vec<Capture> {
        let found = CAPTURE.captures_iter(self.source.text(string)).filter(|found| found[1].len() % 2 == 1);
        found.filter_map(|found| self.capture(string.start(), found.get(2)?, arguments)).collect()
    }

    fn capture(&self, string: TextSize, name: Match, arguments: &SyntaxNode) -> Option<Capture> {
        let home = self.variable(name.as_str(), arguments)?;
        let place = |at: usize| Some(self.source.column(string + TextSize::try_from(at).ok()?));
        let ((line, first), (_, last)) = (place(name.start())?, place(name.end())?);
        Some(Capture {
            line,
            first,
            last,
            home: self.place(home.syntax()),
        })
    }

    /// The definition of a variable for the code in a node: the nearest scope around it that has
    /// the name, in the same function.
    fn variable(&self, name: &str, node: &SyntaxNode) -> Option<ast::Name> {
        let function = node.ancestors().skip(1).position(|scope| scope.kind() == SyntaxKind::FN);
        let scopes = node.ancestors().skip(1).take(function.map_or(usize::MAX, |at| at + 1));
        let mut patterns = scopes.zip(node.ancestors()).flat_map(|(scope, inner)| Self::patterns(&scope, &inner));
        // A pattern such as `A(x) | B(x)` defines one variable at its first name.
        let find = |pattern: ast::Pat| Self::names(&pattern).find(|found| self.source.text(found.syntax().text_range()) == name);
        patterns.find_map(find)
    }

    /// The patterns that a scope defines for the code in `inner`, from the nearest pattern.
    fn patterns(scope: &SyntaxNode, inner: &SyntaxNode) -> Vec<ast::Pat> {
        let mut patterns: Vec<ast::Pat> = match scope.kind() {
            SyntaxKind::STMT_LIST => {
                let before = scope
                    .children()
                    .take_while(|statement| statement.text_range().end() <= inner.text_range().start());
                before.filter_map(ast::LetStmt::cast).filter_map(|binding| binding.pat()).collect()
            }
            SyntaxKind::MATCH_ARM => scope.children().find_map(ast::Pat::cast).into_iter().collect(),
            SyntaxKind::FOR_EXPR if Code::body(scope).as_ref() == Some(inner) => scope.children().find_map(ast::Pat::cast).into_iter().collect(),
            SyntaxKind::CLOSURE_EXPR | SyntaxKind::FN => {
                let list = scope.children().find_map(ast::ParamList::cast);
                list.iter()
                    .flat_map(ast::ParamList::params)
                    .filter_map(|parameter| parameter.pat())
                    .collect()
            }
            SyntaxKind::IF_EXPR if Code::then(scope).as_ref() == Some(inner) => Self::conditions(scope),
            SyntaxKind::WHILE_EXPR if Code::body(scope).as_ref() == Some(inner) => Self::conditions(scope),
            SyntaxKind::BIN_EXPR if scope.first_child().as_ref() != Some(inner) => Self::conditions(scope),
            _ => Vec::new(),
        };
        patterns.reverse();
        patterns
    }

    /// The patterns of `let a = b && let c = d` in the first expression of a node.
    fn conditions(scope: &SyntaxNode) -> Vec<ast::Pat> {
        let operands = scope.first_child().map_or_else(Vec::new, |condition| condition.operands());
        operands
            .into_iter()
            .filter_map(ast::LetExpr::cast)
            .filter_map(|condition| condition.pat())
            .collect()
    }
}
