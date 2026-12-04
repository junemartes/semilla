//! The image of each node of an accepted file, as data for the compiled level.
//!
//! The definition: each node of the old tree that no statement removes has exactly one image
//! in the new tree: the node that the statements make from it (kept, moved, renamed, changed,
//! wrapped, or the element of a kept run). A node is an item or a body that the compiled level
//! knows: a function, a closure, a constant, a static, an impl, a module, and the body of a
//! function, a closure, a constant, or a static. The rules, in this order:
//! - A body is the body of the image of its owner.
//! - A list element with a pair of one old and one new element (kept, changed, or moved) has the
//!   new element as its image. A removed element and an element of a group have none: the
//!   statements of the unit remove it.
//! - Else the image is the new node of the same kind whose head is the image of its head (the
//!   first token after its attributes and its docs: a doc can move to a different node), else
//!   the smallest new node of the same kind that holds each image of its tokens.
//! - Of old nodes with one image, the stronger rule wins, then the nesting depth of the new node
//!   (see `imagefate`).
//! - A function that an `inline` removes has no image: it goes into the node of its call.
//! - A new node that is no image is made by a `copy` when its head is copied (its source is
//!   the old node of the same kind there), by an extract when the statement that writes its
//!   head moves old code into it, else the statements that write its tokens add it.

use std::collections::BTreeMap;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, ast};

use crate::pairs::At;
use crate::source::Source;

/// The kind of a node of the image map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeKind {
    Fn,
    Closure,
    Const,
    Static,
    Impl,
    Module,
    /// The body of a function, a closure, a constant, or a static.
    Body,
}

/// A node of one tree.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    /// The path of the file, relative to the root of the tree.
    pub file: String,
    /// The byte range of the syntax node in the text of the file (with its attributes and docs).
    pub bytes: (usize, usize),
    /// The line of the first byte and the line of the last byte, from 1.
    pub lines: (usize, usize),
    pub kind: NodeKind,
}

/// What the statements make of an old node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// The image of the node in the new tree.
    Image(Node),
    /// The statements that remove the node (or replace it in a group), by number.
    Removed(Vec<usize>),
    /// A function that an `inline` removes: the new node that its body goes into (the smallest
    /// new node with a body that holds each image of its body), and the statement.
    Inlined { into: Node, statement: usize },
}

/// Where a new node comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The old node whose image the node is.
    Image(Node),
    /// The statements that add the node, by number.
    Added(Vec<usize>),
    /// A node that a `copy` makes: its source and the statement.
    Copy { source: Node, statement: usize },
    /// A node that an extract makes: the old node with a body that its moved code comes from,
    /// and the statement.
    Extracted { from: Node, statement: usize },
}

/// The image map of the files that the check reads: each old node with its fate and each new
/// node with its origin, in the order of the files and of the nodes.
#[derive(Clone, Debug, Default)]
pub struct NodeMap {
    pub old: Vec<(Node, Fate)>,
    pub new: Vec<(Node, Origin)>,
}

/// A node with its syntax node, its token range, and the count of its ancestors of its kind.
pub(crate) struct Found {
    pub(crate) node: Node,
    pub(crate) syntax: SyntaxNode,
    pub(crate) toks: (usize, usize),
    /// The first token after the attributes and the docs: the head of the node.
    pub(crate) head: usize,
    pub(crate) depth: usize,
}

/// The nodes of each file of one side, by file.
pub(crate) struct Side {
    pub(crate) nodes: BTreeMap<String, Vec<Found>>,
}

impl Side {
    pub(crate) fn of(sources: &BTreeMap<String, Source>) -> Side {
        let nodes = sources.iter().map(|(file, src)| (file.clone(), Side::file_nodes(file, src))).collect();
        Side { nodes }
    }

    fn file_nodes(file: &str, src: &Source) -> Vec<Found> {
        src.root
            .descendants()
            .flat_map(|syntax| {
                let own = NodeMap::kind_of(syntax.kind()).map(|kind| (syntax.clone(), kind));
                let body = NodeMap::body_of(&syntax).map(|body| (body, NodeKind::Body));
                own.into_iter().chain(body)
            })
            .map(|(syntax, kind)| {
                let range = syntax.text_range();
                let bytes = (usize::from(range.start()), usize::from(range.end()));
                Found {
                    node: Node {
                        file: file.to_string(),
                        bytes,
                        // A node of these kinds has at least one byte, so its last byte is `end - 1`.
                        lines: (src.tokens.line(bytes.0), src.tokens.line(bytes.1.saturating_sub(1))),
                        kind,
                    },
                    toks: src.tokens.range_of(bytes.0, bytes.1),
                    head: src.tokens.index_at(Side::head_byte(&syntax)),
                    depth: syntax.ancestors().skip(1).filter(|up| up.kind() == syntax.kind()).count(),
                    syntax,
                }
            })
            .collect()
    }

