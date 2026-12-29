//! The three properties of the origins of a file whose result equals the new tree:
//! - one answer: each token and each plain comment unit of the new tree has an old place or a
//!   statement (a statement number of 0 is no answer);
//! - two ways agree: the map from new to old and the map from old to new are inverse (a copy
//!   adds new tokens with no image back), and each old token with no image has a statement
//!   that removes it, or is a trailing `,` that the compare does not count;
//! - node images agree: the fate and the origin of each node of the image map agree with the
//!   origins of its tokens, and no element pair is lost to a token that a statement writes.

use std::collections::BTreeSet;

use crate::imagemap::{Fate, Node, NodeMap, Origin};
use crate::origins::{Carrier, Origins, TokenFate, Unit};
use crate::pairs::{At, Kind};
use crate::trace::{Carry, Prov};

/// The origin properties of a file whose result equals the new tree, with the counts of the
/// tokens and plain comment units of the files of the new tree that the check reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginProperties {
    /// The count of the tokens and the plain comment units.
    pub tokens: usize,
    /// The count of those with an old place.
    pub old: usize,
    /// The count of the others: text that a statement writes, and a free `,`.
    pub made: usize,
    /// Each one has exactly one answer. The error names the kind of the first one with none.
    pub one_answer: Result<(), String>,
    /// The two maps agree. The error names the kind of the first token that breaks it.
    pub two_ways: Result<(), String>,
    /// The image map agrees with the origins. The error names the kind of the first node.
    pub node_images: Result<(), String>,
}

impl OriginProperties {
    /// The line `origins: tokens N; old N; made N; one answer: yes|no; two ways agree: yes|no;
    /// node images agree: yes|no`, and for a failure the kind of the first failing token or node.
    #[must_use]
    pub fn line(&self) -> String {
        let says = |result: &Result<(), String>| if result.is_ok() { "yes" } else { "no" };
        let failure = [&self.one_answer, &self.two_ways, &self.node_images]
            .into_iter()
            .find_map(|result| result.as_ref().err())
            .map_or_else(String::new, |kind| format!("; first failure: {kind}"));
        format!(
            "origins: tokens {}; old {}; made {}; one answer: {}; two ways agree: {}; node images agree: {}{failure}",
            self.tokens,
            self.old,
            self.made,
            says(&self.one_answer),
            says(&self.two_ways),
            says(&self.node_images)
        )
    }
}

