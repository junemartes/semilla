//! The box of a method chain, with one lane for each call.

use semilla_syntax::rs::ast::{HasArgList as _, HasGenericArgs as _};
use semilla_syntax::rs::{AstNode as _, SyntaxElement, SyntaxNode, TextSize, ast};

use super::boxes::{Boxes, ClosureUse};
use super::controls::{Content, Link, Rows};
use super::marks::Mark;
use super::source::{NodeExt, Part};
use super::{BoxKind, FlowBox, Lane};

impl Boxes<'_> {
    pub(super) fn chain_box(&mut self, end: &SyntaxNode, start: TextSize) -> FlowBox {
        let controls = self.controls;
        let calls = controls.calls(end);
        let last = end.text_range().end();
        let first = calls.first().map_or(last, |call| call.start());
        let ends = calls.iter().skip(1).map(|call| call.start()).chain([last]);
        let lanes = ends.enumerate().map(|(at, end)| self.call_lane(&calls, at, end)).collect();
        FlowBox::new(BoxKind::Chain, vec![self.code.source.span(Part::new(start, first))], lanes)
    }

    /// The lane of the call number `at`. Its text ends at the dot of the next call.
    fn call_lane(&mut self, calls: &[&Link], at: usize, end: TextSize) -> Lane {
        let (link, source) = (calls[at], &self.code.source);
        let used = ClosureUse {
            each: link.each,
            below: link.content.is_some(),
        };
        let closure = link.closure().map(|closure| closure.syntax().clone());
        self.mark_call(&link.call);
        self.closures.extend(closure.clone().map(|closure| (closure, used)));
        let label = match closure {
            _ if Self::goes_round(calls, at) => "each",
            Some(_) if used.below => "fn",
            _ => "",
        };
        let Some(content) = &link.content else {
            return Lane::new(label, vec![source.span(Part::new(link.start(), end))], Vec::new());
        };
        self.boxed.extend(closure);
        let (inner, boxes) = self.content(content);
        let tail = Part::new(inner.end, end);
        let tail = source.has_code(tail).then(|| source.span(tail));
        Lane {
            ends: false,
            tail: tail.into_iter().collect(),
            ..Lane::new(label, vec![source.span(Part::new(link.start(), inner.start))], boxes)
        }
    }

    fn content(&mut self, content: &Content) -> (Part, Vec<FlowBox>) {
        match &content.rows {
            Rows::Body(body) => self.body(body),
            Rows::Arguments(arguments) => self.values(arguments),
        }
    }

    /// True for a call that each item goes through: from the first call of the iterator to its
    /// last closure.
    fn goes_round(calls: &[&Link], at: usize) -> bool {
        let first = at - calls[..at].iter().rev().take_while(|call| call.each).count();
        let after = at + calls[at..].iter().take_while(|call| call.each).count();
        let is_function = |argument: &ast::Expr| matches!(argument, ast::Expr::ClosureExpr(_) | ast::Expr::PathExpr(_));
        let works = calls[first..after].iter().any(|call| call.arguments.last().is_some_and(is_function));
        works && calls[at..after].iter().any(|call| !call.arguments.is_empty())
    }

    /// `.collect::<Vec<_>>()` shows as the name of the call and its arguments.
    fn mark_call(&mut self, call: &ast::MethodCallExpr) {
        let Some((name, arguments)) = call.name_ref().zip(call.arg_list()) else {
            return;
        };
        let types = call.generic_arg_list().map(|types| types.syntax().clone());
        // The first signs of the types are `::` and `<`.
        let type_signs = types.iter().flat_map(|types| types.brackets().chain(types.children_with_tokens().nth(1)));
        let signs = arguments.syntax().brackets().chain(type_signs).filter_map(SyntaxElement::into_token);
        self.marks.set(signs.chain(call.dot_token()), &Mark::CallSyntax);
        self.marks.set([name.syntax().text_range()], &Mark::CallName);
        let facts = self.code.facts;
        let chooses = arguments.args().next().is_none() && facts.has_result_of_choice(self.code.place(name.syntax()));
        let made = chooses.then(|| facts.type_name(self.code.bytes(call.syntax()))).flatten();
        if let Some(made) = made {
            self.marks.set(types.iter().flat_map(NodeExt::tokens), &Mark::Quiet);
            self.marks.set(arguments.l_paren_token(), &Mark::Makes(made));
        }
    }
}
