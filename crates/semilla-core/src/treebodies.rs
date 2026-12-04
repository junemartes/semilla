//! [R140-1] [R148-1] The pairs of the bodies of a step with a tree intent file (design 140,
//! 148). The pairs of the checked mapping say which old body and which new body are one body:
//!
//! - the place of a body is the place of its item: the lines of the outermost macro call for a
//!   body that a macro makes, else the lines of the span of its definition, from the records of
//!   the driver;
//! - a body with a body of its name on the other side has the pair that shares lines with the
//!   two, the most lines over the two sides, then the smallest over the two sides, when it is
//!   the pair of one of the two on its own side; a body with a numbered part in its path (a
//!   closure, an anonymous constant: a fact of the driver) has no such search, because the
//!   number of the compiler is no name (R149-1);
//! - else the pair of a body on one side is the pair whose places on that side share the most
//!   lines with the place of the body; with two such pairs, the smaller one on that side, then
//!   the smaller one on both sides; with two of equal size, a pair that is not a copy;
//! - [R149-2] an old body and a new body of one crate and one kind (a function, a closure, a
//!   constant block, a constant or a static) are one body, in this order:
//!   1. when the new body is at the image of the place of the old body: the image map of the
//!      library gives the node of the old body the node of the new body, or, when no node gives
//!      a new body (a closure in the input of a macro call has no node; a statement that writes
//!      a node again gives it no image), the first token of the new body comes from the first
//!      token of the old body (`token_origin`). A body with tokens in the source (no macro call
//!      makes it) has a unique place, so this image alone pairs it, in any owner, when it gives
//!      exactly one new body. For each other body, the owner of the old body (the body that
//!      holds its definition, a fact of the driver) has the owner of the new body as its
//!      partner, or neither body has an owner;
//!   2. else when they have one identity after the name map of the definitions (the path, with
//!      no module path before an impl: the self type, the trait, and the name), and no other
//!      body with no partner has it; a path with a numbered part is no identity. The two need
//!      no shared pair: a statement that removes a body and a different statement that adds a
//!      body with its identity give one body;
//!   3. else when one pair holds exactly one old body and one new body of that crate and kind
//!      with no partner after the rules 1 and 2;
//! - a pair of a copy (its own pair and each pair inside its new places) holds no old body: an old
//!   body has its partner by the pairs that are not a copy, and a body of the copy is added;
//! - each other old body of a pair is removed, also when a new body that is the partner of a
//!   different old body has its name; a new body with no old body is added. "Removed" is the
//!   result of the three rules, never an input of them. No rule pairs two bodies by the order of
//!   their places.
//!
//! Semilla's own rename rule and similarity rule do not pair the bodies of such a step. A body
//! with no place in the records, or with no pair at its place, keeps its name.

use std::collections::{BTreeMap, BTreeSet};

use crate::treeimages::{ImageIndex, NodeAt, NodeImages};
use crate::treejudge::{Lines, PairPlaces};
use crate::treeorigins::{TokenOrigin, TokenOrigins};

/// The end of the name that a removed old body gets in the rename map, so that no new body with
/// the same name pairs with it. A result of the compare names the body by its old name.
pub const REMOVED: &str = "::{removed by the intent file}";

/// A body of one side: the places of its item, the byte ranges of its body (a body that a macro
/// makes has none), the crate of its records, true for the body of a constant or a static, true
/// when its path has a part that the compiler numbers, and the body that holds its definition.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub places: Vec<Lines>,
    pub ranges: Vec<(String, (usize, usize))>,
    pub krate: String,
    pub value: bool,
    pub numbered: bool,
    pub owner: Option<String>,
    /// For a body that a macro makes: the file and the byte range of its span before the
    /// expansion (in the body of the macro definition, or in the input of a call).
    pub made: Option<(String, (usize, usize))>,
    /// For a body that a macro makes: the file and the byte range of its outermost macro call.
    pub call: Option<(String, (usize, usize))>,
    /// For a body that a macro makes: the file and the byte range of its first token from the
    /// input of a macro call.
    pub input: Option<(String, (usize, usize))>,
}

