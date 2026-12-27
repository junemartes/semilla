//! The fate of each old node and the origin of each new node of the image map.
//!
//! The rules of one old node that is no body give a claim on a new node: the pair of its list
//! element, the node whose head is the image of its head (the first token after its attributes
//! and its docs), or the smallest node that holds
//! each image of its tokens. When old nodes claim one new node, the claim of the stronger rule
//! wins (head, then pair, then hold); for two claims of one rule, the old node at the nesting
//! depth of the new node wins. So the outer of two nested closures keeps its image when a
//! statement removes the inner one. Each other claimer has no image: its statements remove it.
//! A body follows its owner. When several bodies lose their owners and claim the same
//! destination, the smallest source body keeps that image.

use std::collections::{BTreeMap, BTreeSet};

use crate::imagemap::{Fate, Found, Node, NodeKind, NodeMap, Origin, Side};
use crate::pairs::{At, Kind, Pairs};
use crate::trace::{Carry, Map, Prov};

/// The rule that gives a claim, from the strongest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    Head,
    Pair,
    Holds,
}

/// A claim of an old node on a new node, or the fate of an old node with no claim.
type Claim<'a> = Result<(&'a Found, Rule), Fate>;

impl Pairs {
    /// The image map of the files of the token map.
    pub(crate) fn node_map(&self) -> NodeMap {
        let (old, new) = (Side::of(&self.map.old), Side::of(&self.map.new));
        let records = self.records_by_old();
        let fates = Fates {
            pairs: self,
            old: &old,
            new: &new,
            records: &records,
        };
        let olds: Vec<&Found> = old.nodes.values().flatten().collect();
        let owners = fates.resolve(
            olds.iter()
                .copied()
                .filter(|found| found.node.kind != NodeKind::Body)
                .map(|found| (found, fates.claim(found))),
        );
        let claimed = owners
            .values()
            .filter_map(|fate| match fate {
                Fate::Image(node) => Some(node),
                _ => None,
            })
            .collect();
        let bodies = fates.resolve(
            olds.iter()
                .copied()
                .filter(|found| found.node.kind == NodeKind::Body)
                .map(|found| (found, fates.body_claim(found, (&owners, &claimed)))),
        );
        let mut resolved = owners;
        resolved.extend(bodies);
        let fates: Vec<_> = olds
            .into_iter()
            .map(|found| (found.node.clone(), resolved.remove(&found.node).expect("each old node has a fate")))
            .collect();
        let images: BTreeMap<&Node, &Node> = fates
            .iter()
            .filter_map(|(node, fate)| match fate {
                Fate::Image(image) => Some((image, node)),
                Fate::Removed(_) | Fate::Inlined { .. } => None,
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

    /// The origin of a new node that is no image: a copy, an extract, or the statements that
    /// write or carry a token of it outside the nodes in it that are images (`image`). A body
    /// that is no image has the origin of its owner when an extract makes the owner, or when no
    /// statement writes or carries a token of the body (the old code of a hole becomes the body
    /// of a new closure).
    fn origin(&self, found: &Found, (old, new): (&Side, &Side), image: &impl Fn(&Node) -> bool) -> Origin {
        let file = &found.node.file;
        let provs = &self.map.toks[file].0[found.toks.0..found.toks.1];
        let owner = (found.node.kind == NodeKind::Body)
            .then(|| found.syntax.parent())
            .flatten()
            .and_then(|parent| new.of_syntax(file, &parent, NodeMap::kind_of(parent.kind())?))
            .map(|owner| self.origin(owner, (old, new), image));
        let extract = owner.clone().filter(|origin| matches!(origin, Origin::Extracted { .. }));
        let copied = provs.get(found.head - found.toks.0).and_then(|prov| match prov {
            Prov::Old {
                file,
                index,
                carry: Carry::Copy(stmt),
            } => Some((old.at(&(file.clone(), *index), found.node.kind)?, *stmt)),
            _ => None,
        });
        let copy = copied.map(|(source, statement)| Origin::Copy {
            source: source.node.clone(),
            statement,
        });
        let origin = extract
            .or(copy)
            .or_else(|| Pairs::extracted(found, provs, old))
            .unwrap_or_else(|| Pairs::added(found, provs, (new, image, &self.map)));
        match (origin, owner) {
            (Origin::Added(stmts), Some(owner)) if stmts.is_empty() && !matches!(owner, Origin::Image(_)) => owner,
            (origin, _) => origin,
        }
    }

    /// A node whose head a statement writes, and which holds old tokens that the same
    /// statement moves (an extract), comes from the smallest old node with a body that holds the
    /// first of those tokens.
    fn extracted(found: &Found, provs: &[Prov], old: &Side) -> Option<Origin> {
        let Some(Prov::Made(statement)) = provs.get(found.head - found.toks.0).filter(|_| found.node.kind != NodeKind::Body) else {
            return None;
        };
        let from = provs.iter().find_map(|prov| match prov {
            Prov::Old {
                file,
                index,
                carry: Carry::Move(stmt),
            } if stmt == statement && *statement != 0 => old.smallest(&[&(file.clone(), *index)], NodeKind::has_body),
            _ => None,
        })?;
        Some(Origin::Extracted {
            from: from.node.clone(),
            statement: *statement,
        })
    }

    /// The statements that write or carry a token of a new node outside the images in it (the body
    /// of a `const` is around the closure that is its value, not in it); when none does, the
    /// statements whose edits hold its old tokens in a hole (the node comes out of the input of a
    /// macro call).
    fn added(found: &Found, provs: &[Prov], (new, image, map): (&Side, &impl Fn(&Node) -> bool, &Map)) -> Origin {
        let around = |other: &Found| other.node.kind == NodeKind::Body && other.syntax == found.syntax;
        let inner: Vec<(usize, usize)> = new.nodes[&found.node.file]
            .iter()
            .filter(|other| found.toks.0 <= other.toks.0 && other.toks.1 <= found.toks.1 && !around(other) && image(&other.node))
            .map(|other| other.toks)
            .collect();
        let own = |k: &usize| !inner.iter().any(|(lo, hi)| *lo <= found.toks.0 + k && found.toks.0 + k < *hi);
        let mut stmts: Vec<usize> = provs
            .iter()
            .enumerate()
            .filter(|(k, _)| own(k))
            .filter_map(|(_, prov)| match prov {
                Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
                prov => Pairs::carrier(prov),
            })
            .collect();
        if stmts.is_empty() {
            let olds = provs.iter().filter_map(|prov| match prov {
                Prov::Old { file, index, .. } => Some((file, *index)),
                Prov::Made(_) | Prov::Free => None,
            });
            stmts = olds
                .map(|(file, index)| map.hole_owner(file, index, false))
                .filter(|stmt| *stmt != 0)
                .collect();
        }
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

impl<'a> Fates<'a> {
    /// One source wins each destination. Among bodies that lose their owner, the smallest
    /// body that holds the surviving tokens wins. Other nodes use the depth of the image.
    fn resolve(&self, claims: impl Iterator<Item = (&'a Found, Claim<'a>)>) -> BTreeMap<Node, Fate> {
        let claims: Vec<_> = claims.collect();
        let winners = claims
            .iter()
            .enumerate()
            .filter_map(|(i, (found, claim))| {
                claim.as_ref().ok().map(|(image, rule)| {
                    let distance = if found.node.kind == NodeKind::Body {
                        found.toks.1 - found.toks.0
                    } else {
                        found.depth.abs_diff(image.depth)
                    };
                    (&image.node, (*rule, distance, i))
                })
            })
            .fold(BTreeMap::new(), |mut winners: BTreeMap<&Node, (Rule, usize, usize)>, (image, key)| {
                winners.entry(image).and_modify(|best| *best = (*best).min(key)).or_insert(key);
                winners
            });
        claims
            .iter()
            .enumerate()
            .map(|(i, (found, claim))| {
                let fate = match claim {
                    Ok((image, _)) if winners.get(&image.node).is_some_and(|best| best.2 == i) => Fate::Image(image.node.clone()),
                    Ok(_) => self.removed(found),
                    Err(fate) => fate.clone(),
                };
                (found.node.clone(), fate)
            })
            .collect()
    }

    /// The claim of an old node that is no body: an inlined function has none, an element of a
    /// group has none, else the new node whose head is the image of its head, else a list element
    /// with a pair of one old and one new element claims the new element, else a removed element
    /// has none, else the node claims by its tokens.
    fn claim(&self, found: &'a Found) -> Claim<'a> {
        if let Some(fate) = self.inlined(found) {
            return Err(fate);
        }
        let file = &found.node.file;
        let els = &self.pairs.old_els[file];
        let around = std::iter::successors(els.at_tok(found.toks.0), |e| els.list[*e].parent);
        let element = around.filter(|e| els.list[*e].node.as_ref() == Some(&found.syntax)).last();
        let record = element
            .and_then(|e| self.records.get(&(file.clone(), e)))
            .map(|i| &self.pairs.records[*i]);
        let head = || self.head(found).map(|image| (image, Rule::Head));
        match record {
            Some(record) if record.old.len() == 1 && record.new.len() == 1 => {
                let n = &record.new[0];
                let syntax = self.pairs.new_els[&n.0].list[n.1].node.as_ref();
                let image = || {
                    syntax
                        .and_then(|syntax| self.new.of_syntax(&n.0, syntax, found.node.kind))
                        .map(|image| (image, Rule::Pair))
                };
                head().or_else(image).ok_or_else(|| self.removed(found))
            }
            Some(record) if !record.new.is_empty() => Err(self.removed(found)),
            Some(record) => head().ok_or_else(|| Fate::Removed(record.stmts.iter().copied().filter(|stmt| *stmt != 0).collect())),
            None => head().or_else(|| self.holds(found)).ok_or_else(|| self.removed(found)),
        }
    }

    /// A function whose body text is a hole of an edit outside the function (an `inline`) goes
    /// into the smallest new node with a body that holds each image of the tokens of its body.
    fn inlined(&self, found: &Found) -> Option<Fate> {
        let file = &found.node.file;
        let src = &self.pairs.map.old[file];
        NodeMap::body_of(&found.syntax).filter(|_| found.node.kind == NodeKind::Fn)?;
        let (open, close) = src.body_braces(found.toks)?;
        let inner = (src.tokens.toks[open].end, src.tokens.toks[close].start);
        let outside = |start: usize, end: usize| end <= found.node.bytes.0 || found.node.bytes.1 <= start;
        let (_, _, statement, _) = self
            .pairs
            .map
            .edits
            .get(file)?
            .iter()
            .find(|(start, end, _, holes)| outside(*start, *end) && holes.contains(&inner))?;
        let images: Vec<&At> = self.pairs.map.images[file].0[open + 1..close].iter().flatten().collect();
        let into = self.new.smallest(&images, NodeKind::has_body)?;
        Some(Fate::Inlined {
            into: into.node.clone(),
            statement: *statement,
        })
    }

    /// The fate of a body by the fate of its owner: the body of the image of the owner. When the
    /// owner has no image, the smallest new body that holds each image of its tokens and whose
    /// owner is no image (the body gets a new owner: a function becomes a closure), else the
    /// statements that remove it.
    fn body_claim(&self, found: &'a Found, (owners, claimed): (&BTreeMap<Node, Fate>, &BTreeSet<&Node>)) -> Claim<'a> {
        let owner = found.syntax.parent().and_then(|parent| {
            let kind = NodeMap::kind_of(parent.kind())?;
            owners.get(&self.old.of_syntax(&found.node.file, &parent, kind)?.node)
        });
        let body = |node: &Node| {
            let owner = self.new.nodes[&node.file].iter().find(|other| other.node == *node)?;
            let syntax = NodeMap::body_of(&owner.syntax)?;
            self.new.of_syntax(&node.file, &syntax, NodeKind::Body)
        };
        match owner {
            Some(Fate::Image(node)) => body(node).map(|image| (image, Rule::Pair)).ok_or_else(|| self.removed(found)),
            Some(fate @ Fate::Inlined { .. }) => Err(fate.clone()),
            _ => self
                .holds(found)
                .filter(|(image, _)| {
                    let owner = image
                        .syntax
                        .parent()
                        .and_then(|parent| self.new.of_syntax(&image.node.file, &parent, NodeMap::kind_of(parent.kind())?));
                    owner.is_some_and(|owner| !claimed.contains(&owner.node))
                })
                .ok_or_else(|| self.removed(found)),
        }
    }

    /// The new node of the same kind whose head is the image of the head of the node (the first
    /// token after its attributes and its docs).
    fn head(&self, found: &Found) -> Option<&'a Found> {
        let first = self.pairs.map.images[&found.node.file].0.get(found.head).cloned().flatten();
        first.and_then(|head| self.new.at(&head, found.node.kind))
    }

    /// The smallest new node of the same kind that holds each image of the tokens.
    fn holds(&self, found: &Found) -> Option<(&'a Found, Rule)> {
        let images: Vec<&At> = self.pairs.map.images[&found.node.file].0[found.toks.0..found.toks.1]
            .iter()
            .flatten()
            .collect();
        self.new
            .smallest(&images, |kind| kind == found.node.kind)
            .map(|image| (image, Rule::Holds))
    }

    /// The statements that remove a token of the node. When no statement removes a token, the
    /// statements that move its tokens away remove it, else the statements whose edits hold its
    /// tokens in a hole (the node goes into the input of a macro call, where it is no node).
    fn removed(&self, found: &Found) -> Fate {
        let file = &found.node.file;
        let range = found.toks.0..found.toks.1;
        let deleters = self.pairs.map.deleters[file].0[range.clone()].iter().flatten().copied();
        let mut stmts: Vec<usize> = deleters.filter(|stmt| *stmt != 0).collect();
        if stmts.is_empty() {
            let images = self.pairs.map.images[file].0[range.clone()].iter().flatten();
            stmts = images.filter_map(|(new, n)| Pairs::carrier(&self.pairs.map.toks[new].0[*n])).collect();
        }
        if stmts.is_empty() {
            stmts = range
                .map(|i| self.pairs.map.hole_owner(file, i, false))
                .filter(|stmt| *stmt != 0)
                .collect();
        }
        stmts.sort_unstable();
        stmts.dedup();
        Fate::Removed(stmts)
    }
}
