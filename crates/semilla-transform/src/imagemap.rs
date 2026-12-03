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
//! - Else the image is the new node of the same kind that starts at the image of its first
//!   token, else the smallest new node of the same kind that holds each image of its tokens.
//! - A new node that is no image is made by a `copy` when its first token is copied (its source
//!   is the old node of the same kind there), else the statements that write its tokens add it.

use std::collections::BTreeMap;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, ast};

use crate::pairs::{At, Kind, Pairs};
use crate::source::Source;
use crate::trace::{Carry, Prov};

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
}

/// The image map of the files that the check reads: each old node with its fate and each new
/// node with its origin, in the order of the files and of the nodes.
#[derive(Clone, Debug, Default)]
pub struct NodeMap {
    pub old: Vec<(Node, Fate)>,
    pub new: Vec<(Node, Origin)>,
}

/// A node with its syntax node and its token range.
struct Found {
    node: Node,
    syntax: SyntaxNode,
    toks: (usize, usize),
}

/// The nodes of each file of one side, by file and first token.
struct Side {
    nodes: BTreeMap<String, Vec<Found>>,
}

impl Side {
    fn of(sources: &BTreeMap<String, Source>) -> Side {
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
                    syntax,
                }
            })
            .collect()
    }

    /// The node of a kind that starts at a token.
    fn at(&self, (file, tok): &At, kind: NodeKind) -> Option<&Found> {
        self.nodes.get(file)?.iter().find(|found| found.node.kind == kind && found.toks.0 == *tok)
    }

    /// The node of a kind with a syntax node.
    fn of_syntax(&self, file: &str, syntax: &SyntaxNode, kind: NodeKind) -> Option<&Found> {
        self.nodes
            .get(file)?
            .iter()
            .find(|found| found.node.kind == kind && found.syntax == *syntax)
    }
}

impl NodeMap {
    fn kind_of(kind: SyntaxKind) -> Option<NodeKind> {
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
    fn body_of(node: &SyntaxNode) -> Option<SyntaxNode> {
        let function = || ast::Fn::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let closure = || ast::ClosureExpr::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let constant = || ast::Const::cast(node.clone())?.body().map(|body| body.syntax().clone());
        let fixed = || ast::Static::cast(node.clone())?.body().map(|body| body.syntax().clone());
        function().or_else(closure).or_else(constant).or_else(fixed)
    }
}

impl Pairs {
    /// The image map of the files of the token map.
    pub(crate) fn node_map(&self) -> NodeMap {
        let (old, new) = (Side::of(&self.map.old), Side::of(&self.map.new));
        let records = self.records_by_old();
        let fates: Vec<(Node, Fate)> = old
            .nodes
            .values()
            .flatten()
            .map(|found| {
                let fate = Fates {
                    pairs: self,
                    old: &old,
                    new: &new,
                    records: &records,
                }
                .fate(found);
                (found.node.clone(), fate)
            })
            .collect();
        let images: BTreeMap<&Node, &Node> = fates
            .iter()
            .filter_map(|(node, fate)| match fate {
                Fate::Image(image) => Some((image, node)),
                Fate::Removed(_) => None,
            })
            .collect();
        let origins = new
            .nodes
            .values()
            .flatten()
            .map(|found| {
                let origin = images.get(&found.node).map_or_else(
                    || self.origin(found, (&old, &new), &|node: &Node| images.contains_key(node)),
                    |source| Origin::Image((*source).clone()),
                );
                (found.node.clone(), origin)
            })
            .collect();
        NodeMap { old: fates, new: origins }
    }

    /// The index of each record of one old element and one new element by its old element,
    /// and of each removed element or group element; a copy names no image.
    fn records_by_old(&self) -> BTreeMap<At, usize> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.kind != Kind::Copied)
            .flat_map(|(i, record)| record.old.iter().map(move |at| (at.clone(), i)))
            .collect()
    }

    /// The origin of a new node that is no image: a copy, or the statements that write or carry
    /// a token of it outside the nodes in it that are images (`image`).
    fn origin(&self, found: &Found, (old, new): (&Side, &Side), image: &impl Fn(&Node) -> bool) -> Origin {
        let file = &found.node.file;
        let provs = &self.map.toks[file].0[found.toks.0..found.toks.1];
        let inner: Vec<(usize, usize)> = new.nodes[file]
            .iter()
            .filter(|other| found.toks.0 <= other.toks.0 && other.toks.1 <= found.toks.1 && image(&other.node))
            .map(|other| other.toks)
            .collect();
        let own = |k: &usize| !inner.iter().any(|(lo, hi)| *lo <= found.toks.0 + k && found.toks.0 + k < *hi);
        let copied = provs.first().and_then(|prov| match prov {
            Prov::Old {
                file,
                index,
                carry: Carry::Copy(stmt),
            } => Some((old.at(&(file.clone(), *index), found.node.kind)?, *stmt)),
            _ => None,
        });
        if let Some((source, statement)) = copied {
            return Origin::Copy {
                source: source.node.clone(),
                statement,
            };
        }
        let mut stmts: Vec<usize> = provs
            .iter()
            .enumerate()
            .filter(|(k, _)| own(k))
            .filter_map(|(_, prov)| match prov {
                Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
                prov => Pairs::carrier(prov),
            })
            .collect();
        stmts.sort_unstable();
        stmts.dedup();
        Origin::Added(stmts)
    }
}

