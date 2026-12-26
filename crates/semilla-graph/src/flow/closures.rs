//! Words in place of the bars of a closure.

use std::collections::HashSet;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, ast};

use super::boxes::ClosureUse;
use super::code::Code;
use super::marks::Mark;
use super::signs::Signs;

impl Signs<'_> {
    /// `find(|item| …)` is `find each item`, and a closure with no block of its own is `item → …`.
    pub(super) fn closure_words(&mut self, nodes: &[SyntaxNode]) {
        let named: HashSet<SyntaxNode> = nodes
            .iter()
            .filter_map(Code::named_closure)
            .map(|closure| closure.syntax().clone())
            .collect();
        nodes
            .iter()
            .filter(|node| !named.contains(node))
            .filter_map(|node| ast::ClosureExpr::cast(node.clone()))
            .for_each(|closure| self.closure(&closure));
    }

    fn closure(&mut self, closure: &ast::ClosureExpr) {
        let Some(list) = closure.param_list() else {
            return;
        };
        let bars = list.syntax().children_with_tokens().filter(|kid| kid.kind() == SyntaxKind::PIPE);
        let bars: Vec<TextRange> = bars.map(|bar| bar.text_range()).collect();
        let [open, close] = bars.as_slice() else {
            return;
        };
        let names: Vec<TextRange> = list.params().map(|name| name.syntax().text_range()).collect();
        self.marks.set_free(closure.move_token(), &Mark::Closure(""));
        let unused = names.first().filter(|name| names.len() == 1 && self.code.source.text(**name) == "_");
        self.marks.set_free(unused.copied(), &Mark::PathStart);
        let count = if unused.is_some() { 0 } else { names.len() };
        let used = self.closures.get(closure.syntax()).copied();
        let below = used.is_some_and(|used| used.below) || closure.ret_type().is_some();
        self.marks.set_free([*open], &Mark::Closure(Self::first_word(count, used)));
        self.marks.set_free([*close], &Mark::Closure(Self::last_word(count, used, below)));
    }

    /// The text in place of the first bar, for the count of the arguments that show.
    fn first_word(count: usize, used: Option<ClosureUse>) -> &'static str {
        match (count, used) {
            (0, Some(_)) | (1, None) => "",
            (0, None) => "→",
            (_, Some(used)) if used.each => "each",
            (_, Some(_)) => "with",
            (_, None) => "(",
        }
    }

    /// The text in place of the second bar.
    fn last_word(count: usize, used: Option<ClosureUse>, below: bool) -> &'static str {
        match count {
            0 => "",
            _ if below => "",
            1 => "→",
            _ if used.is_some() => "→",
            _ => ") →",
        }
    }
}
