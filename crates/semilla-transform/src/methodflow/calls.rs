//! Attribute each call chain to one point. Only its direct callbacks belong to
//! the chain. Nested bodies have their own points and their own call chains.

use std::collections::BTreeMap;

use super::{Source, Span};
use semilla_core::methodflow::CallStage;
use semilla_syntax::rs::{
    AstNode, SyntaxNode, WalkEvent,
    ast::{self, Expr, HasArgList},
};

#[derive(Default)]
pub(super) struct Calls(BTreeMap<usize, Vec<CallStage>>);

impl Calls {
    pub(super) fn of(src: &Source, body: &Expr, anchor: usize) -> Self {
        let mut calls = Self::default();
        let mut walk = body.syntax().preorder();
        while let Some(event) = walk.next() {
            calls.walk(src, event, anchor, || walk.skip_subtree());
        }
        calls
    }

    fn walk(&mut self, src: &Source, event: WalkEvent<SyntaxNode>, anchor: usize, skip: impl FnOnce()) {
        if let WalkEvent::Enter(node) = event
            && self.visit(src, &node, anchor)
        {
            skip();
        }
    }

    fn callback(src: &Source, node: &SyntaxNode) -> Option<usize> {
        if let Some(closure) = ast::ClosureExpr::cast(node.clone()) {
            return Some(src.tok_range(&closure.param_list()?.syntax().clone().into()).0);
        }
        Some(src.tok_range(&ast::BlockExpr::cast(node.clone())?.async_token()?.into()).0)
    }

    fn stage(src: &Source, name: String, args: Option<ast::ArgList>) -> CallStage {
        let callbacks = args
            .into_iter()
            .flat_map(|list| list.args())
            .filter_map(|arg| Self::callback(src, arg.syntax()))
            .collect();
        CallStage { name, callbacks }
    }

    fn visit(&mut self, src: &Source, node: &SyntaxNode, anchor: usize) -> bool {
        if ast::Item::can_cast(node.kind()) {
            return true;
        }
        if let Some(id) = Self::callback(src, node) {
            if id == anchor {
                return false;
            }
            if !node.parent().is_some_and(|p| ast::ArgList::can_cast(p.kind())) {
                let name = if ast::ClosureExpr::can_cast(node.kind()) { "closure" } else { "async" };
                self.0.insert(
                    id,
                    vec![CallStage {
                        name: name.into(),
                        callbacks: vec![id],
                    }],
                );
            }
            return true;
        }
        if let Some(call) = ast::MethodCallExpr::cast(node.clone()) {
            self.chain(src, call);
        } else if let Some(call) = ast::CallExpr::cast(node.clone()) {
            let name = call
                .expr()
                .and_then(|e| ast::PathExpr::cast(e.syntax().clone()))
                .and_then(|e| e.path()?.segment()?.name_ref())
                .map_or_else(|| "call".to_owned(), |id| id.to_string());
            let stage = Self::stage(src, name, call.arg_list());
            if !stage.callbacks.is_empty() {
                self.0.insert(src.tok_range(&node.clone().into()).0, vec![stage]);
            }
        }
        false
    }

    fn chain(&mut self, src: &Source, call: ast::MethodCallExpr) {
        if call.syntax().parent().is_some_and(|p| ast::MethodCallExpr::can_cast(p.kind())) {
            return;
        }
        let Some(name) = call.name_ref() else { return };
        let id = src.tok_range(&name.syntax().clone().into()).0;
        let mut stages = std::iter::successors(Some(call), |item| {
            let Expr::MethodCallExpr(receiver) = item.receiver()? else { return None };
            Some(receiver)
        })
        .filter_map(|item| Some(Self::stage(src, item.name_ref()?.to_string(), item.arg_list())))
        .collect::<Vec<_>>();
        if stages.len() > 1 || stages.iter().any(|stage| !stage.callbacks.is_empty()) {
            stages.reverse();
            self.0.insert(id, stages);
        }
    }

    pub(super) fn in_sections(&self, spans: &[Span]) -> Vec<Vec<CallStage>> {
        spans
            .iter()
            .filter(|(lo, hi)| lo < hi)
            .flat_map(|&(lo, hi)| self.0.range(lo..hi).map(|(_, stages)| stages.clone()))
            .collect()
    }
}