/// The inputs of the fate of an old node.
struct Fates<'a> {
    pairs: &'a Pairs,
    old: &'a Side,
    new: &'a Side,
    records: &'a BTreeMap<At, usize>,
}

impl Fates<'_> {
    fn fate(&self, found: &Found) -> Fate {
        let file = &found.node.file;
        if found.node.kind == NodeKind::Body {
            return self.body_fate(found);
        }
        let els = &self.pairs.old_els[file];
        let element = els.list.iter().position(|el| el.node.as_ref() == Some(&found.syntax));
        let record = element
            .and_then(|e| self.records.get(&(file.clone(), e)))
            .map(|i| &self.pairs.records[*i]);
        match record {
            Some(record) if record.old.len() == 1 && record.new.len() == 1 => {
                let n = &record.new[0];
                let syntax = self.pairs.new_els[&n.0].list[n.1].node.as_ref();
                let image = syntax.and_then(|syntax| self.new.of_syntax(&n.0, syntax, found.node.kind));
                image.map_or_else(|| self.removed(found), |image| Fate::Image(image.node.clone()))
            }
            Some(record) => Fate::Removed(record.stmts.iter().copied().filter(|stmt| *stmt != 0).collect()),
            None => self.by_tokens(found),
        }
    }

    /// The body of the image of the owner.
    fn body_fate(&self, found: &Found) -> Fate {
        let owner = found.syntax.parent().and_then(|parent| {
            let kind = NodeMap::kind_of(parent.kind())?;
            self.old.of_syntax(&found.node.file, &parent, kind)
        });
        let image = owner.map(|owner| self.fate(owner));
        let body = |node: &Node| {
            let owner = self.new.nodes[&node.file].iter().find(|other| other.node == *node)?;
            let syntax = NodeMap::body_of(&owner.syntax)?;
            self.new.of_syntax(&node.file, &syntax, NodeKind::Body)
        };
        match image {
            Some(Fate::Image(node)) => body(&node).map_or_else(|| self.removed(found), |body| Fate::Image(body.node.clone())),
            _ => self.removed(found),
        }
    }

    /// The new node of the same kind at the image of the first token, else the smallest one
    /// that holds each image of its tokens.
    fn by_tokens(&self, found: &Found) -> Fate {
        let images: Vec<&(String, usize)> = self.pairs.map.images[&found.node.file].0[found.toks.0..found.toks.1]
            .iter()
            .flatten()
            .collect();
        let first = self.pairs.map.images[&found.node.file].0.get(found.toks.0).cloned().flatten();
        let at_head = first.and_then(|head| self.new.at(&head, found.node.kind));
        let holds = || {
            let (file, _) = images.first()?;
            let all = |other: &&Found| images.iter().all(|(f, tok)| f == file && other.toks.0 <= *tok && *tok < other.toks.1);
            self.new
                .nodes
                .get(file)?
                .iter()
                .filter(|other| other.node.kind == found.node.kind)
                .filter(all)
                .min_by_key(|other| other.toks.1 - other.toks.0)
        };
        at_head
            .or_else(holds)
            .map_or_else(|| self.removed(found), |image| Fate::Image(image.node.clone()))
    }

    /// The statements that remove a token of the node.
    fn removed(&self, found: &Found) -> Fate {
        let mut stmts: Vec<usize> = self.pairs.map.deleters[&found.node.file].0[found.toks.0..found.toks.1]
            .iter()
            .flatten()
            .copied()
            .filter(|stmt| *stmt != 0)
            .collect();
        stmts.sort_unstable();
        stmts.dedup();
        Fate::Removed(stmts)
    }
}

impl NodeMap {
    /// The property of the map: the image of an old node has its kind and is a new node of the
    /// map, no two old nodes have one image, and a new node names an old node as its source only
    /// when it is the image of that node. The error names the first node that breaks it.
    ///
    /// # Errors
    /// The first node that breaks the property, with its fate or its origin.
    pub fn one_to_one(&self) -> Result<(), String> {
        let news: BTreeMap<&Node, &Origin> = self.new.iter().map(|(node, origin)| (node, origin)).collect();
        let olds: BTreeMap<&Node, &Fate> = self.old.iter().map(|(node, fate)| (node, fate)).collect();
        let mut seen: BTreeMap<&Node, &Node> = BTreeMap::new();
        self.old.iter().try_for_each(|(node, fate)| {
            let Fate::Image(image) = fate else {
                return Ok(());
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
            _ => Ok(()),
        })
    }
}
