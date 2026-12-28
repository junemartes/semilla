//! The boxes of each function: runs of statements with the control expressions between them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::iter;

use semilla_syntax::lang::THROW;
use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::code::Code;
use super::controls::Controls;
use super::marks::Marks;
use super::source::{NodeExt as _, Part, Source};
use super::{BoxKind, Exit, FlowBox, FunctionFlow, Lane, Span};

/// How a call of a chain uses its closure.
#[derive(Clone, Copy)]
pub(super) struct ClosureUse {
    /// True when the closure runs one time for each item.
    pub(super) each: bool,
    /// True when the body of the closure is below the name of the call.
    pub(super) below: bool,
}

pub(super) struct Boxes<'a> {
    pub(super) controls: &'a Controls<'a>,
    pub(super) code: &'a Code<'a>,
    pub(super) marks: Marks,
    /// The closures in the calls of a chain with lanes.
    pub(super) closures: HashMap<SyntaxNode, ClosureUse>,
    /// The closures and the inner functions of one function that have a box.
    pub(super) boxed: HashSet<SyntaxNode>,
}

/// The boxes of a run of statements, from its start to a place.
struct Run<'a> {
    source: &'a Source<'a>,
    boxes: Vec<FlowBox>,
    at: TextSize,
}

impl Run<'_> {
    /// Puts the text up to a place into the last box or into a new box.
    fn plain(&mut self, end: TextSize) {
        let part = Part::new(self.at, end);
        self.at = end;
        if self.source.is_blank(part) {
            return;
        }
        let span = self.source.span(part);
        let last = self.boxes.last_mut().filter(|last| last.kind == BoxKind::Run && last.exit == Exit::Next);
        match last.and_then(|last| last.head.last_mut()) {
            Some(text) => text.1 = span.1,
            None => self.boxes.push(FlowBox::new(BoxKind::Run, vec![span], Vec::new())),
        }
    }

    fn is_after(&self, kind: BoxKind) -> bool {
        self.boxes.last().is_some_and(|last| last.kind == kind)
    }

    /// Goes back to the brace before the place, so `})?` shows its brackets and the `?` stays at
    /// its call. A chain keeps its own brackets.
    fn back_to_brace(&mut self, statement: TextRange) {
        let before = self.source.text(Part::new(statement.start(), self.at));
        if before.ends_with('}') && !self.is_after(BoxKind::Chain) {
            self.at -= TextSize::of('}');
        }
    }

    /// Puts the text up to a place into the box of the closure before it: the other arguments of the
    /// call.
    fn finish_call(&mut self, end: TextSize) {
        let tail = self.source.span(Part::new(self.at, end));
        self.at = end;
        if let Some(lane) = self.boxes.last_mut().and_then(|last| last.lanes.last_mut()) {
            lane.tail.push(tail);
        }
    }

    fn leave(&mut self, exit: Exit) {
        if let Some(last) = self.boxes.last_mut() {
            last.exit = exit;
        }
    }
}

impl FlowBox {
    pub(super) fn new(kind: BoxKind, head: Vec<Span>, lanes: Vec<Lane>) -> FlowBox {
        FlowBox {
            kind,
            head,
            lanes,
            exit: Exit::Next,
            chains: Vec::new(),
        }
    }

    /// True when no path goes to the box after it.
    fn ends(&self) -> bool {
        match self.kind {
            BoxKind::Run | BoxKind::Chain | BoxKind::Closure | BoxKind::Scope => self.exit != Exit::Next,
            BoxKind::If | BoxKind::Match => self.lanes.len() > 1 && self.lanes.iter().all(|lane| lane.ends),
            BoxKind::Loop | BoxKind::Definition => false,
        }
    }
}

impl Lane {
    pub(super) fn new(label: &str, head: Vec<Span>, boxes: Vec<FlowBox>) -> Lane {
        Lane {
            label: label.to_string(),
            head,
            ends: boxes.last().is_some_and(FlowBox::ends),
            falls: false,
            boxes,
            tail: Vec::new(),
            chains: Vec::new(),
        }
    }
}