/// The bodies of the two trees, each with the place of its item, the pairs of the mapping, the
/// image map of the library, the origin of each token of the new tree, and the name map of the
/// definitions (an old path as the new tree names it).
pub struct TreeBodies<'a, R> {
    pub pairs: &'a [PairPlaces],
    pub old: &'a BTreeMap<String, Body>,
    pub new: &'a BTreeMap<String, Body>,
    pub images: &'a NodeImages,
    pub origins: &'a TokenOrigins,
    pub rename: R,
}

/// The new bodies at one place, by the place and the crate and the kind of the body.
type AtPlace<'a, P> = BTreeMap<(P, &'a str, &'a str), Vec<&'a str>>;

/// [R149-3] The key of a body that a macro makes: the index of its old outermost call, the old
/// place of its span before the expansion (the file and the start), and its crate and kind.
type MadeKey<'a> = (usize, (String, usize), (&'a str, &'a str));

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

    /// True when the body has no partner yet on its side.
    fn open(&self, old: bool, name: &str) -> bool {
        if old {
            !self.partner.contains_key(name)
        } else {
            !self.taken.contains(name)
        }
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
        self.by_unique_place(&mut joined);
        // [R149-2] An owner gets its partner by the three rules before the bodies that it holds:
        // one round of the rules for each count of owners.
        let deepest = self
            .old
            .keys()
            .map(|name| TreeBodies::<R>::depth(self.old, name))
            .max()
            .unwrap_or_default();
        // [R149-2] Rule 2 needs no shared pair: a statement that removes a body and a different
        // statement that adds a body of its identity give one body.
        let (all_old, all_new) = (TreeBodies::<R>::as_one(&old), TreeBodies::<R>::as_one(&new));
        for depth in 0..=deepest {
            self.by_place(depth, &mut joined);
            self.by_identity(depth, (&all_old, &all_new), &mut joined);
            self.by_unit(depth, (&old, &new), &mut joined);
        }
        old.values()
            .flatten()
            .filter_map(|(_, from)| match joined.partner.get(from) {
                Some(to) => (from != to).then(|| ((*from).to_string(), (*to).to_string())),
                None => self.new.contains_key(*from).then(|| ((*from).to_string(), format!("{from}{REMOVED}"))),
            })
            .collect()
    }

    /// The bodies of one side that the pairs hold, as the bodies of one pair.
    fn as_one<'b>(held: &Held<'b>) -> Held<'b> {
        BTreeMap::from([(0, held.values().flatten().copied().collect())])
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

    /// (a) An old body and a new body of one crate and kind with one identity: one body when no
    /// other body with no partner has that identity. The caller gives all bodies as one pair.
    fn by_identity<'a>(&self, depth: usize, (old, new): (&Held<'a>, &Held<'a>), joined: &mut Joined<'a>) {
        let key = |old: bool, name: &str| {
            let bodies = if old { self.old } else { self.new };
            let (krate, kind) = TreeBodies::<R>::unit(bodies, name);
            let numbered = bodies.get(name).is_none_or(|body| body.numbered);
            (!numbered && TreeBodies::<R>::depth(bodies, name) == depth).then(|| (krate.to_string(), kind.to_string(), self.identity(name, old)))
        };
        TreeBodies::<R>::one_to_one(old, new, joined, key);
    }

    /// The old body and the new body of each pair that are the only ones of their key among the
    /// bodies of the pair with no partner. A body with no key takes no part.
    fn one_to_one<'a, K: Ord>(old: &Held<'a>, new: &Held<'a>, joined: &mut Joined<'a>, key: impl Fn(bool, &str) -> Option<K>) {
        let found: Vec<(&'a str, &'a str)> = old
            .iter()
            .flat_map(|(pair, bodies)| {
                let others = new.get(pair).map_or(&[][..], Vec::as_slice);
                let sides = bodies
                    .iter()
                    .map(|(_, name)| (true, *name))
                    .chain(others.iter().map(|(_, name)| (false, *name)))
                    .filter(|(old, name)| joined.open(*old, name))
                    .filter_map(|(old, name)| Some((key(old, name)?, old, name)));
                let mut by_key: BTreeMap<K, (Vec<&'a str>, Vec<&'a str>)> = BTreeMap::new();
                for (key, old, name) in sides {
                    let entry = by_key.entry(key).or_default();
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

    /// [R149-2] Rule 1 for a body with tokens in the source (no macro call makes it): its place
    /// is unique in its file, so the image of its place alone gives its partner, in any owner,
    /// when the image gives exactly one new body and that new body is the image of no other old
    /// body. The number of a closure has no part in it.
    fn by_unique_place<'a>(&'a self, joined: &mut Joined<'a>) {
        let mut claims: BTreeMap<&'a str, Vec<&'a str>> = BTreeMap::new();
        for (_, from, candidates) in self.place_candidates(None) {
            if let [to] = Vec::from_iter(candidates).as_slice() {
                claims.entry(to).or_default().push(from);
            }
        }
        let found = claims.into_iter().filter_map(|(to, froms)| match froms.as_slice() {
            [from] => Some((*from, to)),
            _ => None,
        });
        joined.join_all(found.collect());
    }

    /// [R149-2] Rule 1 for each other body: the new body at the image of the place of each old
    /// body, of its crate and kind, when the owners of the two are partners. A body that a macro
    /// call makes has a place that is not unique (several bodies have one place in the macro
    /// definition), so the owner decides. The owners come first: a body pairs after each body
    /// that holds it.
    fn by_place<'a>(&'a self, depth: usize, joined: &mut Joined<'a>) {
        let mut found = self.place_candidates(Some(depth));
        found.sort_unstable();
        // The owners decide among the candidates: exactly one with the partner of the owner; of
        // more than one, exactly one in the same round of a repetition.
        for (_, from, candidates) in found {
            // A new owner with no old partner is new code (a statement moves the closure into
            // it): its bodies count when no candidate has the partner of the old owner.
            let new_code = |to: &&str| {
                let owner = self.new.get(*to).and_then(|body| body.owner.as_deref());
                owner.is_some_and(|owner| self.new.contains_key(owner) && !joined.taken.contains(owner))
            };
            let (kept, other): (Vec<&str>, Vec<&str>) = candidates.into_iter().partition(|to| self.owners_pair(from, to, joined));
            let kept = if kept.is_empty() {
                other.into_iter().filter(new_code).collect()
            } else {
                kept
            };
            let kept = if kept.len() > 1 {
                kept.into_iter().filter(|to| self.same_round(from, to)).collect()
            } else {
                kept
            };
            if let [to] = kept.as_slice() {
                joined.join(from, to);
            }
        }
    }

    /// The candidates of rule 1 of R149-2 for each old body: the new bodies of its crate and kind
    /// at the image of its node, else at the image of its first token, else (R149-3) at the
    /// image of its place in a macro definition. `Some(depth)`: each old body with that count
    /// of owners. `None`: each old body that no macro call makes, of any count of owners.
    fn place_candidates<'a>(&'a self, depth: Option<usize>) -> Vec<(usize, &'a str, BTreeSet<&'a str>)> {
        let index = self.images.index();
        let mut at_node: AtPlace<'a, &NodeAt> = BTreeMap::new();
        let (shared_old, shared_new) = (self.shared_nodes(&index, true), self.shared_nodes(&index, false));
        let mut at_token: AtPlace<'a, (String, usize)> = BTreeMap::new();
        let units = self
            .new
            .iter()
            .map(|(name, body)| (name.as_str(), body, (body.krate.as_str(), body.kind(name))));
        let nodes = units.clone().flat_map(|(name, body, unit)| {
            TreeBodies::<R>::nodes(&index, false, name, body, &shared_new)
                .into_iter()
                .map(move |node| ((node, unit.0, unit.1), name))
        });
        nodes.for_each(|(key, name)| at_node.entry(key).or_default().push(name));
        let firsts = units.flat_map(|(name, body, unit)| self.first_origins(body).into_iter().map(move |first| ((first, unit.0, unit.1), name)));
        firsts.for_each(|(key, name)| at_token.entry(key).or_default().push(name));
        let old_calls: Vec<(String, (usize, usize))> = self
            .old
            .values()
            .filter_map(|body| body.call.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let at_made = self.made_index(&old_calls);
        self.old
            .iter()
            .filter(|(from, body)| depth.map_or(body.call.is_none(), |depth| TreeBodies::<R>::depth(self.old, from) == depth))
            .map(|(from, body)| {
                let unit = (body.krate.as_str(), body.kind(from));
                let by_node: BTreeSet<&str> = TreeBodies::<R>::nodes(&index, true, from, body, &shared_old)
                    .into_iter()
                    .filter_map(|node| at_node.get(&(node, unit.0, unit.1)))
                    .flatten()
                    .copied()
                    .collect();
                // A node with no image (a statement writes it again) leaves the first token.
                let by_token: BTreeSet<&str> = body
                    .ranges
                    .iter()
                    .filter_map(|(file, (start, _))| at_token.get(&((file.clone(), *start), unit.0, unit.1)))
                    .flatten()
                    .copied()
                    .collect();
                let by_made = TreeBodies::<R>::old_made_key(&old_calls, from, body)
                    .and_then(|key| at_made.get(&key))
                    .map_or_default(|found| found.iter().copied().collect());
                let candidates = [by_node, by_token, by_made]
                    .into_iter()
                    .find(|found| !found.is_empty())
                    .unwrap_or_default();
                (TreeBodies::<R>::depth(self.old, from), from.as_str(), candidates)
            })
            .collect()
    }

    /// [R149-3] The old body that a macro makes by its key: its outermost call (the index of the
    /// old call), the place of its span before the expansion, and its crate and kind. `None`
    /// for a body with no expansion.
    fn old_made_key<'b>(old_calls: &[(String, (usize, usize))], name: &'b str, body: &'b Body) -> Option<MadeKey<'b>> {
        let (file, (start, _)) = body.made.as_ref()?;
        let call = old_calls.iter().position(|found| Some(found) == body.call.as_ref())?;
        Some((call, (file.clone(), *start), (body.krate.as_str(), body.kind(name))))
    }

    /// [R149-3] The new bodies that a macro makes by the key of their old partner: the old call
    /// is the one old call that holds the old tokens of the new outermost call, and the old
    /// place is the old place of the first token of the span before the expansion, by the token
    /// origins (a file that the check does not read keeps each place). A body whose call or
    /// place has no old partner has no key.
    fn made_index<'b>(&'b self, old_calls: &[(String, (usize, usize))]) -> BTreeMap<MadeKey<'b>, Vec<&'b str>> {
        let mut index: BTreeMap<MadeKey<'b>, Vec<&'b str>> = BTreeMap::new();
        let keys = self.new.iter().filter_map(|(name, body)| {
            let (file, (start, _)) = body.made.as_ref()?;
            let (call_file, bytes) = body.call.as_ref()?;
            let old_call = self.origins.old_range(call_file, *bytes, old_calls)?;
            let call = old_calls.iter().position(|found| std::ptr::eq(found, old_call))?;
            let place = self.origins.old_start(file, *start)?;
            Some(((call, place, (body.krate.as_str(), body.kind(name))), name.as_str()))
        });
        keys.for_each(|(key, name)| index.entry(key).or_default().push(name));
        index
    }

    /// [R149-3] True when the first input tokens of an old body and a new body that a macro
    /// makes are one token: the first token of the new body comes from the first token of the old
    /// body (a round of a repetition `$( … )*` has its own input token).
    fn same_round(&self, from: &str, to: &str) -> bool {
        let first = |bodies: &BTreeMap<String, Body>, name: &str| bodies.get(name).and_then(|body| body.input.clone());
        match (first(self.old, from), first(self.new, to)) {
            (Some((old, (start, _))), Some((file, (new, _)))) => self.origins.old_start(&file, new) == Some((old, start)),
            _ => false,
        }
    }

    /// The count of the owners of a body on its side.
    fn depth(bodies: &BTreeMap<String, Body>, name: &str) -> usize {
        std::iter::successors(bodies.get(name).and_then(|body| body.owner.as_deref()), |owner| {
            bodies.get(*owner).and_then(|body| body.owner.as_deref())
        })
        .take(bodies.len())
        .count()
    }

    /// True when the owner of the old body has the owner of the new body as its partner, or when
    /// neither body has an owner.
    /// An owner with no body record on either side (no compare gives it a partner) pairs by its
    /// name after the name map of the definitions.
    fn owners_pair(&self, from: &str, to: &str, joined: &Joined<'_>) -> bool {
        let owner = |bodies: &'_ BTreeMap<String, Body>, name: &str| bodies.get(name).and_then(|body| body.owner.clone());
        match (owner(self.old, from), owner(self.new, to)) {
            (None, None) => true,
            (Some(old), Some(new)) if !self.old.contains_key(&old) && !self.new.contains_key(&new) => (self.rename)(&old) == new,
            (Some(old), Some(new)) => joined.partner.get(old.as_str()).is_some_and(|partner| *partner == new),
            _ => false,
        }
    }

    /// The old place of the first token of each byte range of a new body: the file and the start
    /// of the old token that the token origins give. A file that the check does not read keeps
    /// each token at its bytes.
    fn first_origins(&self, body: &Body) -> Vec<(String, usize)> {
        body.ranges.iter().filter_map(|(file, bytes)| self.first_origin(file, *bytes)).collect()
    }

    /// The old place of the first token of a byte range of a new file: the old file and the
    /// start of the old token. `None` when a statement writes that token.
    fn first_origin(&self, file: &str, bytes: (usize, usize)) -> Option<(String, usize)> {
        match self.origins.range(file, bytes).into_iter().next()? {
            TokenOrigin::Old { file, bytes } => Some((file, bytes.0)),
            TokenOrigin::Made(_) => None,
        }
    }

    /// The nodes of a body on its side; on the old side, the images of its nodes.
    /// [R149-2] A node that holds more than one body of its side is the node of none of them (a
    /// closure that holds the closures of a macro input that has no node of its own): the
    /// first token decides for them.
    fn nodes<'i>(index: &'i ImageIndex<'_>, old: bool, name: &str, body: &Body, shared: &BTreeSet<&NodeAt>) -> Vec<&'i NodeAt> {
        TreeBodies::<R>::own_nodes(index, old, name, body)
            .into_iter()
            .filter(|node| !shared.contains(node))
            .filter_map(|node| if old { index.image_of(node) } else { Some(node) })
            .collect()
    }

    /// The smallest node of its kinds that holds each byte range of a body, on its own side.
    fn own_nodes<'i>(index: &'i ImageIndex<'_>, old: bool, name: &str, body: &Body) -> Vec<&'i NodeAt> {
        let kinds = body.node_kinds(name);
        body.ranges
            .iter()
            .filter_map(|(file, bytes)| index.node_of(old, file, *bytes, kinds))
            .collect()
    }

    /// The nodes of one side that hold more than one body of that side.
    fn shared_nodes<'i>(&self, index: &'i ImageIndex<'_>, old: bool) -> BTreeSet<&'i NodeAt> {
        let mut count: BTreeMap<&'i NodeAt, usize> = BTreeMap::new();
        let bodies = if old { self.old } else { self.new };
        bodies
            .iter()
            .flat_map(|(name, body)| TreeBodies::<R>::own_nodes(index, old, name, body))
            .for_each(|node| *count.entry(node).or_default() += 1);
        count.into_iter().filter(|(_, count)| *count > 1).map(|(node, _)| node).collect()
    }

    /// [R149-2] Rule 3: a pair that holds exactly one old body and one new body of one crate, one
    /// kind, and one owner (the old owner by its partner) among the bodies with no partner: one
    /// body. The rule takes the bodies with this count of owners.
    fn by_unit<'a>(&self, depth: usize, (old, new): (&Held<'a>, &Held<'a>), joined: &mut Joined<'a>) {
        let partners: BTreeMap<String, String> = joined.partner.iter().map(|(from, to)| ((*from).to_string(), (*to).to_string())).collect();
        TreeBodies::<R>::one_to_one(old, new, joined, |old, name| {
            let bodies = if old { self.old } else { self.new };
            let (krate, kind) = TreeBodies::<R>::unit(bodies, name);
            let owner = bodies.get(name).and_then(|body| body.owner.as_deref());
            // An old owner with no partner gets a key that no new body has; an owner with no body
            // record has its name after the name map.
            let owner = match (old, owner) {
                (true, Some(owner)) if !self.old.contains_key(owner) => Some((self.rename)(owner)),
                (true, Some(owner)) => Some(partners.get(owner).map_or_else(|| format!("{owner} (old)"), Clone::clone)),
                (_, owner) => owner.map(str::to_string),
            };
            (TreeBodies::<R>::depth(bodies, name) == depth).then(|| (krate.to_string(), kind.to_string(), owner))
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
                    .filter(|_| !bodies.get(name).is_some_and(|body| body.numbered))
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
