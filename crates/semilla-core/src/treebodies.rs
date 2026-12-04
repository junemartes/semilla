//! [R140-1] [R148-1] The pairs of the bodies of a step with a tree intent file (design 140,
//! 148). The pairs of the checked mapping say which old body and which new body are one body:
//!
//! - the place of a body is the place of its item: the lines of the outermost macro call for a
//!   body that a macro makes, else the lines of the span of its definition, from the records of
//!   the driver;
//! - a body with a body of its name on the other side has the pair that shares lines with the
//!   two, the most lines over the two sides, then the smallest over the two sides, when it is
//!   the pair of one of the two on its own side;
//! - else the pair of a body on one side is the pair whose places on that side share the most
//!   lines with the place of the body; with two such pairs, the smaller one on that side, then
//!   the smaller one on both sides; with two of equal size, a pair that is not a copy;
//! - an old body and a new body of one crate and one kind (a function, a closure, a constant
//!   block, a constant or a static) are one body (a) when one pair holds the two and they have
//!   one identity after the name map of the definitions (the path, with no module path before
//!   an impl: the self type, the trait, and the name), else (b) when the image map of the
//!   library gives the node of the old body the node of the new body, else (c) when one pair
//!   holds exactly one old body and one new body of that crate and kind;
//! - a pair of a copy (its own pair and each pair inside its new places) holds no old body: an old
//!   body has its partner by the pairs that are not a copy, and a body of the copy is added;
//! - each other old body of a pair is removed, also when a new body of a different pair has its
//!   name; a new body with no old body is added. No rule pairs two bodies by the order of their
//!   places.
//!
//! Semilla's own rename rule and similarity rule do not pair the bodies of such a step. A body
//! with no place in the records, or with no pair at its place, keeps its name.

use std::collections::{BTreeMap, BTreeSet};

use crate::treeimages::{ImageIndex, NodeAt, NodeImages};
use crate::treejudge::{Lines, PairPlaces};

/// The end of the name that a removed old body gets in the rename map, so that no new body with
/// the same name pairs with it. A result of the compare names the body by its old name.
pub const REMOVED: &str = "::{removed by the intent file}";

/// A body of one side: the places of its item, the byte ranges of its body (a body that a macro
/// makes has none), the crate of its records, and true for the body of a constant or a static.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub places: Vec<Lines>,
    pub ranges: Vec<(String, (usize, usize))>,
    pub krate: String,
    pub value: bool,
}

/// The bodies of the two trees, each with the place of its item, the pairs of the mapping, the
/// image map of the library, and the name map of the definitions (an old path as the new tree
/// names it).
pub struct TreeBodies<'a, R> {
    pub pairs: &'a [PairPlaces],
    pub old: &'a BTreeMap<String, Body>,
    pub new: &'a BTreeMap<String, Body>,
    pub images: &'a NodeImages,
    pub rename: R,
}

/// The bodies of one side that one pair holds, in the order of their places.
type Held<'a> = BTreeMap<usize, Vec<(&'a Lines, &'a str)>>;

/// The partner of each old body that has one, and the new bodies that have a partner.
#[derive(Default)]
struct Joined<'a> {
    partner: BTreeMap<&'a str, &'a str>,
    taken: BTreeSet<&'a str>,
}

impl<'a> Joined<'a> {
    fn free(&self, old: &str, new: &str) -> bool {
        !self.partner.contains_key(old) && !self.taken.contains(new)
    }

    fn join(&mut self, old: &'a str, new: &'a str) {
        if self.free(old, new) {
            self.partner.insert(old, new);
            self.taken.insert(new);
        }
    }

    fn join_all(&mut self, found: Vec<(&'a str, &'a str)>) {
        for (old, new) in found {
            self.join(old, new);
        }
    }
}

impl Body {
    /// The kind of a body by its name: a closure or a constant block by the last segment, else a
    /// value (a constant or a static) or a function.
    fn kind<'n>(&self, name: &'n str) -> &'n str {
        let last = name.rsplit("::").next().unwrap_or(name);
        match last.split_once('#') {
            Some((kind, _)) if last.starts_with('{') => kind,
            _ if last.starts_with('{') => last,
            _ if self.value => "value",
            _ => "fn",
        }
    }

    /// The kinds of the nodes of the image map that the body can be.
    fn node_kinds(&self, name: &str) -> &'static [&'static str] {
        match self.kind(name) {
            "fn" => &["fn"],
            "{closure" => &["closure"],
            "value" => &["const", "static"],
            _ => &[],
        }
    }
}

