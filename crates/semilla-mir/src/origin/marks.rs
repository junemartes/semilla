//! The marks of the printer: a word before and after each node of an expansion (design 117).
//!
//! The printer of the compiler calls the hook before and after each expression, pattern,
//! block, item, and associated item, and after each name. The hook adds a block comment: `/*<N*/`
//! before the node and `/*N>*/` after it, where `N` is the index of the node in the table of
//! nodes. A name has only the mark after it. A comment is trivia for each parser of Rust, so the
//! marked text parses as the text with no marks.
//!
//! A region is the code of one expansion: it starts at a node whose span has a syntax context of
//! an expansion that no open region has, and it ends with that node. Each node inside a region
//! gets marks, also a node whose span is the source (a copy of an argument). A node outside each
//! region gets no mark.
//!
//! A node with the context of the source and the exact byte range of the call site of an
//! expansion is the output of that expansion: after the expansion, the tree has no macro call, so
//! no node is a copy of a call. A built-in macro gives such a node: `line!()` gives a literal
//! with the span of the outermost call.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::ControlFlow;

use rustc_ast::NodeId;
use rustc_ast::visit::{self, AssocCtxt, Visitor};
use rustc_span::hygiene::LocalExpnId;
use rustc_span::{BytePos, ExpnId, Span};

use crate::pretty::{AnnNode, PpAnn, State};

/// The kind of a node that the hook of the printer gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Expr,
    Pat,
    Block,
    Item,
    /// An item of an impl, of a trait, or of an `extern` block.
    Sub,
    /// A name: an identifier or a lifetime.
    Ident,
}

impl Kind {
    /// The code of the kind in the record.
    pub(super) fn code(self) -> &'static str {
        match self {
            Kind::Expr => "e",
            Kind::Pat => "p",
            Kind::Block => "b",
            Kind::Item => "i",
            Kind::Sub => "s",
            Kind::Ident => "n",
        }
    }
}

/// One marked node, as the printer gives it.
pub(super) struct Node {
    pub(super) kind: Kind,
    pub(super) span: Span,
    /// The expansion of the innermost region that has the node.
    pub(super) region: ExpnId,
    /// True if the node starts its region.
    pub(super) root: bool,
    /// The mark of the first node of the innermost region that has this node inside it, but
    /// not the region that this node starts.
    pub(super) outer: Option<usize>,
}

/// A node that the printer prints now.
struct Frame {
    kind: Kind,
    id: NodeId,
    marker: Option<usize>,
    /// The expansion of the region that this node starts.
    opens: Option<ExpnId>,
}

/// The expansion of each call site in the source, by the byte range of the call. Two expansions
/// with one call site (a derive and the derives of its list) keep the first one: the compiler
/// makes an outer expansion before the expansions inside it.
#[derive(Default)]
pub(super) struct Calls(HashMap<(BytePos, BytePos), ExpnId>);

impl Calls {
    /// Each local expansion of the crate with its data. The compiler gives no count of the
    /// expansions: a new empty expansion has the next index, and an expansion with no data (an
    /// empty one) has the root hash.
    pub(super) fn new() -> Self {
        let end = LocalExpnId::fresh_empty();
        let mut calls = HashMap::new();
        (1..end.as_u32())
            .map(LocalExpnId::from_u32)
            .map(LocalExpnId::to_expn_id)
            .filter(|expn| !expn.expn_hash().is_root())
            .map(|expn| (expn, expn.expn_data().call_site))
            .filter(|(_, call)| !call.is_dummy() && !call.from_expansion())
            .for_each(|(expn, call)| {
                calls.entry((call.lo(), call.hi())).or_insert(expn);
            });
        Calls(calls)
    }

    /// The expansion of a node: the expansion of its syntax context, or for a node with the
    /// context of the source, the expansion whose call site has the range of the node.
    fn of(&self, span: Span) -> ExpnId {
        let expn = span.ctxt().outer_expn();
        if expn != ExpnId::root() {
            return expn;
        }
        self.0.get(&(span.lo(), span.hi())).copied().unwrap_or(expn)
    }
}

/// The state of the walk of the printer.
#[derive(Default)]
pub(super) struct Walk {
    calls: Calls,
    frames: Vec<Frame>,
    pub(super) nodes: Vec<Node>,
    /// The count of the names from an expansion outside each region.
    pub(super) loose: usize,
}

impl Walk {
    /// The expansion of the innermost open region.
    fn region(&self) -> Option<ExpnId> {
        self.frames.iter().rev().find_map(|frame| frame.opens)
    }

    /// The mark of the first node of the innermost open region.
    fn outer(&self) -> Option<usize> {
        self.frames
            .iter()
            .rev()
            .find(|frame| frame.opens.is_some())
            .and_then(|frame| frame.marker)
    }

    fn push(&mut self, kind: Kind, span: Span, region: ExpnId, root: bool) -> usize {
        let outer = self.outer();
        self.nodes.push(Node {
            kind,
            span,
            region,
            root,
            outer,
        });
        self.nodes.len() - 1
    }

