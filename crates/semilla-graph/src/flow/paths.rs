//! Names in place of paths: the page hides the modules, the type of a pattern, and the trait.

use std::collections::BTreeSet;
use std::iter;
use std::ops::RangeInclusive;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, ast};

use super::code::Code;
use super::marks::{Mark, Marks};
use super::source::NodeExt as _;
use super::tokens::{Token, Tokens};

/// The types of the language: a name with a small first letter that is not a module. The index has
/// no name for them, and also no name for a module of a crate that it does not know.
const PRIMITIVES: [&str; 17] = [
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64",
];

/// The tokens that do not show, because the name after them says enough.
pub(super) struct Paths<'a> {
    code: &'a Code<'a>,
    tokens: &'a Tokens,
    hidden: BTreeSet<usize>,
}

impl<'a> Paths<'a> {
    /// The hidden tokens of a file. `hidden` has the tokens that a different rule hides.
    pub(super) fn new(code: &'a Code<'a>, tokens: &'a Tokens, hidden: BTreeSet<usize>, nodes: &[SyntaxNode]) -> Paths<'a> {
        let mut paths = Paths { code, tokens, hidden };
        let modules = (0..tokens.all().len()).filter_map(|at| paths.module_before(at)).flatten();
        let types = nodes
            .iter()
            .flat_map(|node| paths.type_of_pattern(node).into_iter().chain(paths.trait_of_type(node)));
        let found: Vec<usize> = modules.chain(types.flatten()).collect();
        paths.hidden.extend(found);
        paths
    }

    /// The module before the `::` at a token, with the `::`.
    fn module_before(&self, at: usize) -> Option<RangeInclusive<usize>> {
        let tokens = self.tokens;
        let last = tokens.double_colon(at).filter(|_| !tokens.all()[at].keeps_form)?;
        let name = at.checked_sub(1).filter(|name| tokens.joins_next(*name))?;
        let in_definition = name.checked_sub(1).and_then(|before| tokens.kind(before)) == Some(SyntaxKind::DOLLAR);
        let goes_on = matches!(
            tokens.kind(last + 1),
            Some(SyntaxKind::IDENT | SyntaxKind::SUPER_KW | SyntaxKind::SELF_TYPE_KW)
        );
        (!in_definition && goes_on && self.is_module(tokens.get(name)?)).then_some(name..=last)
    }

    fn is_module(&self, name: &Token) -> bool {
        let text = name.syntax.text();
        match name.kind {
            // The card shows the type `Self`.
            SyntaxKind::CRATE_KW | SyntaxKind::SUPER_KW | SyntaxKind::SELF_KW | SyntaxKind::SELF_TYPE_KW => true,
            SyntaxKind::IDENT => self
                .code
                .facts
                .is_module(self.code.source.column(name.range.start()))
                .unwrap_or_else(|| text.starts_with(char::is_lowercase) && !PRIMITIVES.contains(&text)),
            _ => false,
        }
    }

    fn keeps_form(node: &SyntaxNode) -> bool {
        node.ancestors().any(|scope| Tokens::keeps_form(scope.kind()))
    }

    /// A pattern has the type of its value, so `Color::Red` is `Red`.
    fn type_of_pattern(&self, node: &SyntaxNode) -> Option<Vec<usize>> {
        let path = ast::Path::cast(node.clone()).filter(|_| node.parent().is_some_and(|parent| ast::Pat::can_cast(parent.kind())))?;
        let before = path.qualifier()?.syntax().text_range();
        let before = path.coloncolon_token().map_or(before, |colons| before.cover(colons.text_range()));
        let found: Vec<usize> = self.tokens.within(before).collect();
        let has_types = found
            .iter()
            .any(|at| matches!(self.tokens.kind(*at), Some(SyntaxKind::L_ANGLE | SyntaxKind::R_ANGLE)));
        (!has_types && !Self::keeps_form(node)).then_some(found)
    }

    /// `<Item as AstNode>::can_cast` is `Item::can_cast`.
    fn trait_of_type(&self, node: &SyntaxNode) -> Option<Vec<usize>> {
        let anchor = ast::TypeAnchor::cast(node.clone())?;
        let (open, close) = anchor.l_angle_token().zip(anchor.r_angle_token())?;
        let has_note = node.tokens().any(|token| token.kind() == SyntaxKind::COMMENT);
        let has_name = node.first_child().is_some_and(|name| name.kind() == SyntaxKind::PATH_TYPE);
        let end = anchor.as_token().unwrap_or(close.clone()).text_range().cover(close.text_range());
        let found = self.tokens.within(open.text_range()).chain(self.tokens.within(end));
        (has_name && !has_note && !Self::keeps_form(node)).then(|| found.collect())
    }

    /// Marks the hidden tokens. Each name that stays has the full path, for a tap on it.
    pub(super) fn write(&self, marks: &mut Marks) {
        marks.set(self.tokens.ranges(self.hidden.iter().copied()), &Mark::PathStart);
        self.hidden.iter().for_each(|at| self.write_full_path(*at, marks));
    }

    fn write_full_path(&self, at: usize, marks: &mut Marks) {
        let path = self.path_of(at);
        let text = path.iter().map(|at| &self.tokens.all()[*at]).map(|token| match token.kind {
            SyntaxKind::AS_KW => " as ",
            _ => token.syntax.text(),
        });
        let mark = Mark::FullPath(text.collect());
        let names = path
            .iter()
            .copied()
            .filter(|at| !self.hidden.contains(at) && self.tokens.kind(*at) == Some(SyntaxKind::IDENT));
        marks.set_free(self.tokens.ranges(names), &mark);
    }

    /// The tokens of the complete path of a token. The arguments in `Rc<…>` are not a part of it.
    fn path_of(&self, at: usize) -> Vec<usize> {
        let tokens = self.tokens;
        if let Some(top) = Self::top(&tokens.all()[at]) {
            let same = |at: &usize| Self::top(&tokens.all()[*at]).as_ref() == Some(&top);
            return tokens.within(top.text_range()).filter(same).collect();
        }
        // The arguments of a macro have no path: the path is the names and the colons with no space.
        let before = (0..at)
            .rev()
            .take_while(|before| self.is_path_token(*before) && tokens.joins_next(*before))
            .count();
        let after = (at + 1..tokens.all().len())
            .take_while(|after| self.is_path_token(*after) && tokens.joins_next(after - 1))
            .count();
        (at - before..=at + after).collect()
    }

    fn is_path_token(&self, at: usize) -> bool {
        matches!(
            self.tokens.kind(at),
            Some(
                SyntaxKind::IDENT
                    | SyntaxKind::COLON
                    | SyntaxKind::COLON2
                    | SyntaxKind::CRATE_KW
                    | SyntaxKind::SUPER_KW
                    | SyntaxKind::SELF_KW
                    | SyntaxKind::SELF_TYPE_KW
            )
        )
    }

    /// The node of the complete path of a token.
    fn top(token: &Token) -> Option<SyntaxNode> {
        let part = |node: &SyntaxNode| {
            matches!(
                node.kind(),
                SyntaxKind::NAME_REF | SyntaxKind::TYPE_ANCHOR | SyntaxKind::PATH_SEGMENT | SyntaxKind::PATH
            )
        };
        let around = |node: &SyntaxNode| {
            let parent = node.parent()?;
            let anchor = parent
                .parent()
                .filter(|anchor| parent.kind() == SyntaxKind::PATH_TYPE && anchor.kind() == SyntaxKind::TYPE_ANCHOR);
            Some(parent).filter(part).or(anchor)
        };
        iter::successors(token.syntax.parent().filter(part), around).last()
    }
}
