//! The boxes of each function: runs of statements with the control expressions between them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::iter;

use semilla_syntax::rs::ast::HasName as _;
use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextRange, TextSize, ast};

use super::code::Code;
use super::controls::Controls;
use super::marks::Marks;
use super::source::{NodeExt as _, Part, Source};
use super::{BoxKind, Exit, FlowBox, FunctionFlow, Lane, Span};

/// The macros of the standard prelude with the result type `!`. They are only for a call whose
/// type is not known: a call in a library, or in a project with no facts.
const STOPS: [&str; 4] = ["panic", "unreachable", "todo", "unimplemented"];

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
        if self.source.text(part).trim_ascii().is_empty() {
            return;
        }
        let span = self.source.span(part);
        let last = self.boxes.last_mut().filter(|last| last.kind == BoxKind::Run && last.exit == Exit::Next);
        match last.and_then(|last| last.head.last_mut()) {
            Some(text) => text.1 = span.1,
            None => self.boxes.push(FlowBox::new(BoxKind::Run, vec![span], Vec::new())),
        }
    }

    fn is_after_chain(&self) -> bool {
        self.boxes.last().is_some_and(|last| last.kind == BoxKind::Chain)
    }

    /// Goes back to the brace before the place, so `})?` shows its brackets and the `?` stays at
    /// its call. A chain keeps its own brackets.
    fn back_to_brace(&mut self, statement: TextRange) {
        let before = self.source.text(Part::new(statement.start(), self.at));
        if before.ends_with('}') && !self.is_after_chain() {
            self.at -= TextSize::of('}');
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
            BoxKind::Run | BoxKind::Chain => self.exit != Exit::Next,
            BoxKind::If | BoxKind::Match => self.lanes.len() > 1 && self.lanes.iter().all(|lane| lane.ends),
            BoxKind::Loop | BoxKind::Closure | BoxKind::Definition => false,
        }
    }
}

impl Lane {
    pub(super) fn new(label: &str, head: Vec<Span>, boxes: Vec<FlowBox>) -> Lane {
        Lane {
            label: label.to_string(),
            head,
            ends: boxes.last().is_some_and(FlowBox::ends),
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
        let functions = self.code.root.descendants().filter_map(ast::Fn::cast);
        let by_line: BTreeMap<u32, ast::Fn> = functions
            .filter_map(|function| Some((self.code.place(function.name()?.syntax()).0, function)))
            .collect();
        by_line
            .into_iter()
            .filter_map(|(line, function)| Some((line, self.function(&function)?)))
            .collect()
    }

    fn function(&mut self, function: &ast::Fn) -> Option<FunctionFlow> {
        let body = function.body().filter(|body| !self.code.source.one_line(body.syntax()))?;
        self.boxed.clear();
        Some(FunctionFlow {
            body: self.code.source.spot(body.syntax().inside().start),
            boxes: self.block(body.syntax()),
            inner_returns: self.returns(function.syntax()),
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
        self.run(&list.children().collect::<Vec<_>>(), block.inside())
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
        if run.at <= range.start() || run.source.has_code(rest) {
            run.back_to_brace(range);
            run.plain(range.end());
            run.leave(exit);
        } else if run.is_after_chain() && exit != Exit::Next {
            run.leave(Exit::Leaves);
        }
        run.at = range.end();
        run.plain(run.source.line_note(Part::new(run.at, last)));
    }

    /// Adds the box of a control expression. Its head has the comments above the statement.
    fn control(&mut self, run: &mut Run, control: &SyntaxNode) {
        let range = control.text_range();
        let made = Some(run.at)
            .filter(|at| *at <= range.start())
            .and_then(|at| self.control_box(control, at));
        run.at = made.as_ref().map_or(run.at, |_| range.end());
        run.boxes.extend(made);
    }

    /// How a statement, or the body of a case, leaves its box.
    pub(super) fn exit_of(&self, statement: &SyntaxNode) -> Exit {
        let value = statement.first_child().filter(|_| statement.kind() == SyntaxKind::EXPR_STMT);
        let value = value.unwrap_or_else(|| statement.clone());
        match value.kind() {
            SyntaxKind::RETURN_EXPR => Exit::Return,
            SyntaxKind::BREAK_EXPR => Exit::Break,
            SyntaxKind::CONTINUE_EXPR => Exit::Continue,
            _ if self.never_returns(&value) => Exit::Stop,
            _ => Exit::Next,
        }
    }

    /// True for a call with the result type `!`. The signature of a function gives the type. A
    /// macro has no signature, so the facts have the type of each call.
    fn never_returns(&self, value: &SyntaxNode) -> bool {
        let facts = self.code.facts;
        let is_never = |name: ast::NameRef| facts.never_returns(self.code.place(name.syntax()));
        match ast::Expr::cast(value.clone()) {
            Some(ast::Expr::MethodCallExpr(call)) => call.name_ref().is_some_and(is_never),
            Some(ast::Expr::CallExpr(call)) => match call.expr() {
                Some(ast::Expr::PathExpr(function)) => Self::name(function.path()).is_some_and(is_never),
                _ => false,
            },
            Some(ast::Expr::MacroExpr(call)) => {
                let stops = |name: ast::NameRef| STOPS.iter().any(|stop| name.text() == *stop);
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