impl<'a> Boxes<'a> {
    pub(super) fn new(controls: &'a Controls<'a>) -> Boxes<'a> {
        Boxes {
            controls,
            code: controls.code,
            marks: Marks::default(),
            closures: HashMap::new(),
            boxed: HashSet::new(),
        }
    }

    /// Each function with a body on more than one line, by the line of its name.
    pub(super) fn functions(&mut self) -> BTreeMap<u32, FunctionFlow> {
        let by_line: BTreeMap<u32, SyntaxNode> = self
            .code
            .root
            .descendants()
            .filter_map(|node| Some((self.code.place(&node.kid(SyntaxKind::NAME)?).0, Self::definition(node)?)))
            .collect();
        by_line
            .into_iter()
            .filter_map(|(line, function)| Some((line, self.function(&function)?)))
            .collect()
    }

    /// The function that an item defines: the item, or the closure that is the value of a constant or
    /// of a field. A closure whose value is a closure has the body of the last one: `a => b => { … }`.
    fn definition(item: SyntaxNode) -> Option<SyntaxNode> {
        let inner = |closure: &SyntaxNode| closure.last_child().filter(|body| body.kind() == SyntaxKind::CLOSURE_EXPR);
        match item.kind() {
            SyntaxKind::FN => Some(item),
            SyntaxKind::CONST | SyntaxKind::STATIC | SyntaxKind::RECORD_FIELD => iter::successors(item.kid(SyntaxKind::CLOSURE_EXPR), inner).last(),
            _ => None,
        }
    }

    fn function(&mut self, function: &SyntaxNode) -> Option<FunctionFlow> {
        let source = &self.code.source;
        let body = Code::body(function).filter(|body| !source.one_line(body))?;
        self.boxed.clear();
        self.breaks(function);
        Some(FunctionFlow {
            body: source.spot(source.inside(&body).start),
            boxes: self.block(&body),
            inner_returns: self.returns(function),
        })
    }

    /// Marks each `return` of the function. The result is the line of each `return` that leaves
    /// a closure or an inner function with no box, from the first line.
    fn returns(&mut self, function: &SyntaxNode) -> Vec<u32> {
        let mut open: Vec<(SyntaxNode, bool)> = function.children().map(|kid| (kid, false)).collect();
        let (inner, own): (Vec<_>, Vec<_>) = iter::from_fn(|| {
            let (node, inner) = open.pop()?;
            let below = self.is_inner(&node).unwrap_or(inner);
            open.extend(node.children().map(|kid| (kid, below)));
            Some((node, inner))
        })
        .filter(|(node, _)| node.kind() == SyntaxKind::RETURN_EXPR)
        .partition(|(_, inner)| *inner);
        for (node, _) in &own {
            self.marks.set_return(node);
        }
        let mut lines: Vec<u32> = inner.iter().map(|(node, _)| self.code.place(node).0).collect();
        lines.sort_unstable();
        lines
    }

    /// True when a `return` in the node leaves only the node. `None`: the node does not change it.
    fn is_inner(&self, node: &SyntaxNode) -> Option<bool> {
        match node.kind() {
            SyntaxKind::FN | SyntaxKind::CLOSURE_EXPR => Some(!self.boxed.contains(node)),
            SyntaxKind::BLOCK_EXPR => node.has(SyntaxKind::ASYNC_KW).then_some(true),
            _ => None,
        }
    }

    /// The boxes of a block without its braces.
    pub(super) fn block(&mut self, block: &SyntaxNode) -> Vec<FlowBox> {
        let list = block.kid(SyntaxKind::STMT_LIST).unwrap_or_else(|| block.clone());
        self.run(&list.children().collect::<Vec<_>>(), self.code.source.inside(block))
    }

    /// The boxes of a part of the text with these statements or values.
    pub(super) fn run(&mut self, statements: &[SyntaxNode], part: Part) -> Vec<FlowBox> {
        let mut run = Run {
            source: &self.code.source,
            boxes: Vec::new(),
            at: part.start,
        };
        for statement in statements {
            self.statement(&mut run, statement, part.end);
        }
        run.plain(part.end);
        run.boxes
    }

    fn statement(&mut self, run: &mut Run, statement: &SyntaxNode, last: TextSize) {
        let range = statement.text_range();
        for control in self.controls.within(statement) {
            self.control(run, &control);
        }
        let rest = Part::new(run.at, range.end());
        let exit = self.exit_of(statement);
        let end = run.source.line_note(Part::new(run.at.max(range.end()), last));
        let has_box = run.at > range.start();
        let has_more = run.source.has_code(rest);
        if has_more {
            run.back_to_brace(range);
        }
        if has_box && run.is_after(BoxKind::Closure) && has_more {
            run.finish_call(end);
        }
        if !has_box || has_more && !run.is_after(BoxKind::Closure) {
            run.plain(end);
            run.leave(exit);
        } else if exit != Exit::Next && (run.is_after(BoxKind::Chain) || run.is_after(BoxKind::Closure)) {
            run.leave(Exit::Leaves);
        }
        run.at = run.at.max(range.end());
        run.plain(end);
    }

    /// Adds the box of a control expression. Its head has the comments above the statement.
    fn control(&mut self, run: &mut Run, control: &SyntaxNode) {
        let range = control.text_range();
        let made = Some(run.at)
            .filter(|at| *at <= range.start())
            .and_then(|at| self.control_box(control, at));
        run.at = made.as_ref().map_or(run.at, |_| run.source.end(control));
        run.boxes.extend(made);
    }

    /// How a statement, or the body of a case, leaves its box.
    pub(super) fn exit_of(&self, statement: &SyntaxNode) -> Exit {
        let value = statement.first_child().filter(|_| statement.kind() == SyntaxKind::EXPR_STMT);
        let value = value.unwrap_or_else(|| statement.clone());
        match value.kind() {
            SyntaxKind::RETURN_EXPR => Exit::Return,
            SyntaxKind::BREAK_EXPR if self.code.is_fall(&value) => Exit::Next,
            SyntaxKind::BREAK_EXPR => Exit::Break,
            SyntaxKind::CONTINUE_EXPR => Exit::Continue,
            kind if kind == THROW => Exit::Stop,
            _ if self.never_returns(&value) => Exit::Stop,
            _ => Exit::Next,
        }
    }

    /// True for a call that does not return. The signature of a function gives the type of its
    /// result. A macro has no signature, so the facts have the type of each call. A call in a library,
    /// or in a project with no facts, has no known type, so the names of the language decide.
    fn never_returns(&self, value: &SyntaxNode) -> bool {
        let (facts, stops) = (self.code.facts, self.code.lang.flow().stops);
        let is_never = |name: ast::NameRef| facts.never_returns(self.code.place(name.syntax()));
        match ast::Expr::cast(value.clone()) {
            Some(ast::Expr::MethodCallExpr(call)) => call.name_ref().is_some_and(is_never),
            Some(ast::Expr::CallExpr(call)) => match call.expr() {
                Some(ast::Expr::PathExpr(function)) => {
                    let name = Self::name(function.path());
                    name.is_some_and(|name| stops.contains(&name.text()) || is_never(name))
                }
                _ => false,
            },
            Some(ast::Expr::MacroExpr(call)) => {
                let stops = |name: ast::NameRef| stops.contains(&format!("{}!", name.text()).as_str());
                let is_known = facts.is_never(self.code.bytes(value));
                is_known.unwrap_or_else(|| Self::name(call.macro_call().and_then(|call| call.path())).is_some_and(stops))
            }
            _ => false,
        }
    }

    /// The last name of a path.
    fn name(path: Option<ast::Path>) -> Option<ast::NameRef> {
        path?.segment()?.name_ref()
    }
}
