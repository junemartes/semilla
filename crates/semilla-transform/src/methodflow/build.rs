//! Build each block backwards from its continuation. A return, break or
//! continue chooses its own destination, so it has no fallthrough edge.

use semilla_core::methodflow::{Enclosing, NodeLabel, Part};
use semilla_core::view::FlowKind::{self, Branch, Entry, Exit, Loop, Statement};
use semilla_syntax::rs::{
    AstNode, SyntaxNode,
    ast::{self, Expr, HasLoopBody},
};

use semilla_syntax::lang::Switch;

use super::jumps::Final;
use super::{Graph, Method, Point, Source, Span};

/// The entry may evaluate an operand before it reaches the branch.
pub(super) struct Decision {
    pub(super) first: usize,
    head: usize,
}

pub(super) struct Frame {
    pub(super) name: Option<String>,
    pub(super) after: usize,
    pub(super) restart: Option<usize>,
    /// True for a `switch`: a `break` with no label leaves it.
    pub(super) switch: bool,
}

pub(super) struct Builder<'a> {
    pub(super) method: &'a Method<'a>,
    pub(super) graph: Graph,
    pub(super) frames: Vec<Frame>,
    pub(super) finals: Vec<Final>,
    exit: usize,
    /// Where an error goes: the exit, or the handler around it.
    pub(super) residual: usize,
}

impl Graph {
    pub(super) fn build(method: &Method<'_>) -> Self {
        let mut builder = Builder {
            method,
            graph: Self::default(),
            frames: Vec::new(),
            finals: Vec::new(),
            exit: 1,
            residual: 1,
        };
        let entry = builder.boundary(Entry, "Entry");
        let exit = builder.boundary(Exit, "Exit");
        let first = match &method.body {
            Expr::BlockExpr(body) => builder.block(body, exit),
            expr => builder.expr(expr, exit),
        };
        builder.edge(entry, first, "");
        builder.graph
    }
}