    /// The printer starts a node: its marker, if it is in a region.
    fn enter(&mut self, kind: Kind, id: NodeId, span: Span) -> Option<usize> {
        let expn = self.calls.of(span);
        let opens = expn != ExpnId::root() && !self.frames.iter().any(|frame| frame.opens == Some(expn));
        let region = if opens { Some(expn) } else { self.region() };
        let marker = region.map(|region| self.push(kind, span, region, opens));
        self.frames.push(Frame {
            kind,
            id,
            marker,
            opens: opens.then_some(expn),
        });
        marker
    }

    /// The printer ends a node: the marker of its start. A frame above it is a node whose end
    /// the printer does not give.
    fn leave(&mut self, kind: Kind, id: NodeId) -> Option<usize> {
        let at = self.frames.iter().rposition(|frame| frame.kind == kind && frame.id == id)?;
        self.frames.truncate(at + 1);
        self.frames.pop().and_then(|frame| frame.marker)
    }

    /// The printer ends a name.
    fn ident(&mut self, span: Span) -> Option<usize> {
        let Some(region) = self.region() else {
            self.loose += usize::from(span.from_expansion());
            return None;
        };
        Some(self.push(Kind::Ident, span, region, false))
    }
}

/// The hook of the printer.
pub(super) struct Marks {
    /// The span of each associated item and each item of an `extern` block: the printer gives
    /// only its id.
    subs: HashMap<NodeId, Span>,
    pub(super) walk: RefCell<Walk>,
}

impl Marks {
    pub(super) fn new(items: &[&rustc_ast::Item], calls: Calls) -> Self {
        let mut subs = Subs(HashMap::new());
        for item in items {
            subs.visit_item(item);
        }
        Marks {
            subs: subs.0,
            walk: RefCell::new(Walk { calls, ..Walk::default() }),
        }
    }

    fn key(&self, node: &AnnNode<'_>) -> Option<(Kind, NodeId, Span)> {
        match node {
            AnnNode::Expr(expr) => Some((Kind::Expr, expr.id, expr.span)),
            AnnNode::Pat(pat) => Some((Kind::Pat, pat.id, pat.span)),
            AnnNode::Block(block) => Some((Kind::Block, block.id, block.span)),
            AnnNode::Item(item) => Some((Kind::Item, item.id, item.span)),
            AnnNode::SubItem(id) => self.subs.get(id).map(|span| (Kind::Sub, *id, *span)),
            AnnNode::Ident(_) | AnnNode::Name(_) | AnnNode::Crate(_) => None,
        }
    }
}

impl PpAnn for Marks {
    fn pre(&self, state: &mut State<'_>, node: AnnNode<'_>) {
        let marker = self.key(&node).and_then(|(kind, id, span)| self.walk.borrow_mut().enter(kind, id, span));
        if let Some(marker) = marker {
            state.s.word(format!(" /*<{marker}*/"));
        }
    }

    fn post(&self, state: &mut State<'_>, node: AnnNode<'_>) {
        let marker = match &node {
            AnnNode::Ident(ident) => self.walk.borrow_mut().ident(ident.span),
            _ => self.key(&node).and_then(|(kind, id, _)| self.walk.borrow_mut().leave(kind, id)),
        };
        if let Some(marker) = marker {
            state.s.word(format!(" /*{marker}>*/"));
        }
    }
}

/// The walk that finds the span of each associated item.
struct Subs(HashMap<NodeId, Span>);

impl<'a> Visitor<'a> for Subs {
    fn visit_assoc_item(&mut self, item: &'a rustc_ast::AssocItem, ctxt: AssocCtxt) {
        self.0.insert(item.id, item.span);
        visit::walk_assoc_item(self, item, ctxt);
    }

    fn visit_foreign_item(&mut self, item: &'a rustc_ast::ForeignItem) {
        self.0.insert(item.id, item.span);
        visit::walk_item(self, item);
    }
}

/// The walk that finds a node from an expansion in an item.
pub(super) struct Expanded<'c>(pub(super) &'c Calls);

impl Expanded<'_> {
    fn at(&self, span: Span) -> ControlFlow<()> {
        if self.0.of(span) == ExpnId::root() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    }

    /// True if the item has a node or a name from an expansion.
    pub(super) fn has(&mut self, item: &rustc_ast::Item) -> bool {
        self.visit_item(item).is_break()
    }
}

impl<'a> Visitor<'a> for Expanded<'_> {
    type Result = ControlFlow<()>;

    fn visit_ident(&mut self, ident: &'a rustc_span::Ident) -> Self::Result {
        if ident.span.from_expansion() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn visit_item(&mut self, item: &'a rustc_ast::Item) -> Self::Result {
        self.at(item.span)?;
        visit::walk_item(self, item)
    }

    fn visit_expr(&mut self, expr: &'a rustc_ast::Expr) -> Self::Result {
        self.at(expr.span)?;
        visit::walk_expr(self, expr)
    }

    fn visit_pat(&mut self, pat: &'a rustc_ast::Pat) -> Self::Result {
        self.at(pat.span)?;
        visit::walk_pat(self, pat)
    }

    fn visit_ty(&mut self, ty: &'a rustc_ast::Ty) -> Self::Result {
        self.at(ty.span)?;
        visit::walk_ty(self, ty)
    }
}