impl<R: Fn(&str) -> String> TreeBodies<'_, R> {
    /// The rename map of the compare: each old body whose partner has a different name, and each
    /// removed old body of a pair whose name a new body has.
    #[must_use]
    pub fn renames(&self) -> BTreeMap<String, String> {
        let (old, new) = (self.held(self.old, self.new), self.held(self.new, self.old));
        let mut joined = Joined::default();
        self.by_identity(&old, &new, &mut joined);
        self.by_image(&old, &mut joined);
        self.by_unit(&old, &new, &mut joined);
        old.values()
            .flatten()
            .filter_map(|(_, from)| match joined.partner.get(from) {
                Some(to) => (from != to).then(|| ((*from).to_string(), (*to).to_string())),
                None => self.new.contains_key(*from).then(|| ((*from).to_string(), format!("{from}{REMOVED}"))),
            })
            .collect()
    }

    /// The crate and the kind of a body of one side.
    fn unit<'n>(bodies: &'n BTreeMap<String, Body>, name: &'n str) -> (&'n str, &'n str) {
        bodies.get(name).map_or(("", ""), |body| (body.krate.as_str(), body.kind(name)))
    }

    /// The identity of a body: its path (after the name map for an old body) in the form of the
    /// compiler for an impl at the root of its crate: an item of an inherent impl is `S::f`, an
    /// item of a trait impl is `<S as T>::f`. So the module path before an impl
    /// (`m::_::<impl S>::f`, `m::<impl T for S>::f`) is no part of the identity.
    fn identity(&self, name: &str, old: bool) -> String {
        let renamed = if old { (self.rename)(name) } else { name.to_string() };
        let Some(at) = renamed.find("::<impl ") else {
            return renamed;
        };
        let inner = &renamed[at + "::<impl ".len()..];
        let mut depth = 0usize;
        let end = inner.char_indices().find_map(|(at, c)| match c {
            '<' => {
                depth += 1;
                None
            }
            '>' if depth == 0 => Some(at),
            '>' => {
                depth -= 1;
                None
            }
            _ => None,
        });
        let Some(end) = end else {
            return renamed;
        };
        let rest = &inner[end + 1..];
        match inner[..end].split_once(" for ") {
            Some((of, own)) => format!("<{own} as {of}>{rest}"),
            None => format!("{}{rest}", &inner[..end]),
        }
    }

    /// (a) An old body and a new body of one pair, of one crate and kind, with one identity: one
    /// body when no other body of the pair has that identity.
    fn by_identity<'a>(&self, old: &Held<'a>, new: &Held<'a>, joined: &mut Joined<'a>) {
        let key = |old: bool, name: &str| {
            let (krate, kind) = TreeBodies::<R>::unit(if old { self.old } else { self.new }, name);
            (krate.to_string(), kind.to_string(), self.identity(name, old))
        };
        TreeBodies::<R>::one_to_one(old, new, joined, key);
    }

    /// The old body and the new body of each pair that are the only ones of their key in the
    /// pair, when neither has a partner.
    fn one_to_one<'a, K: Ord>(old: &Held<'a>, new: &Held<'a>, joined: &mut Joined<'a>, key: impl Fn(bool, &str) -> K) {
        let found: Vec<(&'a str, &'a str)> = old
            .iter()
            .flat_map(|(pair, bodies)| {
                let others = new.get(pair).map_or(&[][..], Vec::as_slice);
                let sides = bodies
                    .iter()
                    .map(|(_, name)| (true, *name))
                    .chain(others.iter().map(|(_, name)| (false, *name)));
                let mut by_key: BTreeMap<K, (Vec<&'a str>, Vec<&'a str>)> = BTreeMap::new();
                for (old, name) in sides {
                    let entry = by_key.entry(key(old, name)).or_default();
                    if old { entry.0.push(name) } else { entry.1.push(name) }
                }
                by_key
                    .into_values()
                    .filter_map(|(olds, news)| match (olds.as_slice(), news.as_slice()) {
                        ([from], [to]) => Some((*from, *to)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        joined.join_all(found);
    }

    /// (b) An old body of a pair and the new body of its crate and kind whose node is the image
    /// of the node of the old body.
    fn by_image<'a>(&'a self, old: &Held<'a>, joined: &mut Joined<'a>) {
        let index = self.images.index();
        let mut at_node: BTreeMap<(&NodeAt, &str, &str), Vec<&'a str>> = BTreeMap::new();
        let entries = self.new.iter().flat_map(|(name, body)| {
            TreeBodies::<R>::nodes(&index, false, name, body)
                .into_iter()
                .map(move |node| ((node, body.krate.as_str(), body.kind(name)), name.as_str()))
        });
        for (key, name) in entries {
            at_node.entry(key).or_default().push(name);
        }
        let found: Vec<(&'a str, &'a str)> = old
            .values()
            .flatten()
            .filter_map(|(_, from)| {
                let body = self.old.get(*from)?;
                let found: BTreeSet<&str> = TreeBodies::<R>::nodes(&index, true, from, body)
                    .into_iter()
                    .filter_map(|node| at_node.get(&(node, body.krate.as_str(), body.kind(from))))
                    .flatten()
                    .copied()
                    .collect();
                let mut found = found.into_iter();
                match (found.next(), found.next()) {
                    (Some(to), None) => Some((*from, to)),
                    _ => None,
                }
            })
            .collect();
        joined.join_all(found);
    }

    /// The nodes of a body on its side; on the old side, the images of its nodes.
    fn nodes<'i>(index: &'i ImageIndex<'_>, old: bool, name: &str, body: &Body) -> Vec<&'i NodeAt> {
        let kinds = body.node_kinds(name);
        body.ranges
            .iter()
            .filter_map(|(file, bytes)| {
                if old {
                    index.image(file, *bytes, kinds)
                } else {
                    index.node_of(false, file, *bytes, kinds)
                }
            })
            .collect()
    }

    /// (c) A pair that holds exactly one old body and one new body of one crate and kind: one
    /// body when neither has a partner.
    fn by_unit<'a>(&self, old: &Held<'a>, new: &Held<'a>, joined: &mut Joined<'a>) {
        TreeBodies::<R>::one_to_one(old, new, joined, |old, name| {
            let (krate, kind) = TreeBodies::<R>::unit(if old { self.old } else { self.new }, name);
            (krate.to_string(), kind.to_string())
        });
    }

    /// The bodies of one side by the index of their pair, each list in the order of the places.
    /// `others` has the bodies of the other side.
    fn held<'b>(&self, bodies: &'b BTreeMap<String, Body>, others: &BTreeMap<String, Body>) -> Held<'b> {
        let mut held: Held<'b> = BTreeMap::new();
        bodies
            .iter()
            .filter_map(|(name, body)| body.places.iter().min().map(|first| (name, &body.places, first)))
            .filter_map(|(name, places, first)| {
                let pair = others
                    .get(name)
                    .and_then(|other| self.joint_pair(places, &other.places))
                    .or_else(|| self.pair_of(places))?;
                Some((pair, first, name.as_str()))
            })
            .for_each(|(pair, first, name)| held.entry(pair).or_default().push((first, name)));
        held.into_iter()
            .map(|(pair, mut list)| {
                list.sort_unstable();
                (pair, list)
            })
            .collect()
    }

    /// [R143-9] The pair of a body and of the body with its name on the other side: the pair
    /// that shares lines with the two bodies, the most lines over the two sides, then the
    /// smallest over the two sides. The rank is the same for the two bodies, so they get one
    /// pair. `None` when no pair shares lines with both, or when the pair is the pair of neither
    /// body on its own side (a container of two items that swap their names).
    fn joint_pair(&self, places: &[Lines], other: &[Lines]) -> Option<usize> {
        let shared = |pair: &PairPlaces, own: &[Lines]| -> usize {
            pair.places
                .iter()
                .map(|place| own.iter().filter(|own| own.old == place.old).map(|own| own.shared(place)).sum::<usize>())
                .sum()
        };
        let size = |pair: &PairPlaces| pair.places.iter().map(|place| place.last.saturating_sub(place.first) + 1).sum::<usize>();
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| !pair.copy)
            .map(|(index, pair)| ((shared(pair, places), shared(pair, other)), size(pair), index))
            .filter(|((ours, theirs), _, _)| *ours > 0 && *theirs > 0)
            .max_by_key(|((ours, theirs), size, index)| (ours + theirs, std::cmp::Reverse(*size), std::cmp::Reverse(*index)))
            .map(|(_, _, index)| index)
            .filter(|index| [self.pair_of(places), self.pair_of(other)].contains(&Some(*index)))
    }

    /// The index of the pair of a body with these places (all on one side), or `None` when no
    /// pair shares a line with them.
    fn pair_of(&self, places: &[Lines]) -> Option<usize> {
        let rank = |pair: &PairPlaces| -> (usize, std::cmp::Reverse<usize>, std::cmp::Reverse<usize>, bool) {
            let ours: Vec<&Lines> = pair.places.iter().filter(|place| places.iter().any(|own| own.old == place.old)).collect();
            let shared = ours.iter().map(|place| places.iter().map(|own| own.shared(place)).sum::<usize>()).sum();
            let size = |place: &&Lines| place.last.saturating_sub(place.first) + 1;
            let length = ours.iter().map(size).sum::<usize>();
            // With equal lines on this side, the size over both sides decides, so a body and its
            // partner on the other side get the same one of two nested pairs.
            let both = pair.places.iter().map(|place| size(&place)).sum::<usize>();
            (shared, std::cmp::Reverse(length), std::cmp::Reverse(both), !pair.copy)
        };
        // [R141-5] A copy never takes the partner of its source: on the old side, the pairs of a
        // copy (its own pair and each pair inside its new places) hold no body.
        let old = places.iter().any(|own| own.old);
        self.pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| !(old && pair.copy))
            .map(|(index, pair)| (rank(pair), std::cmp::Reverse(index)))
            .filter(|((shared, _, _, _), _)| *shared > 0)
            .max()
            .map(|(_, std::cmp::Reverse(index))| index)
    }
}

#[cfg(test)]
#[path = "treebodies_tests.rs"]
mod tests;