    /// The first byte of a node after its attributes and its docs. An attribute or a doc can
    /// move to a different node, so it does not name the node.
    fn head_byte(syntax: &SyntaxNode) -> usize {
        let skip = |kind: SyntaxKind| {
            matches!(
                kind,
                SyntaxKind::ATTR | SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT | SyntaxKind::WHITESPACE
            )
        };
        let head = syntax.children_with_tokens().find(|child| !skip(child.kind()));
        usize::from(head.map_or_else(|| syntax.text_range().start(), |child| child.text_range().start()))
    }

    /// The node of a kind whose head is a token.
    pub(crate) fn at(&self, (file, tok): &At, kind: NodeKind) -> Option<&Found> {
        self.nodes.get(file)?.iter().find(|found| found.node.kind == kind && found.head == *tok)
    }

    /// The node of a kind with a syntax node.
    pub(crate) fn of_syntax(&self, file: &str, syntax: &SyntaxNode, kind: NodeKind) -> Option<&Found> {
        self.nodes
            .get(file)?
            .iter()
            .find(|found| found.node.kind == kind && found.syntax == *syntax)
    }

    /// The smallest node of a kind that `kind` accepts and that holds each token of `images`
    /// (all in one file).
    pub(crate) fn smallest(&self, images: &[&At], kind: impl Fn(NodeKind) -> bool) -> Option<&Found> {
        let (file, _) = images.first()?;
        let all = |other: &&Found| images.iter().all(|(f, tok)| f == file && other.toks.0 <= *tok && *tok < other.toks.1);
        self.nodes
            .get(file)?
            .iter()
            .filter(|other| kind(other.node.kind))
            .filter(all)
            .min_by_key(|other| other.toks.1 - other.toks.0)
    }
}

impl NodeKind {
    /// A function, a closure, a constant, or a static: a node with a body.
    pub(crate) fn has_body(self) -> bool {
        matches!(self, NodeKind::Fn | NodeKind::Closure | NodeKind::Const | NodeKind::Static)
    }
}

impl NodeMap {
    pub(crate) fn kind_of(kind: SyntaxKind) -> Option<NodeKind> {
        match kind {
            SyntaxKind::FN => Some(NodeKind::Fn),
            SyntaxKind::CLOSURE_EXPR => Some(NodeKind::Closure),
            SyntaxKind::CONST => Some(NodeKind::Const),
            SyntaxKind::STATIC => Some(NodeKind::Static),
            SyntaxKind::IMPL => Some(NodeKind::Impl),
            SyntaxKind::MODULE => Some(NodeKind::Module),
            _ => None,
        }
    }

    /// The body of a function, a closure, a constant, or a static.
    pub(crate) fn body_of(node: &SyntaxNode) -> Option<SyntaxNode> {
        let function = || ast::Fn::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let closure = || ast::ClosureExpr::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let constant = || ast::Const::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let fixed = || ast::Static::cast(node.clone())?.body().map(|body| body.syntax().clone());
        function().or_else(closure).or_else(constant).or_else(fixed)
    }
}

impl NodeMap {
    /// The property of the map: the image of an old node has its kind and is a new node of the
    /// map, no two old nodes have one image, and a new node names an old node as its source only
    /// when it is the image of that node. The node that an inlined function goes into is a new
    /// node, and the source of an extract is an old node. The error names the first node that breaks it.
    ///
    /// # Errors
    /// The first node that breaks the property, with its fate or its origin.
    pub fn one_to_one(&self) -> Result<(), String> {
        let news: BTreeMap<&Node, &Origin> = self.new.iter().map(|(node, origin)| (node, origin)).collect();
        let olds: BTreeMap<&Node, &Fate> = self.old.iter().map(|(node, fate)| (node, fate)).collect();
        let mut seen: BTreeMap<&Node, &Node> = BTreeMap::new();
        self.old.iter().try_for_each(|(node, fate)| {
            let image = match fate {
                Fate::Image(image) => image,
                Fate::Inlined { into, .. } if !news.contains_key(into) => return Err(format!("{node:?} goes into {into:?}, which is no new node")),
                Fate::Inlined { .. } | Fate::Removed(_) => return Ok(()),
            };
            let back = news.get(image).copied();
            match seen.insert(image, node) {
                _ if image.kind != node.kind => Err(format!("{node:?} has an image of a different kind: {image:?}")),
                Some(other) => Err(format!("{node:?} and {other:?} have one image: {image:?}")),
                None if back != Some(&Origin::Image(node.clone())) => Err(format!("{node:?} has the image {image:?} with the origin {back:?}")),
                None => Ok(()),
            }
        })?;
        self.new.iter().try_for_each(|(node, origin)| match origin {
            Origin::Image(source) if olds.get(source).copied() != Some(&Fate::Image(node.clone())) => {
                Err(format!("{node:?} names {source:?}, whose fate is {:?}", olds.get(source)))
            }
            Origin::Extracted { from, .. } if !olds.contains_key(from) => Err(format!("{node:?} comes from {from:?}, which is no old node")),
            _ => Ok(()),
        })
    }
}