impl Origins<'_> {
    /// Each unit of each file of one side (`true`: old) that the check reads.
    fn all_units(&self, old: bool) -> Vec<(&str, Unit)> {
        let sources = if old { &self.map().old } else { &self.map().new };
        sources
            .iter()
            .flat_map(|(file, src)| {
                let toks = (0..src.tokens.toks.len()).map(|i| (false, i));
                let units = (0..self.units(old, file).len()).map(|u| (true, u));
                toks.chain(units).map(move |unit| (file.as_str(), unit))
            })
            .collect()
    }

    /// A unit for a failure: a comment unit or a token, with its side, its file, and its line.
    fn kind(&self, old: bool, file: &str, (comment, i): Unit) -> String {
        let token = self.token(old, file, (comment, i));
        let shown = self.source(old, file).map(|src| {
            let line = src.tokens.line(token.bytes.0);
            let what = if comment { "comment unit" } else { "token" };
            let text = src.tokens.text[token.bytes.0..token.bytes.1].lines().next().unwrap_or_default();
            format!("the {what} `{text}` at {} {file}:{line}", if old { "old" } else { "new" })
        });
        shown.unwrap_or_default()
    }

    pub(crate) fn properties(&self, nodes: &NodeMap) -> OriginProperties {
        let news = self.all_units(false);
        let provs: Vec<Prov> = news.iter().map(|(file, unit)| self.prov(file, *unit)).collect();
        let old = provs.iter().filter(|prov| matches!(prov, Prov::Old { .. })).count();
        let one_answer = news
            .iter()
            .zip(&provs)
            .find(|(_, prov)| **prov == Prov::Made(0))
            .map_or(Ok(()), |((file, unit), _)| Err(self.kind(false, file, *unit)));
        OriginProperties {
            tokens: news.len(),
            old,
            made: news.len() - old,
            one_answer,
            two_ways: self.two_ways(&news, &provs),
            node_images: self.node_images(nodes),
        }
    }

    /// The new to old map and the old to new map agree.
    fn two_ways(&self, news: &[(&str, Unit)], provs: &[Prov]) -> Result<(), String> {
        news.iter().zip(provs).try_for_each(|((file, unit), prov)| match prov {
            Prov::Old { file: old, index, carry } if !matches!(carry, Carry::Copy(_)) => {
                let back = self.image(old, (unit.0, *index));
                (back == Some(((*file).to_string(), unit.1)))
                    .then_some(())
                    .ok_or_else(|| self.kind(false, file, *unit))
            }
            _ => Ok(()),
        })?;
        self.all_units(true).iter().try_for_each(|(file, unit)| {
            let fine = match self.image(file, *unit) {
                Some((new, n)) => {
                    matches!(self.prov(&new, (unit.0, n)), Prov::Old { file: old, index, .. } if old == *file && index == unit.1)
                }
                None => self.removed_or_free(file, *unit),
            };
            fine.then_some(()).ok_or_else(|| self.kind(true, file, *unit))
        })
    }

    /// An old unit with no image: a statement removes it, or it is a free separator.
    fn removed_or_free(&self, file: &str, unit: Unit) -> bool {
        let src = &self.map().old[file];
        match self.fate(file, unit) {
            TokenFate::Removed(stmt) => stmt != 0,
            TokenFate::Free => !unit.0 && src.is_separator(unit.1),
            TokenFate::New { .. } => false,
        }
    }

    /// The fate and the origin of each node agree with the origins of its tokens.
    fn node_images(&self, nodes: &NodeMap) -> Result<(), String> {
        let label = |node: &Node| format!("a node of the kind {:?}", node.kind);
        nodes
            .old
            .iter()
            .try_for_each(|(node, fate)| self.old_node_agrees(node, fate).then_some(()).ok_or_else(|| label(node)))?;
        nodes.new.iter().try_for_each(|(node, origin)| {
            (self.new_node_agrees(node, origin) || Origins::as_owner(nodes, node, origin))
                .then_some(())
                .ok_or_else(|| label(node))
        })?;
        self.element_pairs_agree()?;
        self.moved_pairs_agree()
    }

    /// A pair "moved" agrees with the origins of its tokens: each old token that it takes into
    /// its new element (a token with an image of its own, not a trailing `,`) is moved or copied
    /// by a statement, not kept.
    fn moved_pairs_agree(&self) -> Result<(), String> {
        let pairs = self.pairs;
        pairs.records.iter().filter(|record| record.kind == Kind::Moved).try_for_each(|record| {
            let ([(ofile, o)], [(nfile, n)]) = (record.old.as_slice(), record.new.as_slice()) else {
                return Ok(());
            };
            let (el, new) = (&pairs.old_els[ofile].list[*o], &pairs.new_els[nfile].list[*n]);
            let counted = |k: usize| !matches!(pairs.map.toks[nfile].0[k], Prov::Free);
            let own =
                |t: &usize| matches!(&pairs.map.images[ofile].0[*t], Some((file, k)) if file == nfile && new.lo <= *k && *k < new.hi && counted(*k));
            let agrees = |t: usize| match self.fate(ofile, (false, t)) {
                TokenFate::New { carrier, file_move, .. } => carrier != Carrier::Kept || file_move.is_some(),
                TokenFate::Removed(_) | TokenFate::Free => true,
            };
            (el.lo..el.hi)
                .filter(own)
                .all(agrees)
                .then_some(())
                .ok_or_else(|| format!("a moved pair of the kind {:?}", el.kind))
        })
    }

    /// No pair is lost to a written token: when a move holds a whole old element in a hole, and a
    /// unit removes that element, no token that the move carries out of it lands directly in a
    /// new element that a unit adds. The image of the old element is the new element that holds
    /// the images of its tokens that stay, also when an inner statement writes its first token.
    fn element_pairs_agree(&self) -> Result<(), String> {
        let pairs = self.pairs;
        let added: BTreeSet<&At> = pairs
            .records
            .iter()
            .filter(|record| record.kind == Kind::Added)
            .flat_map(|record| &record.new)
            .collect();
        let removed = pairs
            .records
            .iter()
            .filter(|record| record.kind == Kind::Removed)
            .flat_map(|record| &record.old);
        let lost = |(file, o): &At| {
            let els = &pairs.old_els[file];
            let el = &els.list[*o];
            (el.lo..el.hi).filter(|i| els.at_tok(*i) == Some(*o)).any(|i| {
                let image = self.image(file, (false, i));
                let moved = |(nfile, n): &(String, usize)| matches!(self.prov(nfile, (false, *n)), Prov::Old { carry: Carry::Move(_), .. });
                image.filter(moved).is_some_and(|(nfile, n)| {
                    let new = pairs.new_els[&nfile].at_tok(n).map(|at| (nfile.clone(), at));
                    new.is_some_and(|at| added.contains(&at))
                })
            })
        };
        removed
            .into_iter()
            .find(|at| pairs.moved_whole(at) && lost(at))
            .map_or(Ok(()), |(file, o)| {
                Err(format!("an element of the kind {:?}", pairs.old_els[file].list[*o].kind))
            })
    }

    /// A body that is no image and has the origin of its owner: the smallest new node with a
    /// body that holds it.
    fn as_owner(nodes: &NodeMap, node: &Node, origin: &Origin) -> bool {
        let holds = |other: &&(Node, Origin)| {
            other.0.kind.has_body() && other.0.file == node.file && other.0.bytes.0 <= node.bytes.0 && node.bytes.1 <= other.0.bytes.1
        };
        let owner = nodes.new.iter().filter(holds).min_by_key(|(other, _)| other.bytes.1 - other.bytes.0);
        node.kind == crate::imagemap::NodeKind::Body && owner.is_some_and(|(_, own)| own == origin)
    }

    /// The token range of a node of one side.
    fn toks_of(&self, old: bool, node: &Node) -> (usize, usize) {
        self.source(old, &node.file)
            .map_or((0, 0), |src| src.tokens.range_of(node.bytes.0, node.bytes.1))
    }

    /// The images of the tokens of an old node.
    fn images_of(&self, node: &Node) -> Vec<(String, usize)> {
        let (lo, hi) = self.toks_of(true, node);
        (lo..hi).filter_map(|i| self.image(&node.file, (false, i))).collect()
    }

    /// True when a new token is inside a new node.
    fn holds(&self, node: &Node, (file, n): &(String, usize)) -> bool {
        let (lo, hi) = self.toks_of(false, node);
        *file == node.file && lo <= *n && *n < hi
    }

    /// An image holds a token image of its node when the node has one in that file, or a
    /// statement writes each token of the image (an extract takes the old tokens away); a removed
    /// node names at least one statement, and each one removes, carries, or holds in a hole a
    /// token or a comment of it; an inlined function has a token
    /// image in the node that it goes into.
    fn old_node_agrees(&self, node: &Node, fate: &Fate) -> bool {
        let images = self.images_of(node);
        match fate {
            Fate::Image(image) => {
                let mut in_file = images.iter().filter(|(file, _)| *file == image.file).peekable();
                let (lo, hi) = self.toks_of(false, image);
                let written = (lo..hi).all(|n| !matches!(self.prov(&image.file, (false, n)), Prov::Old { .. }));
                written || in_file.peek().is_none() || in_file.any(|at| self.holds(image, at))
            }
            Fate::Inlined { into, .. } => images.iter().any(|at| self.holds(into, at)),
            Fate::Removed(stmts) => {
                let (lo, hi) = self.toks_of(true, node);
                let units = self.units(true, &node.file).iter().enumerate();
                let comments = units
                    .filter(|(_, (a, b))| node.bytes.0 <= *a && *b <= node.bytes.1)
                    .map(|(u, _)| (true, u));
                let fates: Vec<TokenFate> = (lo..hi)
                    .map(|i| (false, i))
                    .chain(comments)
                    .map(|unit| self.fate(&node.file, unit))
                    .collect();
                let held = |stmt: &usize| (lo..hi).any(|i| self.map().hole_owner(&node.file, i, false) == *stmt);
                let named = |stmt: &usize| {
                    let by_fate = fates.iter().any(|fate| match fate {
                        TokenFate::Removed(by) => by == stmt,
                        TokenFate::New { carrier, .. } => carrier.statement() == Some(*stmt),
                        TokenFate::Free => false,
                    });
                    by_fate || held(stmt)
                };
                !stmts.is_empty() && stmts.iter().all(named)
            }
        }
    }

    /// An added node names at least one statement, and each one writes, carries, or holds in a
    /// hole a token of it; a copy holds a
    /// token that its `copy` repeats from its source; an extract holds a token that its
    /// statement moves out of its source.
    fn new_node_agrees(&self, node: &Node, origin: &Origin) -> bool {
        let (lo, hi) = self.toks_of(false, node);
        let provs: Vec<Prov> = (lo..hi).map(|i| self.prov(&node.file, (false, i))).collect();
        let from = |source: &Node, file: &str, index: usize| {
            let (a, b) = self.toks_of(true, source);
            source.file == file && a <= index && index < b
        };
        match origin {
            Origin::Image(_) => true,
            Origin::Added(stmts) => {
                !stmts.is_empty()
                    && stmts.iter().all(|stmt| {
                        provs.iter().any(|prov| match prov {
                            Prov::Made(by) => by == stmt,
                            Prov::Old { file, index, carry } => {
                                Carrier::of(*carry).statement() == Some(*stmt) || self.map().hole_owner(file, *index, false) == *stmt
                            }
                            Prov::Free => false,
                        })
                    })
            }
            Origin::Copy { source, statement } => provs
                .iter()
                .any(|prov| matches!(prov, Prov::Old { file, index, carry: Carry::Copy(by) } if by == statement && from(source, file, *index))),
            Origin::Extracted { from: source, statement } => provs
                .iter()
                .any(|prov| matches!(prov, Prov::Old { file, index, carry: Carry::Move(by) } if by == statement && from(source, file, *index))),
        }
    }
}
