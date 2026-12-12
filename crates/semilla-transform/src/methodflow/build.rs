//! Build each block backwards from its continuation. A return, break or
//! continue chooses its own destination, so it has no fallthrough edge.

use semilla_core::methodflow::{Enclosing, NodeLabel, Part};
use semilla_core::view::FlowKind::{self, Branch, Entry, Exit, Loop, Statement};
use semilla_syntax::rs::{
    AstNode, SyntaxKind, SyntaxNode,
    ast::{self, Expr, HasLoopBody},
};

use super::{Graph, Method, Point, Span};

/// The entry may evaluate an operand before it reaches the branch.
struct Decision {
    first: usize,
    head: usize,
}

struct Frame {
    name: Option<String>,
    after: usize,
    restart: Option<usize>,
}

struct Builder<'a> {
    method: &'a Method<'a>,
    graph: Graph,
    frames: Vec<Frame>,
    exit: usize,
    residual: usize,
}

impl Graph {
    pub(super) fn build(method: &Method<'_>) -> Self {
        let mut builder = Builder {
            method,
            graph: Self::default(),
            frames: Vec::new(),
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

    fn edge(&mut self, from: usize, to: usize, label: &'static str) {
        self.graph.edges.push((from, to, label));
    }

    /// Building an expression appends all its points in one run. Inner
    /// expressions have already assigned their own children. Attach only
    /// the roots of this run to the enclosing statement.
    fn enclose(&mut self, parent: usize, part: Part, children: std::ops::Range<usize>) {
        for node in &mut self.graph.nodes[children] {
            node.label.enclosing.get_or_insert(Enclosing { parent, part });
        }
    }

    fn mark(&self) -> usize {
        self.graph.nodes.len()
    }

    fn inside(&mut self, parent: usize, part: Part, build: impl FnOnce(&mut Self) -> usize) -> usize {
        let start = self.mark();
        let first = build(self);
        self.enclose(parent, part, start..self.mark());
        first
    }

    fn span(&self, node: &impl AstNode) -> Span {
        self.method.span(node.syntax())
    }

    fn point(&mut self, kind: FlowKind, range: Span) -> usize {
        self.masked(kind, range, &[])
    }

    /// Replace the value of an embedded branch with a placeholder in its
    /// consumer. Its paths converge at that consumer.
    fn masked(&mut self, kind: FlowKind, (start, end): Span, inputs: &[Expr]) -> usize {
        let mut at = start;
        let sections: Vec<_> = inputs
            .iter()
            .map(|expr| self.span(expr))
            .chain(std::iter::once((end, end)))
            .map(|(lo, hi)| {
                let range = (at, lo);
                at = hi;
                range
            })
            .collect();
        self.sections(kind, sections)
    }

    fn sections(&mut self, kind: FlowKind, sections: Vec<Span>) -> usize {
        let line = self.method.line(sections[0].0);
        let text = sections
            .iter()
            .map(|&range| self.method.src.flow_label(range))
            .collect::<Vec<_>>()
            .join(" … ");
        let spans = sections.into_iter().filter(|(lo, hi)| lo < hi).collect();
        self.push(
            NodeLabel {
                kind,
                line,
                text: text.trim().to_string(),
                enclosing: None,
            },
            spans,
        )
    }

    /// A standalone block is itself a statement. In a match arm or an
    /// initializer, the arm or binding already groups an ordinary block.
    fn block_expr(&mut self, body: &ast::BlockExpr, next: usize) -> usize {
        let standalone = body
            .syntax()
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), SyntaxKind::EXPR_STMT | SyntaxKind::STMT_LIST));
        let Some(list) = body.stmt_list() else { return next };
        let (start, end) = self.span(body);
        let (Some(left), Some(right)) = (list.l_curly_token(), list.r_curly_token()) else {
            return self.block(body, next);
        };
        let open = self.method.src.tok_range(&left.into());
        if !standalone && start == open.0 {
            return self.block(body, next);
        }
        let close = self.method.src.tok_range(&right.into());
        let header = self.sections(Statement, vec![(start, open.1), (close.0, end)]);
        let first = self.inside(header, Part::Body, |this| this.block(body, next));
        self.edge(header, first, "");
        header
    }

    fn block(&mut self, block: &ast::BlockExpr, next: usize) -> usize {
        let labelled = block.label().and_then(|label| label.lifetime());
        if let Some(name) = &labelled {
            self.frames.push(Frame {
                name: Some(name.to_string()),
                after: next,
                restart: None,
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
                    let inputs = item.initializer().map_or_else(Vec::new, |expr| Self::inputs(expr.syntax(), true));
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

    fn expr(&mut self, expr: &Expr, next: usize) -> usize {
        match expr {
            Expr::BlockExpr(body) if body.async_token().is_none() => self.block_expr(body, next),
            Expr::IfExpr(test) => self.choice(test, next),
            Expr::MatchExpr(test) => self.arms(test, next),
            Expr::WhileExpr(item) => self.while_loop(item, next),
            Expr::ForExpr(item) => self.repeat(item, item.iterable(), next, "item", "done"),
            Expr::LoopExpr(item) => self.repeat(item, None, next, "body", ""),
            Expr::ReturnExpr(_) => self.linear(expr.syntax(), self.exit, "return"),
            Expr::BreakExpr(item) => {
                let frame = self.target(item.lifetime());
                self.linear(expr.syntax(), frame.map_or(self.exit, |f| f.after), "break")
            }
            Expr::ContinueExpr(item) => {
                let target = self.target(item.lifetime()).and_then(|frame| frame.restart).unwrap_or(self.exit);
                self.linear(expr.syntax(), target, "continue")
            }
            Expr::TryExpr(_) => {
                let inputs = Self::inputs(expr.syntax(), false);
                let test = self.masked(Branch, self.span(expr), &inputs);
                self.edge(test, next, "success");
                self.edge(test, self.residual, "residual");
                self.evaluate(&inputs, test)
            }
            Expr::BinExpr(binary) if Self::logical(binary).is_some() => {
                let start = self.mark();
                let rhs = binary.rhs().map_or(next, |value| self.expr(&value, next));
                let end = self.mark();
                let (yes, no) = if Self::logical(binary) == Some(true) { (rhs, next) } else { (next, rhs) };
                let limit = binary.rhs().map_or(self.span(expr).1, |value| self.span(&value).0);
                let decision = self.test(binary.lhs(), (self.span(expr).0, limit), yes, no);
                self.enclose(decision.head, Part::Value, start..end);
                decision.first
            }
            _ => self.linear(expr.syntax(), next, ""),
        }
    }

    fn target(&self, lifetime: Option<ast::Lifetime>) -> Option<&Frame> {
        let name = lifetime.map(|token| token.to_string());
        self.frames.iter().rev().find(|frame| match &name {
            Some(_) => frame.name == name,
            None => frame.restart.is_some(),
        })
    }

    fn choice(&mut self, item: &ast::IfExpr, next: usize) -> usize {
        let start = self.mark();
        let yes = item.then_branch().map_or(next, |block| self.block(&block, next));
        let middle = self.mark();
        let no = item.else_branch().map_or(next, |branch| match branch {
            ast::ElseBranch::Block(block) => self.block(&block, next),
            ast::ElseBranch::IfExpr(nested) => self.choice(&nested, next),
        });
        let Some(condition) = item.condition() else { return next };
        let span = (self.span(item).0, self.span(&condition).1);
        let end = self.mark();
        let decision = self.test(Some(condition), span, yes, no);
        self.enclose(decision.head, Part::Then, start..middle);
        self.enclose(decision.head, Part::Else, middle..end);
        decision.first
    }

    fn logical(item: &ast::BinExpr) -> Option<bool> {
        match item.op_token()?.text() {
            "&&" => Some(true),
            "||" => Some(false),
            _ => None,
        }
    }

    /// The right side of && and || only runs on one of the two paths.
    fn test(&mut self, expr: Option<Expr>, range: Span, yes: usize, no: usize) -> Decision {
        if let Some(Expr::BinExpr(binary)) = &expr
            && let Some(and) = Self::logical(binary)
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
        let inputs = expr.map_or_else(Vec::new, |e| Self::inputs(e.syntax(), true));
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
        let inputs = Self::inputs(value.syntax(), true);
        let head = self.masked(Statement, (self.span(item).0, self.span(&value).1), &inputs);
        let start = self.mark();
        let arms = list.arms().collect::<Vec<_>>();
        let first = arms.iter().rev().fold(None, |other, arm| {
            let pat = arm.pat()?;
            let branch = self.point(Branch, self.span(&pat));
            let body = self.inside(branch, Part::Body, |this| arm.expr().map_or(next, |expr| this.expr(&expr, next)));
            let yes = if let (Some(guard), Some(no)) = (arm.guard(), other) {
                let cond = guard.syntax().children().find_map(Expr::cast);
                self.inside(branch, Part::Guard, |this| this.test(cond, this.span(&guard), body, no).first)
            } else {
                body
            };
            self.edge(branch, yes, "match");
            if let Some(no) = other
                && !matches!(pat, ast::Pat::WildcardPat(_))
            {
                self.edge(branch, no, "next arm");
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
        if !matches!(&condition, Expr::BinExpr(binary) if Self::logical(binary).is_some()) {
            return self.repeat(item, Some(condition), next, "true", "false");
        }
        let Some(body) = item.loop_body() else { return next };
        let head = self.point(Loop, (self.span(item).0, self.span(&condition).0));
        let inside = self.inside(head, Part::Body, |this| this.loop_body(item, &body, next, head));
        let range = self.span(&condition);
        let test = self.inside(head, Part::Condition, |this| this.test(Some(condition), range, inside, next).first);
        self.edge(head, test, "");
        head
    }

    fn loop_body(&mut self, item: &impl HasLoopBody, body: &ast::BlockExpr, next: usize, restart: usize) -> usize {
        let name = item.label().and_then(|label| label.lifetime()).map(|name| name.to_string());
        self.frames.push(Frame {
            name,
            after: next,
            restart: Some(restart),
        });
        let inside = self.block(body, restart);
        self.frames.pop();
        inside
    }

    fn repeat(&mut self, item: &impl HasLoopBody, test: Option<Expr>, next: usize, enter: &'static str, leave: &'static str) -> usize {
        let Some(body) = item.loop_body() else { return next };
        let inputs = test.map_or_else(Vec::new, |expr| Self::inputs(expr.syntax(), true));
        let head = self.masked(Loop, (self.span(item).0, self.span(&body).0), &inputs);
        let first = self.evaluate(&inputs, head);
        let restart = if enter == "item" { head } else { first };
        let inside = self.inside(head, Part::Body, |this| this.loop_body(item, &body, next, restart));
        self.edge(head, inside, enter);
        if !leave.is_empty() {
            self.edge(head, next, leave);
        }
        first
    }

    fn linear(&mut self, node: &SyntaxNode, next: usize, label: &'static str) -> usize {
        let inputs = Self::inputs(node, false);
        let point = self.masked(Statement, self.method.span(node), &inputs);
        self.edge(point, next, label);
        self.evaluate(&inputs, point)
    }

    fn evaluate(&mut self, inputs: &[Expr], next: usize) -> usize {
        self.inside(next, Part::Value, |this| inputs.iter().rev().fold(next, |to, input| this.expr(input, to)))
    }

    /// A closure, async block or nested item defines another execution
    /// context. Its exits must never lead to this method's exit.
    fn inputs(node: &SyntaxNode, include: bool) -> Vec<Expr> {
        let expr = Expr::cast(node.clone());
        if ast::Item::can_cast(node.kind())
            || matches!(expr, Some(Expr::ClosureExpr(_)))
            || matches!(&expr, Some(Expr::BlockExpr(block)) if block.async_token().is_some())
        {
            return Vec::new();
        }
        if include && let Some(input) = expr {
            let control = match &input {
                Expr::BinExpr(item) => Self::logical(item).is_some(),
                Expr::IfExpr(_)
                | Expr::MatchExpr(_)
                | Expr::TryExpr(_)
                | Expr::LoopExpr(_)
                | Expr::WhileExpr(_)
                | Expr::ForExpr(_)
                | Expr::ReturnExpr(_)
                | Expr::BreakExpr(_)
                | Expr::ContinueExpr(_)
                | Expr::BlockExpr(_) => true,
                _ => false,
            };
            if control {
                return vec![input];
            }
        }
        node.children().flat_map(|child| Self::inputs(&child, true)).collect()
    }
}
