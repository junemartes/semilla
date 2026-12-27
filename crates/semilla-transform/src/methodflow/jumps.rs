//! The structures that JavaScript and Python have and Rust does not: `try` with its handlers
//! and `finally`, a `switch` whose cases run into the next one, `do … while`, `??`, and the
//! `else` of a loop.

use semilla_core::methodflow::Part;
use semilla_core::view::FlowKind::{Branch, Loop};
use semilla_syntax::rs::ast::{self, Expr};

use super::build::{Builder, Frame};
use crate::flowforms::{Attempt, Handler};

/// An open `finally`: each jump out of its `try` runs it first.
pub(super) struct Final {
    /// The count of the open frames at the `try`: a jump to one of them leaves the `try`.
    depth: usize,
    /// The first operation of the block.
    entry: usize,
    /// The point after the block, where each path goes on to its own target.
    join: usize,
}

impl Builder<'_> {
    /// The first point of a jump to `target`, out of each `try` that is open since the frame
    /// `depth`: the innermost `finally`, whose end leads to the next one, and so on.
    pub(super) fn leave(&mut self, depth: usize, target: usize, label: &'static str) -> usize {
        let crossed: Vec<(usize, usize)> = self
            .finals
            .iter()
            .filter(|last| last.depth >= depth)
            .map(|last| (last.entry, last.join))
            .collect();
        crossed.into_iter().fold(target, |to, (entry, join)| {
            if !self.graph.edges.contains(&(join, to, label)) {
                self.edge(join, to, label);
            }
            entry
        })
    }

    pub(super) fn attempt(&mut self, item: &Attempt, next: usize) -> usize {
        let outer = self.residual;
        let head = self.point(Branch, (item.keyword, item.keyword + 1));
        let after = item.last.as_ref().map_or(next, |(keyword, block)| {
            let join = self.inside(head, Part::Else, |this| this.point(Branch, (*keyword, *keyword + 1)));
            self.edge(join, next, "done");
            self.edge(join, outer, "throw");
            let entry = self.inside(join, Part::Body, |this| this.block(block, join));
            self.finals.push(Final {
                depth: self.frames.len(),
                entry,
                join,
            });
            self.residual = entry;
            entry
        });
        let fails = self.inside(head, Part::Arm, |this| this.handlers(&item.handlers, after));
        let quiet = item
            .other
            .as_ref()
            .map_or(after, |block| self.inside(head, Part::Else, |this| this.block(block, after)));
        let beyond = std::mem::replace(&mut self.residual, fails);
        let first = self.inside(head, Part::Body, |this| this.block(&item.body, quiet));
        self.residual = beyond;
        if item.last.is_some() {
            self.finals.pop();
        }
        self.residual = outer;
        self.edge(head, first, "body");
        self.edge(head, fails, "throw");
        head
    }

    /// The first handler, or the place of an exception that no handler takes.
    fn handlers(&mut self, handlers: &[Handler], after: usize) -> usize {
        let beyond = self.residual;
        handlers.iter().rev().fold(beyond, |other, handler| {
            let branch = self.point(Branch, handler.head);
            let run = self.inside(branch, Part::Body, |this| this.block(&handler.body, after));
            self.edge(branch, run, "match");
            if !handler.all {
                self.edge(branch, other, if other == beyond { "throw" } else { "next arm" });
            }
            branch
        })
    }

    /// The first test of a `switch`. The cases are tested in order and `default` comes last at
    /// each place; a body with no `break` runs into the body of the next case.
    pub(super) fn switch(&mut self, arms: &[ast::MatchArm], next: usize) -> usize {
        self.frames.push(Frame {
            name: None,
            after: next,
            restart: None,
            switch: true,
        });
        let mut cases: Vec<(usize, bool)> = Vec::new();
        arms.iter().rev().fold(next, |below, arm| {
            let Some(pattern) = arm.pat() else { return below };
            let branch = self.point(Branch, self.method.pattern_span(&pattern));
            let run = self.inside(branch, Part::Body, |this| arm.expr().map_or(below, |body| this.expr(&body, below)));
            self.edge(branch, run, "match");
            cases.push((branch, self.method.src.fits_all(&pattern)));
            run
        });
        self.frames.pop();
        let otherwise = cases.iter().find(|case| case.1).map_or(next, |case| case.0);
        cases.iter().filter(|case| !case.1).fold(otherwise, |other, (branch, _)| {
            self.edge(*branch, other, if other == next { "no match" } else { "next arm" });
            *branch
        })
    }

    /// `do { … } while (condition)`: `continue` goes to the condition.
    pub(super) fn do_while(&mut self, item: &ast::LoopExpr, (condition, range): (Expr, (usize, usize)), next: usize) -> usize {
        let Some(body) = self.method.src.loop_blocks(item).0 else { return next };
        let start = self.method.span(ast::AstNode::syntax(item)).0;
        let head = self.point(Loop, (start, self.method.span(ast::AstNode::syntax(&body)).0));
        let test = self.inside(head, Part::Condition, |this| this.test(Some(condition), range, head, next).first);
        let inside = self.inside(head, Part::Body, |this| this.loop_body(item, &body, next, test));
        self.edge(head, inside, "");
        head
    }

    /// `a ?? b`: the right side runs when the left one has no value.
    pub(super) fn or_default(&mut self, item: &ast::BinExpr, next: usize) -> usize {
        let start = self.mark();
        let right = item.rhs().map_or(next, |value| self.expr(&value, next));
        let end = self.mark();
        let whole = self.method.span(ast::AstNode::syntax(item));
        let limit = item.rhs().map_or(whole.1, |value| self.method.span(ast::AstNode::syntax(&value)).0);
        let inputs = item
            .lhs()
            .map_or_else(Vec::new, |left| super::Method::inputs(ast::AstNode::syntax(&left), true));
        let test = self.masked(Branch, (whole.0, limit), &inputs);
        self.edge(test, next, "value");
        self.edge(test, right, "null");
        self.enclose(test, Part::Value, start..end);
        self.evaluate(&inputs, test)
    }
}