impl Builder<'_> {
    fn boundary(&mut self, kind: FlowKind, title: &str) -> usize {
        let line = self.method.site.line;
        self.push(
            NodeLabel {
                kind,
                line,
                text: title.into(),
                edits: Vec::new(),
                chains: Vec::new(),
                enclosing: None,
            },
            Vec::new(),
        )
    }

    fn push(&mut self, label: NodeLabel, spans: Vec<Span>) -> usize {
        let owners = spans.iter().flat_map(|span| self.method.owners(*span)).collect();
        let id = self.graph.nodes.len();
        self.graph.nodes.push(Point { label, spans, owners });
        id
    }

    pub(super) fn edge(&mut self, from: usize, to: usize, label: &'static str) {
        self.graph.edges.push((from, to, label));
    }

    /// Building an expression appends all its points in one run. Inner
    /// expressions have already assigned their own children. Attach only
    /// the roots of this run to the enclosing statement.
    pub(super) fn enclose(&mut self, parent: usize, part: Part, children: std::ops::Range<usize>) {
        for node in &mut self.graph.nodes[children] {
            node.label.enclosing.get_or_insert(Enclosing { parent, part });
        }
    }

    pub(super) fn mark(&self) -> usize {
        self.graph.nodes.len()
    }

    pub(super) fn inside(&mut self, parent: usize, part: Part, build: impl FnOnce(&mut Self) -> usize) -> usize {
        let start = self.mark();
        let first = build(self);
        self.enclose(parent, part, start..self.mark());
        first
    }

    fn span(&self, node: &impl AstNode) -> Span {
        self.method.span(node.syntax())
    }

    pub(super) fn point(&mut self, kind: FlowKind, range: Span) -> usize {
        self.masked(kind, range, &[])
    }

    /// Replace the value of an embedded branch with a placeholder in its
    /// consumer. Its paths converge at that consumer.
    pub(super) fn masked(&mut self, kind: FlowKind, (start, end): Span, inputs: &[Expr]) -> usize {
        let sections = self.method.sections((start, end), inputs);
        self.sections(kind, sections)
    }

    fn sections(&mut self, kind: FlowKind, sections: Vec<Span>) -> usize {
        let line = self.method.line(sections[0].0);
        let text = self.method.caption(&sections);
        let chains = self.method.calls.in_sections(&sections);
        let spans = sections.into_iter().filter(|(lo, hi)| lo < hi).collect();
        self.push(
            NodeLabel {
                kind,
                line,
                text,
                chains,
                edits: Vec::new(),
                enclosing: None,
            },
            spans,
        )
    }

    /// A standalone block is itself a statement. In a match arm or an
    /// initializer, the arm or binding already groups an ordinary block.
    fn block_expr(&mut self, body: &ast::BlockExpr, next: usize) -> usize {
        let Some(sections) = self.method.block_header(body) else {
            return self.block(body, next);
        };
        let header = self.sections(Statement, sections);
        let first = self.inside(header, Part::Body, |this| this.block(body, next));
        self.edge(header, first, "");
        header
    }

    pub(super) fn block(&mut self, block: &ast::BlockExpr, next: usize) -> usize {
        let labelled = block.label().and_then(|label| label.lifetime());
        if let Some(name) = &labelled {
            self.frames.push(Frame {
                name: Some(name.to_string()),
                after: next,
                restart: None,
                switch: false,
            });
        }
        let prior = self.residual;
        if block.try_block_modifier().is_some() {
            self.residual = next;
        }
        let tail = block.tail_expr().map_or(next, |expr| self.expr(&expr, next));
        let first = block
            .statements()
            .collect::<Vec<_>>()
            .iter()
            .rev()
            .fold(tail, |to, stmt| self.stmt(stmt, to));
        self.residual = prior;
        if labelled.is_some() {
            self.frames.pop();
        }
        first
    }

    fn stmt(&mut self, stmt: &ast::Stmt, next: usize) -> usize {
        match stmt {
            ast::Stmt::Item(_) => next,
            ast::Stmt::ExprStmt(item) => item.expr().map_or(next, |expr| self.expr(&expr, next)),
            ast::Stmt::LetStmt(item) => {
                if let Some(other) = item.let_else().and_then(|part| part.block_expr()) {
                    let cond = (self.span(item).0, self.span(&other).0);
                    let inputs = item.initializer().map_or_else(Vec::new, |expr| Method::inputs(expr.syntax(), true));
                    let test = self.masked(Branch, cond, &inputs);
                    let failure = self.inside(test, Part::Else, |this| this.block(&other, next));
                    self.edge(test, next, "match");
                    self.edge(test, failure, "else");
                    return self.evaluate(&inputs, test);
                }
                self.linear(stmt.syntax(), next, "")
            }
        }
    }

    pub(super) fn expr(&mut self, expr: &Expr, next: usize) -> usize {
        match expr {
            Expr::BlockExpr(body) if body.async_token().is_none() => self.block_expr(body, next),
            Expr::IfExpr(test) => self.choice(test, next),
            Expr::MatchExpr(test) => self.arms(test, next),
            Expr::WhileExpr(item) => self.while_loop(item, next),
            Expr::ForExpr(item) => match Source::counted(item) {
                None => self.repeat(item, item.iterable().as_ref(), next, "item", "done"),
                Some(true) => self.repeat(item, None, next, "true", "false"),
                Some(false) => self.repeat(item, None, next, "body", ""),
            },
            Expr::LoopExpr(item) => match self.method.src.repeats_while(item) {
                Some(test) => self.do_while(item, test, next),
                None => self.repeat(item, None, next, "body", ""),
            },
            Expr::ReturnExpr(_) => {
                let target = self.leave(0, self.exit, "return");
                self.linear(expr.syntax(), target, "return")
            }
            Expr::YeetExpr(_) => self.linear(expr.syntax(), self.residual, "throw"),
            Expr::BreakExpr(item) => {
                let (depth, after) = self
                    .target(item.lifetime(), true)
                    .map_or((0, self.exit), |at| (at + 1, self.frames[at].after));
                let target = self.leave(depth, after, "break");
                self.linear(expr.syntax(), target, "break")
            }
            Expr::ContinueExpr(item) => {
                let (depth, restart) = self
                    .target(item.lifetime(), false)
                    .and_then(|at| Some((at + 1, self.frames[at].restart?)))
                    .unwrap_or((0, self.exit));
                let target = self.leave(depth, restart, "continue");
                self.linear(expr.syntax(), target, "continue")
            }
            Expr::TryExpr(_) if let Some(parts) = self.method.src.attempt(expr.syntax()) => self.attempt(&parts, next),
            Expr::BinExpr(binary) if Method::defaults(binary) => self.or_default(binary, next),
            Expr::TryExpr(_) => {
                let inputs = Method::inputs(expr.syntax(), false);
                let test = self.masked(Branch, self.span(expr), &inputs);
                self.edge(test, next, "success");
                self.edge(test, self.residual, "residual");
                self.evaluate(&inputs, test)
            }
            Expr::BinExpr(binary) if Method::logical(binary).is_some() => {
                let start = self.mark();
                let rhs = binary.rhs().map_or(next, |value| self.expr(&value, next));
                let end = self.mark();
                let (yes, no) = if Method::logical(binary) == Some(true) {
                    (rhs, next)
                } else {
                    (next, rhs)
                };
                let limit = binary.rhs().map_or(self.span(expr).1, |value| self.span(&value).0);
                let decision = self.test(binary.lhs(), (self.span(expr).0, limit), yes, no);
                self.enclose(decision.head, Part::Value, start..end);
                decision.first
            }
            _ => self.linear(expr.syntax(), next, ""),
        }
    }

    /// The index of the frame that a `break` (when `leaves` is true) or a `continue` names.
    fn target(&self, lifetime: Option<ast::Lifetime>, leaves: bool) -> Option<usize> {
        let name = lifetime.map(|token| token.to_string());
        self.frames.iter().rposition(|frame| match &name {
            Some(_) => frame.name == name,
            None => frame.restart.is_some() || (leaves && frame.switch),
        })
    }

    fn choice(&mut self, item: &ast::IfExpr, next: usize) -> usize {
        let Some(parts) = self.method.src.choice(item) else { return next };
        let start = self.mark();
        let yes = parts.yes.map_or(next, |block| self.block(&block, next));
        let middle = self.mark();
        let no = parts.no.map_or(next, |branch| match branch {
            ast::ElseBranch::Block(block) => self.block(&block, next),
            ast::ElseBranch::IfExpr(nested) => self.choice(&nested, next),
        });
        let end = self.mark();
        let decision = self.test(Some(parts.condition), parts.head, yes, no);
        self.enclose(decision.head, Part::Then, start..middle);
        self.enclose(decision.head, Part::Else, middle..end);
        decision.first
    }

    /// The right side of && and || only runs on one of the two paths.
    pub(super) fn test(&mut self, expr: Option<Expr>, range: Span, yes: usize, no: usize) -> Decision {
        if let Some(Expr::BinExpr(binary)) = &expr
            && let Some(and) = Method::logical(binary)
            && let Some(left) = binary.lhs()
        {
            let mid = self.span(&left).1;
            let start = self.mark();
            let rhs = self.test(binary.rhs(), (mid, range.1), yes, no);
            let end = self.mark();
            let (a, b) = if and { (rhs.first, no) } else { (yes, rhs.first) };
            let decision = self.test(Some(left), (range.0, mid), a, b);
            self.enclose(decision.head, Part::Condition, start..end);
            return decision;
        }
        let inputs = expr.map_or_else(Vec::new, |e| Method::inputs(e.syntax(), true));
        let test = self.masked(Branch, range, &inputs);
        self.edge(test, yes, "true");
        self.edge(test, no, "false");
        Decision {
            first: self.evaluate(&inputs, test),
            head: test,
        }
    }

    fn arms(&mut self, item: &ast::MatchExpr, next: usize) -> usize {
        let (Some(value), Some(list)) = (item.expr(), item.match_arm_list()) else {
            return next;
        };
        let inputs = Method::inputs(value.syntax(), true);
        let source = self.method.src;
        let head = self.masked(Statement, (self.span(item).0, source.header_end(value.syntax())), &inputs);
        let start = self.mark();
        let arms = list.arms().collect::<Vec<_>>();
        let switch = source.lang.flow().switch;
        if switch == Switch::FallThrough {
            let first = self.switch(&arms, next);
            self.enclose(head, Part::Arm, start..self.mark());
            self.edge(head, first, "");
            return self.evaluate(&inputs, head);
        }
        // With no arm for a value, the statement goes on.
        let missed = (switch == Switch::GoOn).then_some(next);
        let first = arms.iter().rev().fold(missed, |other, arm| {
            let pat = arm.pat()?;
            let branch = self.point(Branch, self.method.pattern_span(&pat));
            let body = self.inside(branch, Part::Body, |this| arm.expr().map_or(next, |expr| this.expr(&expr, next)));
            let yes = if let (Some(guard), Some(no)) = (arm.guard(), other) {
                let cond = guard.syntax().children().find_map(Expr::cast);
                self.inside(branch, Part::Guard, |this| this.test(cond, this.span(&guard), body, no).first)
            } else {
                body
            };
            self.edge(branch, yes, "match");
            if let Some(no) = other
                && !source.fits_all(&pat)
            {
                self.edge(branch, no, if other == missed { "no match" } else { "next arm" });
            }
            Some(branch)
        });
        self.enclose(head, Part::Arm, start..self.mark());
        if let Some(arm) = first {
            self.edge(head, arm, "");
        }
        self.evaluate(&inputs, head)
    }

    fn while_loop(&mut self, item: &ast::WhileExpr, next: usize) -> usize {
        let Some(condition) = item.condition() else { return next };
        if !matches!(&condition, Expr::BinExpr(binary) if Method::logical(binary).is_some()) {
            return self.repeat(item, Some(&condition), next, "true", "false");
        }
        let (Some(body), other) = self.method.src.loop_blocks(item) else {
            return next;
        };
        let head = self.point(Loop, (self.span(item).0, self.span(&condition).0));
        let done = other.map_or(next, |block| self.inside(head, Part::Else, |this| this.block(&block, next)));
        let inside = self.inside(head, Part::Body, |this| this.loop_body(item, &body, next, head));
        let range = (self.span(&condition).0, self.method.src.header_end(condition.syntax()));
        let test = self.inside(head, Part::Condition, |this| this.test(Some(condition), range, inside, done).first);
        self.edge(head, test, "");
        head
    }

    pub(super) fn loop_body(&mut self, item: &impl HasLoopBody, body: &ast::BlockExpr, next: usize, restart: usize) -> usize {
        let name = item.label().and_then(|label| label.lifetime()).map(|name| name.to_string());
        self.frames.push(Frame {
            name,
            after: next,
            restart: Some(restart),
            switch: false,
        });
        let inside = self.block(body, restart);
        self.frames.pop();
        inside
    }

    fn repeat(&mut self, item: &impl HasLoopBody, test: Option<&Expr>, next: usize, enter: &'static str, leave: &'static str) -> usize {
        let (Some(body), other) = self.method.src.loop_blocks(item) else {
            return next;
        };
        let inputs = Method::loop_inputs(item, test);
        let head = self.masked(Loop, (self.span(item).0, self.method.src.before_block(&body)), &inputs);
        let done = other.map_or(next, |block| self.inside(head, Part::Else, |this| this.block(&block, next)));
        let first = self.evaluate(&inputs, head);
        let restart = if enter == "item" { head } else { first };
        let inside = self.inside(head, Part::Body, |this| this.loop_body(item, &body, next, restart));
        self.edge(head, inside, enter);
        if !leave.is_empty() {
            self.edge(head, done, leave);
        }
        first
    }

    fn linear(&mut self, node: &SyntaxNode, next: usize, label: &'static str) -> usize {
        let inputs = Method::inputs(node, false);
        let point = self.masked(Statement, self.method.statement_span(node), &inputs);
        self.edge(point, next, label);
        self.evaluate(&inputs, point)
    }

    pub(super) fn evaluate(&mut self, inputs: &[Expr], next: usize) -> usize {
        self.inside(next, Part::Value, |this| inputs.iter().rev().fold(next, |to, input| this.expr(input, to)))
    }
}
