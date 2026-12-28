//! The parts of a statement that get a box of their own, and the calls of a method chain.

use std::collections::HashMap;
use std::iter;

use semilla_syntax::lang::ELEMENT;
use semilla_syntax::rs::ast::HasArgList as _;
use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, TextSize, ast};

use super::code::Code;
use super::source::{NodeExt as _, Part, ROW, Step};

/// A chain with this count of bytes or fewer gets no box, unless a call in it has a box.
const SHORT_CHAIN: u32 = 26;

pub(super) struct Controls<'a> {
    pub(super) code: &'a Code<'a>,
    /// Each method call that shows.
    links: HashMap<SyntaxNode, Link>,
    /// Each chain that can have a box, by its last expression.
    chains: HashMap<SyntaxNode, Chain>,
}

/// One call of a method chain.
pub(super) struct Link {
    pub(super) call: ast::MethodCallExpr,
    pub(super) arguments: Vec<ast::Expr>,
    /// True when the call runs its closure one time for each item.
    pub(super) each: bool,
    pub(super) content: Option<Content>,
}

/// The part of a call that has rows of its own.
pub(super) struct Content {
    pub(super) rows: Rows,
    /// True when a control expression in the closure has a box.
    has_box: bool,
}

pub(super) enum Rows {
    /// The body of the closure of the call.
    Body(SyntaxNode),
    /// The arguments of a call with no closure.
    Arguments(Vec<SyntaxNode>),
}

#[derive(Clone, Copy)]
struct Chain {
    /// The count of the calls before the first call with a lane.
    skip: usize,
    has_box: bool,
}

impl Link {
    pub(super) fn closure(&self) -> Option<&ast::ClosureExpr> {
        self.arguments.iter().rev().find_map(|argument| match argument {
            ast::Expr::ClosureExpr(closure) => Some(closure),
            _ => None,
        })
    }

    /// The place after the value: the dot, or the sign that a language has in place of it, `?.` or
    /// `->`.
    pub(super) fn start(&self) -> TextSize {
        let node = self.call.syntax();
        let dot = node.solid().nth(1);
        dot.map_or(node.text_range().end(), |dot| dot.text_range().start())
    }

    /// `a.extend(xs.iter()…)` is not a chain: only its argument is. So the arguments of a call
    /// with no closure do not count.
    fn has_box(&self) -> bool {
        self.content.as_ref().is_some_and(|content| content.has_box)
    }

    fn works(&self) -> bool {
        self.each && !self.arguments.is_empty() || self.closure().is_some()
    }
}

impl<'a> Controls<'a> {
    pub(super) fn new(code: &'a Code<'a>) -> Controls<'a> {
        let mut controls = Controls {
            code,
            links: HashMap::new(),
            chains: HashMap::new(),
        };
        let parts: Vec<SyntaxNode> = code.root.descendants().filter(Self::is_link).collect();
        // A chain depends on the chains in its arguments, and these come later in the text.
        parts.into_iter().rev().for_each(|part| controls.add(part));
        controls
    }

    fn add(&mut self, part: SyntaxNode) {
        let link = self.link(&part);
        self.links.extend(link.map(|link| (part.clone(), link)));
        let chain = self.chain(&part);
        self.chains.extend(chain.map(|chain| (part, chain)));
    }

    /// True for an expression that continues a chain.
    pub(super) fn is_link(node: &SyntaxNode) -> bool {
        matches!(node.kind(), SyntaxKind::METHOD_CALL_EXPR | SyntaxKind::TRY_EXPR | SyntaxKind::AWAIT_EXPR) && !Code::is_scope(node)
    }

    fn link(&self, node: &SyntaxNode) -> Option<Link> {
        let call = ast::MethodCallExpr::cast(node.clone()).filter(|_| !self.code.is_quiet(node))?;
        let each = call
            .name_ref()
            .is_some_and(|name| self.code.facts.runs_for_each_item(self.code.place(name.syntax())));
        let arguments = call.arg_list().map_or_else(Vec::new, |list| list.args().collect());
        let link = Link {
            call,
            arguments,
            each,
            content: None,
        };
        let content = match link.closure().and_then(Code::closure_body) {
            Some(body) => self.closure_content(&link, &body),
            None => self.argument_content(&link),
        };
        Some(Link { content, ..link })
    }

    fn closure_content(&self, link: &Link, body: &SyntaxNode) -> Option<Content> {
        let is_open = self.code.is_open(body);
        let has_box = is_open || !self.within(body).is_empty();
        let long = body.text_range().end() - link.start() > TextSize::new(ROW.into());
        let own_rows = body.kind() != SyntaxKind::BLOCK_EXPR && (has_box || long || !self.code.source.one_line(body));
        (is_open || own_rows).then(|| Content {
            rows: Rows::Body(body.clone()),
            has_box,
        })
    }

    fn argument_content(&self, link: &Link) -> Option<Content> {
        let arguments: Vec<SyntaxNode> = link.arguments.iter().map(|argument| argument.syntax().clone()).collect();
        let open = arguments
            .iter()
            .flat_map(|argument| self.within(argument))
            .any(|control| !self.code.source.one_line(&control));
        open.then_some(Content {
            rows: Rows::Arguments(arguments),
            has_box: false,
        })
    }

    /// The calls of a chain from the first to the last, and the expression before them.
    fn spine(&self, end: &SyntaxNode) -> (Vec<&Link>, Option<SyntaxNode>) {
        let parts: Vec<SyntaxNode> = iter::successors(Some(end.clone()), |part| part.first_child().filter(|_| Self::is_link(part))).collect();
        let links = parts.iter().rev().filter_map(|part| self.links.get(part)).collect();
        (links, parts.into_iter().next_back())
    }

    /// The calls of a chain that get a lane.
    pub(super) fn calls(&self, end: &SyntaxNode) -> Vec<&Link> {
        let skip = self.chains.get(end).map_or(0, |chain| chain.skip);
        self.spine(end).0.split_off(skip)
    }

    fn chain(&self, end: &SyntaxNode) -> Option<Chain> {
        let (links, source) = self.spine(end);
        let first = links.iter().position(|link| link.has_box() || link.works())?;
        let skip = if links[first].works() {
            Self::start_of_iterator(&links, first)
        } else {
            first
        };
        // A box in a call above the lanes, or in the source: the statement shows that box and not the chain.
        let other = links[..skip].iter().any(|link| link.content.is_some()) || source.is_some_and(|source| !self.within(&source).is_empty());
        (!other).then(|| Chain {
            skip,
            has_box: links.iter().any(|link| link.has_box()),
        })
    }

    /// The iterator starts before its first closure: `iter()`, `copied()`.
    fn start_of_iterator(links: &[&Link], first: usize) -> usize {
        let start = first - links[..first].iter().rev().take_while(|link| link.each).count();
        let source = links[..start].last().filter(|link| links[first].each && link.arguments.is_empty());
        start - usize::from(source.is_some())
    }

    /// The outermost expressions of a statement that get a box.
    pub(super) fn within(&self, statement: &SyntaxNode) -> Vec<SyntaxNode> {
        statement.walk(|node| self.step(node, statement))
    }

    fn step(&self, node: &SyntaxNode, statement: &SyntaxNode) -> Step {
        let source = &self.code.source;
        if self.shows_chain(node, statement) {
            return Step::Take;
        }
        let has_parts = node.kind() == SyntaxKind::LET_STMT && self.is_usable(node);
        if source.one_line(node) && !has_parts && source.short(node) {
            return Step::Skip;
        }
        match node.kind() {
            SyntaxKind::FN if node != statement => Step::Skip,
            _ if self.is_usable(node) => Step::Take,
            // A closure in an element of JSX stays in the element.
            kind if kind == SyntaxKind::FN || kind == ELEMENT => Step::Skip,
            _ => Step::Enter,
        }
    }

    /// A chain gets lanes when one of its closures has a box, or when it is the value of the
    /// statement and is long.
    fn shows_chain(&self, end: &SyntaxNode, statement: &SyntaxNode) -> bool {
        let source = &self.code.source;
        let range = end.text_range();
        let rest = Part::new(range.end(), statement.text_range().end());
        let long = || range.len() > TextSize::new(SHORT_CHAIN) && (!source.one_line(end) || !source.short(end));
        self.chains
            .get(end)
            .is_some_and(|chain| chain.has_box || !source.has_code(rest) && long())
    }

    /// True when a branch has lines of its own. A branch with braces on one line makes the decision a
    /// value: `if a { 1 } else { 2 }`. A branch with no braces is a statement.
    fn has_open_branch(&self, node: &SyntaxNode) -> bool {
        let blocks = Code::branches(node).flat_map(|branch| Code::then(&branch).into_iter().chain(Code::otherwise(&branch)));
        let blocks: Vec<SyntaxNode> = blocks.collect();
        let is_open = |block: &SyntaxNode| self.code.is_open(block);
        let is_statement = |block: &SyntaxNode| is_open(block) || !self.code.source.is_brace(block.braces()[0]);
        blocks.iter().any(is_open) && blocks.iter().all(is_statement)
    }

    /// True for a control expression that has its braces on their own lines.
    fn is_usable(&self, node: &SyntaxNode) -> bool {
        match node.kind() {
            SyntaxKind::MATCH_EXPR => self.code.has_open_cases(node),
            SyntaxKind::LET_STMT => Code::named_closure(node).is_some() || node.has(SyntaxKind::LET_ELSE),
            SyntaxKind::IF_EXPR => self.has_open_branch(node),
            SyntaxKind::CLOSURE_EXPR => {
                let body = ast::ClosureExpr::cast(node.clone()).and_then(|closure| Code::closure_body(&closure));
                body.is_some_and(|body| self.code.is_open(&body) || body.kind() != SyntaxKind::BLOCK_EXPR && !self.within(&body).is_empty())
            }
            SyntaxKind::FOR_EXPR | SyntaxKind::WHILE_EXPR | SyntaxKind::LOOP_EXPR | SyntaxKind::FN => {
                Code::body(node).is_some_and(|body| self.code.is_open(&body))
            }
            _ => Code::is_scope(node) && Code::scope_parts(node).first().is_some_and(|body| self.code.is_open(body)),
        }
    }
}
