//! The pairs of the list elements of the two trees that an accepted intent file gives.
//!
//! The rules, from the token map only:
//! - Under a pair of parents, an old child and a new child are linked when a token of the old
//!   child is at a place in the new child. A set of linked children is one unit: one with one
//!   is a pair, k with m is a group.
//! - A pair is kept when the new child has only the tokens of the old child, at their places,
//!   with equal tokens and comments; it is moved when a move carries it; else it is changed.
//! - A child with no link comes from or goes to a statement: under one pair of parents, the
//!   old children that statement S removes and the new children that S makes are one unit. One
//!   with one of the same kind is a pair, and its children are paired the same way; k with m is
//!   a group; only old children are removed; only new children are added.
//! - A child that a move carries to a different parent, or a copy repeats, is paired with its
//!   old node wherever the old node is.

use std::collections::{BTreeMap, BTreeSet};

use crate::elems::Els;
use crate::trace::{Carry, Map, Prov};

/// A file and an element index.
pub(crate) type At = (String, usize);

/// The kind of a unit of the mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// An old element and a new element with equal tokens, in place.
    Kept,
    /// An old element and a new element of the same kind, changed one to one.
    Changed,
    /// An old element that a `move`, or a hole that holds it, carries to a new place.
    Moved,
    /// An old element that a `copy` repeats at a new place.
    Copied,
    /// A new element with no old element.
    Added,
    /// An old element with no new element.
    Removed,
    /// k old elements with m new elements of one statement, with no finer pairs.
    Group,
}

/// One unit of the mapping.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub(crate) kind: Kind,
    pub(crate) old: Vec<At>,
    pub(crate) new: Vec<At>,
    pub(crate) stmts: BTreeSet<usize>,
    /// For a moved or a copied node: true when its tokens also change.
    pub(crate) changed: bool,
    /// For a changed pair: true when tokens outside its child elements change, for the kind of
    /// a change in the view (a separator goes with its element: see `holders.rs`).
    pub(crate) own: bool,
    /// True when the statements of the pair change it: its own tokens change, or a list of a
    /// shape that it holds gets or loses an element (see `stated.rs`).
    pub(crate) stated: bool,
    /// For a moved pair that only moves with its file: the statement that moves the file
    /// (`file "A" => "B"`, `folder`).
    pub(crate) with_file: Option<usize>,
}

/// A unit of one statement whose old side and new side have elements with equal tokens.
#[derive(Clone, Debug)]
pub(crate) struct Coarse {
    pub(crate) stmt: usize,
    pub(crate) old: Vec<At>,
    pub(crate) new: Vec<At>,
    /// The equal elements, in an order that both sides keep.
    pub(crate) equal: Vec<(At, At)>,
    /// True when the equal elements give one alignment only: each has one equal partner,
    /// and the pairs keep the order. The tool could then derive the finer pairs itself.
    pub(crate) unique: bool,
    /// With no equal elements: the old elements and new elements that are one element, one
    /// inside the other, in a unit whose sides have unequal counts (`inside.rs`).
    pub(crate) inside: Vec<crate::inside::Inside>,
    /// An equal child in a slot that the statement writes again in a node whose shape it
    /// changes (`slots.rs`).
    pub(crate) slot: Option<crate::slots::Slot>,
}

/// The pairs of an accepted intent file.
pub(crate) struct Pairs {
    pub(crate) map: Map,
    pub(crate) old_els: BTreeMap<String, Els>,
    pub(crate) new_els: BTreeMap<String, Els>,
    pub(crate) records: Vec<Record>,
    pub(crate) coarse: Vec<Coarse>,
    /// A removed element and an added element with equal tokens under two statements that are
    /// no definition: a note (code that possibly moved); a `move` can say them.
    pub(crate) small: Vec<(At, At)>,
    /// The children that a move or a copy takes out of their parent, for the second pass.
    pending: (Vec<At>, Vec<At>),
    /// The statement of each old file that a file move or a folder move renames.
    pub(crate) file_moves: BTreeMap<String, usize>,
    /// For each line of one side (`true`: old): the smallest unit whose side holds it whole,
    /// and true when a statement removes or writes each of its tokens (see `pairlines.rs`).
    pub(crate) own_lines: BTreeMap<(bool, String, usize), (usize, bool)>,
    /// The new path of each old file that a statement moves.
    pub(crate) renames: BTreeMap<String, String>,
}

/// A pair of parents: the old file and parent, the new file and parent.
type Parents = ((String, Option<usize>), (String, Option<usize>));

impl Pairs {
    /// The pairs of a token map, with the new path and the statement of each moved file.
    pub(crate) fn build(map: Map, (renames, file_moves): (&BTreeMap<String, String>, &BTreeMap<String, usize>)) -> Pairs {
        let old_els = map.old.iter().map(|(path, src)| (path.clone(), Els::of(src))).collect();
        let new_els = map.new.iter().map(|(path, src)| (path.clone(), Els::of(src))).collect();
        let mut pairs = Pairs {
            map,
            old_els,
            new_els,
            records: Vec::new(),
            coarse: Vec::new(),
            small: Vec::new(),
            pending: (Vec::new(), Vec::new()),
            file_moves: file_moves.clone(),
            own_lines: BTreeMap::new(),
            renames: renames.clone(),
        };
        let olds: Vec<String> = pairs.old_els.keys().cloned().collect();
        let news: Vec<String> = pairs.new_els.keys().cloned().collect();
        let to_new = |old: &String| renames.get(old).cloned().unwrap_or_else(|| old.clone());
        olds.iter()
            .filter(|old| news.contains(&to_new(old)))
            .for_each(|old| pairs.link(&((old.clone(), None), (to_new(old), None))));
        let gone: Vec<&String> = olds.iter().filter(|old| !news.contains(&to_new(old))).collect();
        let born: Vec<&String> = news.iter().filter(|new| !olds.iter().any(|old| to_new(old) == **new)).collect();
        for old in gone {
            pairs.orphans((old.clone(), None), (String::new(), None));
        }
        for new in born {
            pairs.orphans((String::new(), None), (new.clone(), None));
        }
        pairs.carried();
        pairs.moved_inside();
        pairs.moved_chains();
        pairs.held_nodes();
        pairs.held_images();
        pairs.moved_docs();
        pairs.name_statements();
        pairs.stated();
        pairs.slots();
        pairs.held_insides();
        let mut records = std::mem::take(&mut pairs.records);
        records.sort_by_cached_key(|record| pairs.order(record));
        pairs.records = records;
        pairs.own_lines = pairs.own_lines();
        pairs
    }

    /// The place of a unit in the order of the new trees: the new file, twice the first token
    /// (plus one for a new side), and the depth. A unit with only an old side goes after the
    /// new place of the old token before it.
    fn order(&self, record: &Record) -> (String, usize, usize) {
        if let Some((file, n)) = record.new.first() {
            let els = &self.new_els[file];
            let depth = std::iter::successors(Some(*n), |i| els.list[*i].parent).count();
            return (file.clone(), 2 * els.list[*n].lo + 1, depth);
        }
        let Some((file, o)) = record.old.first() else {
            return (String::new(), 0, 0);
        };
        let lo = self.old_els[file].list[*o].lo;
        let before = self.map.images[file].0[..lo].iter().rev().flatten().next();
        before.map_or_else(|| (file.clone(), 0, 0), |(nfile, tok)| (nfile.clone(), 2 * (tok + 1), 0))
    }

    /// Pairs the children of a pair of parents.
    fn link(&mut self, parents: &Parents) {
        let ((ofile, op), (nfile, np)) = parents;
        let olds = self.old_els[ofile].children(*op);
        let news = self.new_els[nfile].children(*np);
        let linked: Vec<(usize, usize)> = olds
            .iter()
            .enumerate()
            .flat_map(|(a, o)| self.targets((ofile, *o), (nfile, *np)).into_iter().map(move |f| (a, f)))
            .collect();
        let wrapped: Vec<(usize, At)> = linked
            .iter()
            .filter_map(|(a, f)| Some((*a, self.wrapped(&(ofile.clone(), olds[*a]), &(nfile.clone(), *f))?)))
            .collect();
        // The reverse: a new child that is an old element unchanged from deeper inside an old
        // child (the code leaves its block). The index is that of the new child in `label`.
        let unwrapped: Vec<(usize, At)> = linked
            .iter()
            .filter_map(|(a, f)| {
                let d = self.unwrapped(&(ofile.clone(), olds[*a]), &(nfile.clone(), *f))?;
                Some((olds.len() + news.iter().position(|n| n == f)?, d))
            })
            .collect();
        let edges: BTreeSet<(usize, usize)> = linked
            .iter()
            .filter(|(a, _)| !wrapped.iter().any(|(w, _)| w == a))
            .filter_map(|(a, f)| news.iter().position(|n| n == f).map(|b| (*a, olds.len() + b)))
            .filter(|(_, b)| !unwrapped.iter().any(|(u, _)| u == b))
            .collect();
        for (a, d) in &wrapped {
            self.held_at_depth((ofile.clone(), olds[*a]), d.clone());
        }
        for (b, d) in &unwrapped {
            self.held_at_depth(d.clone(), (nfile.clone(), news[*b - olds.len()]));
        }
        let mut label: Vec<usize> = (0..olds.len() + news.len()).collect();
        for (a, b) in &edges {
            Pairs::merge(&mut label, *a, *b);
        }
        let units: BTreeMap<usize, (Vec<usize>, Vec<usize>)> = label
            .iter()
            .enumerate()
            .filter(|(i, _)| !wrapped.iter().any(|(w, _)| w == i) && !unwrapped.iter().any(|(u, _)| u == i))
            .fold(BTreeMap::new(), |mut units, (i, l)| {
                let unit: &mut (Vec<usize>, Vec<usize>) = units.entry(*l).or_default();
                if i < olds.len() {
                    unit.0.push(olds[i]);
                } else {
                    unit.1.push(news[i - olds.len()]);
                }
                units
            });
        let (lone, linked): (Vec<_>, Vec<_>) = units.into_values().partition(|(os, ns)| os.is_empty() || ns.is_empty());
        for (os, ns) in &linked {
            self.unit(parents, (os, ns));
        }
        let lone_old: Vec<usize> = lone.iter().flat_map(|(os, _)| os.iter().copied()).collect();
        let lone_new: Vec<usize> = lone.iter().flat_map(|(_, ns)| ns.iter().copied()).collect();
        let kept = (
            linked.iter().flat_map(|(os, _)| os.iter().copied()).collect(),
            linked.iter().flat_map(|(_, ns)| ns.iter().copied()).collect(),
        );
        self.orphan_lists(parents, (&lone_old, &lone_new), &kept);
    }

    pub(crate) fn pending_new(&mut self) -> &mut Vec<At> {
        &mut self.pending.1
    }

    pub(crate) fn pending_old(&mut self) -> &mut Vec<At> {
        &mut self.pending.0
    }

    /// Pairs the children of a pair of nodes.
    pub(crate) fn relink(&mut self, o: &At, f: &At) {
        self.link(&((o.0.clone(), Some(o.1)), (f.0.clone(), Some(f.1))));
    }

    /// Gives each element of the label of `b` the label of `a`.
    fn merge(label: &mut [usize], a: usize, b: usize) {
        let (keep, gone) = (label[a], label[b]);
        label.iter_mut().filter(|l| **l == gone).for_each(|l| *l = keep);
    }

    /// The element of the new tree inside new child `f` that is old element `o`, when it lies
    /// deeper than `f`: new code wraps the old code (`if c { OLD }`). Each image of `o` lies in
    /// that element; a token that the statement writes again around a hole may be new. The new
    /// child is new code around it (see `depth.rs`).
    fn wrapped(&self, o: &At, f: &At) -> Option<At> {
        let el = &self.old_els[&o.0].list[o.1];
        let images: Vec<usize> = self.map.images[&o.0].0[el.lo..el.hi]
            .iter()
            .flatten()
            .filter(|(file, _)| *file == f.0)
            .map(|(_, tok)| *tok)
            .collect();
        let (first, news) = (images.first()?, &self.new_els[&f.0]);
        let holds = |d: usize| images.iter().all(|tok| news.list[d].lo <= *tok && *tok < news.list[d].hi);
        let chain: Vec<At> = std::iter::successors(news.child_at(*first, Some(f.1)).filter(|c| holds(*c)), |d| {
            news.child_at(*first, Some(*d)).filter(|c| holds(*c))
        })
        .map(|d| (f.0.clone(), d))
        .collect();
        self.depth_image(o, chain, true)
    }

    /// The element of the old tree inside old child `o` that new child `f` is, when it lies
    /// deeper than `o`: the code leaves its block (`{ let g = 1; RUN }`
    /// becomes `let g = 1; RUN`). Each old token of `f` comes from that element; a token that
    /// the statement writes again around a hole may be new.
    fn unwrapped(&self, o: &At, f: &At) -> Option<At> {
        let el = &self.new_els[&f.0].list[f.1];
        let sources: Vec<usize> = self.map.toks[&f.0].0[el.lo..el.hi]
            .iter()
            .filter_map(|prov| match prov {
                Prov::Old { file, index, .. } if *file == o.0 => Some(*index),
                _ => None,
            })
            .collect();
        let (first, olds) = (sources.first()?, &self.old_els[&o.0]);
        let holds = |d: usize| sources.iter().all(|tok| olds.list[d].lo <= *tok && *tok < olds.list[d].hi);
        let chain: Vec<At> = std::iter::successors(olds.child_at(*first, Some(o.1)).filter(|c| holds(*c)), |d| {
            olds.child_at(*first, Some(*d)).filter(|c| holds(*c))
        })
        .map(|d| (o.0.clone(), d))
        .collect();
        self.depth_image(f, chain, false)
    }

    /// The record of an old element that a hole carries unchanged to a new element at a
    /// different depth: moved by the statement of the hole.
    pub(crate) fn held(&mut self, o: At, f: At) {
        let mut stmts = self.stmts_of(std::slice::from_ref(&o), std::slice::from_ref(&f));
        stmts.extend(self.hole_stmt(&o));
        self.records.push(Record::of(Kind::Moved, (vec![o], vec![f]), stmts));
    }

    /// The statement of the smallest edit with a hole that holds old element `o`.
    pub(crate) fn hole_stmt(&self, (file, o): &At) -> Option<usize> {
        let el = &self.old_els[file].list[*o];
        self.hole_stmt_in(file, (el.start, el.end))
    }

    /// The statement of the smallest edit with a hole that holds an old byte.
    fn hole_stmt_at(&self, file: &str, byte: usize) -> Option<usize> {
        self.hole_stmt_in(file, (byte, byte + 1))
    }

    /// The statement of the smallest edit with a hole that holds an old byte range.
    fn hole_stmt_in(&self, file: &str, (start, end): (usize, usize)) -> Option<usize> {
        let edits = self.map.edits.get(file).map_or(&[][..], Vec::as_slice);
        edits
            .iter()
            .filter(|(_, _, _, holes)| holes.iter().any(|(lo, hi)| *lo <= start && end <= *hi))
            .min_by_key(|(start, end, _, _)| end - start)
            .map(|(_, _, stmt, _)| *stmt)
    }

    /// True if new element `n` holds an old token of old element `o`: a hole carries it, so
    /// the pair is stated.
    pub(crate) fn carries(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        self.map.toks[nfile].0[b.lo..b.hi]
            .iter()
            .any(|prov| matches!(prov, Prov::Old { file, index, .. } if file == ofile && a.lo <= *index && *index < a.hi))
    }

    /// The children of new parent `np` that hold a token of old element `o`. A token is kept
    /// when no statement carries it, or when the carry of new parent `np` carries it (it moves
    /// with its parent).
    fn targets(&self, (ofile, o): (&String, usize), (nfile, np): (&String, Option<usize>)) -> BTreeSet<usize> {
        let el = &self.old_els[ofile].list[o];
        let images: Vec<&(String, usize)> = self.map.images[ofile].0[el.lo..el.hi].iter().flatten().collect();
        let parent = np.and_then(|p| self.carry(&(nfile.clone(), p))).filter(|carry| *carry != Carry::None);
        let kept = |(file, tok): &&(String, usize)| matches!(self.map.toks[file].0[*tok], Prov::Old { carry, .. } if carry == Carry::None || Some(carry) == parent);
        let some_kept = images.iter().any(kept);
        let head_gone = self.head_gone((ofile, o));
        let heads = self.old_els[ofile].head_range(o);
        let head = (heads.1..el.hi).find_map(|tok| self.map.images[ofile].0[tok].as_ref());
        let head_child = head.and_then(|(file, tok)| (file == nfile).then(|| self.new_els[nfile].child_at(*tok, np)).flatten());
        // A doc line or an attribute of the element whose image lies in a different child than
        // the image of the head is a child of its own there: it is no link of the element.
        // When the head has no image, a doc line or an attribute that a statement moves goes to a
        // different element: it is no link either.
        let moved = |(file, tok): &&(String, usize)| matches!(self.map.toks[file].0[*tok], Prov::Old { carry: Carry::Move(_), .. });
        let own = |image: &&(String, usize)| {
            let (file, tok) = image;
            let child = (file == nfile).then(|| self.new_els[nfile].child_at(*tok, np)).flatten();
            match (head, head_child) {
                (None, _) => !moved(image),
                (Some(_), None) => true,
                (Some(_), Some(_)) => child == head_child,
            }
        };
        let in_heads = |at: usize| heads.0 <= at && at < heads.1;
        (el.lo..el.hi)
            .filter_map(|at| self.map.images[ofile].0[at].as_ref().map(|image| (at, image)))
            .filter(|(at, image)| !in_heads(*at) || own(image))
            .map(|(_, image)| image)
            .filter(|image| !(some_kept || head_gone) || kept(image))
            .filter(|(file, _)| file == nfile)
            .filter_map(|(_, tok)| self.new_els[nfile].child_at(*tok, np))
            .collect()
    }

    /// True if the head of old element `o` (its first token) has no image and no move holds the
    /// whole element in a hole. A token that an inner statement of a move writes does not
    /// remove the pair: the image is the new node that holds the images of the tokens that stay.
    fn head_gone(&self, (file, o): (&String, usize)) -> bool {
        self.map.images[file].0[self.old_els[file].list[o].lo].is_none() && !self.moved_whole(&(file.clone(), o))
    }

    /// True if a move that carries a token of old element `o` holds the whole element in a hole.
    pub(crate) fn moved_whole(&self, (file, o): &At) -> bool {
        let el = &self.old_els[file].list[*o];
        let movers: BTreeSet<usize> = self.map.images[file].0[el.lo..el.hi]
            .iter()
            .flatten()
            .filter_map(|(nfile, tok)| match self.map.toks[nfile].0[*tok] {
                Prov::Old {
                    carry: Carry::Move(stmt), ..
                } => Some(stmt),
                _ => None,
            })
            .collect();
        let whole =
            |(_, _, stmt, holes): &crate::trace::Range| movers.contains(stmt) && holes.iter().any(|(lo, hi)| *lo <= el.start && el.end <= *hi);
        self.map.edits.get(file).is_some_and(|edits| edits.iter().any(whole))
    }

    /// A unit of linked children: a pair, or a group.
    fn unit(&mut self, parents: &Parents, (os, ns): (&[usize], &[usize])) {
        let ((ofile, _), (nfile, np)) = parents;
        let old: Vec<At> = os.iter().map(|o| (ofile.clone(), *o)).collect();
        let new: Vec<At> = ns.iter().map(|n| (nfile.clone(), *n)).collect();
        let stmts = self.stmts_of(&old, &new);
        if os.len() > 1 || ns.len() > 1 {
            self.records.push(Record::of(Kind::Group, (old, new), stmts));
            return;
        }
        let (o, f) = (old[0].clone(), new[0].clone());
        let same = self.same(&o, &f);
        let moved = self
            .carry(&f)
            .filter(|carry| matches!(carry, Carry::Move(_)) && self.carry_root(&f, *np, *carry));
        // A unit is kept only at its place: in a file that a statement moves, an equal unit
        // moves with its file by that statement.
        let with_file = (moved.is_none() && same && o.0 != f.0)
            .then(|| self.file_moves.get(&o.0).copied())
            .flatten();
        let kind = match (moved, same) {
            (Some(_), _) => Kind::Moved,
            (None, true) if with_file.is_some() => Kind::Moved,
            (None, true) => Kind::Kept,
            (None, false) => Kind::Changed,
        };
        let own = !same && self.own_change(&o, &f);
        let mut record = Record::of(kind, (vec![o.clone()], vec![f.clone()]), stmts);
        record.stmts.extend(with_file);
        record.with_file = with_file;
        record.changed = !same;
        record.own = own;
        self.records.push(record);
        if !same {
            self.link(&((o.0, Some(o.1)), (f.0, Some(f.1))));
        }
    }

    /// True if a carry starts at new element `f`: its parent is not carried by the same
    /// statement.
    fn carry_root(&self, f: &At, np: Option<usize>, carry: Carry) -> bool {
        np.is_none_or(|parent| self.carry(&(f.0.clone(), parent)) != Some(carry))
    }

    /// The carry of a new element: the carry of its first old token after its leading doc lines
    /// and attributes (a doc line that a statement moves onto it does not move it), else of its
    /// first old token.
    pub(crate) fn carry(&self, (file, n): &At) -> Option<Carry> {
        let els = &self.new_els[file];
        let (el, (_, body)) = (&els.list[*n], els.head_range(*n));
        let first = |range: std::ops::Range<usize>| {
            self.map.toks[file].0[range].iter().find_map(|prov| match prov {
                Prov::Old { carry, .. } => Some(*carry),
                _ => None,
            })
        };
        first(body..el.hi).or_else(|| first(el.lo..el.hi))
    }

    /// The byte of the old text where old element `o` is in the result: the point of the
    /// move whose hole holds it (a hole outside the range of its edit), else its own start.
    fn moved_to(&self, file: &String, o: usize) -> usize {
        let el = &self.old_els[file].list[o];
        let edits = self.map.edits.get(file).map_or(&[][..], Vec::as_slice);
        let carried =
            |(start, end, _, holes): &&crate::trace::Range| holes.iter().any(|(a, b)| (*b <= *start || *a >= *end) && *a <= el.start && el.end <= *b);
        edits
            .iter()
            .filter(carried)
            .min_by_key(|edit| edit.1 - edit.0)
            .map_or(el.start, |edit| edit.0)
    }

    /// The children with no link: by statement and by run, as pairs, groups, added and
    /// removed nodes. A run is the part of the list between two linked children (`kept`): the
    /// children of one statement in one run are one unit, so a unit never crosses a kept
    /// child. An old child in a moved node is in the run of the point of the move. A child whose tokens a move or a copy takes is left for the second pass.
    fn orphan_lists(&mut self, parents: &Parents, (os, ns): (&[usize], &[usize]), kept: &(Vec<usize>, Vec<usize>)) {
        let ((ofile, op), (nfile, np)) = parents;
        let inside = |file: &String, side: &String, parent: &Option<usize>, tok: usize, old: bool| {
            let els = if old { self.old_els.get(side) } else { self.new_els.get(side) };
            file == side && parent.is_none_or(|p| els.is_some_and(|els| els.list[p].lo <= tok && tok < els.list[p].hi))
        };
        let carried_old = |o: &usize| {
            let el = &self.old_els[ofile].list[*o];
            let images = self.map.images[ofile].0[el.lo..el.hi].iter().flatten();
            images.clone().next().is_some() && images.clone().any(|(file, tok)| !inside(file, nfile, np, *tok, false))
        };
        // A new child that starts with old text that a move carries is the moved node; an
        // added node around moved code starts with its own text (also an item that a move
        // fills under a new parent: its statements pair one by one). A new child that starts
        // with the text of a statement is the moved node when it is the image of its source
        // (`named.rs`): an inner statement writes its first token.
        let carried_new = |n: &usize| {
            let el = &self.new_els[nfile].list[*n];
            let provs = &self.map.toks[nfile].0[el.lo..el.hi];
            let moved = matches!(provs.first(), Some(Prov::Old { carry: Carry::Move(_), .. }));
            let made = matches!(provs.first(), Some(Prov::Made(_)));
            let image = || self.is_image(&(nfile.clone(), *n));
            moved
                || provs.iter().any(|prov| match prov {
                    Prov::Old { carry: Carry::Copy(_), .. } => true,
                    Prov::Old { file, index, .. } => !inside(file, ofile, op, *index, true) && (!made || image()),
                    _ => false,
                })
        };
        let (out, os): (Vec<usize>, Vec<usize>) = os.iter().partition(|o| carried_old(o));
        // A new child that a hole carries is paired already (`held`).
        let paired = |n: &usize| {
            self.records
                .iter()
                .any(|r| matches!(r.kind, Kind::Kept | Kind::Moved) && r.new.as_slice() == [(nfile.clone(), *n)])
        };
        let (into, ns): (Vec<usize>, Vec<usize>) = ns.iter().filter(|n| !paired(n)).partition(|n| carried_new(n));
        self.pending.0.extend(out.into_iter().map(|o| (ofile.clone(), o)));
        self.pending.1.extend(into.into_iter().map(|n| (nfile.clone(), n)));
        let by_stmt = |side: Vec<((usize, usize), usize)>| {
            side.into_iter()
                .fold(BTreeMap::new(), |mut map: BTreeMap<(usize, usize), Vec<usize>>, (key, el)| {
                    map.entry(key).or_default().push(el);
                    map
                })
        };
        let run = |links: &[usize], el: usize| links.iter().filter(|link| **link < el).count();
        let old_run = |o: usize| {
            let at = self.moved_to(ofile, o);
            let els = &self.old_els[ofile];
            kept.0.iter().filter(|link| els.list[**link].start < at).count()
        };
        let olds = by_stmt(
            os.iter()
                .map(|o| ((self.first_stmt_old(&(ofile.clone(), *o)), old_run(*o)), *o))
                .collect(),
        );
        let news = by_stmt(
            ns.iter()
                .map(|n| ((self.first_stmt_new(&(nfile.clone(), *n)), run(&kept.1, *n)), *n))
                .collect(),
        );
        let keys: BTreeSet<(usize, usize)> = olds.keys().chain(news.keys()).copied().collect();
        let pick = |map: &BTreeMap<(usize, usize), Vec<usize>>, key: (usize, usize)| map.get(&key).cloned().unwrap_or_default();
        for key in keys {
            self.stmt_unit(parents, key.0, (&pick(&olds, key), &pick(&news, key)));
        }
    }

    /// The children of a parent with no partner parent: each is added or removed.
    fn orphans(&mut self, (ofile, op): (String, Option<usize>), (nfile, np): (String, Option<usize>)) {
        let os = if ofile.is_empty() {
            Vec::new()
        } else {
            self.old_els[&ofile].children(op)
        };
        let ns = if nfile.is_empty() {
            Vec::new()
        } else {
            self.new_els[&nfile].children(np)
        };
        self.orphan_lists(&((ofile, op), (nfile, np)), (&os, &ns), &(Vec::new(), Vec::new()));
    }

    /// The unit of statement `stmt` under a pair of parents.
    pub(crate) fn stmt_unit(&mut self, parents: &Parents, stmt: usize, (os, ns): (&[usize], &[usize])) {
        let ((ofile, _), (nfile, _)) = parents;
        let old: Vec<At> = os.iter().map(|o| (ofile.clone(), *o)).collect();
        let new: Vec<At> = ns.iter().map(|n| (nfile.clone(), *n)).collect();
        // A unit whose tokens no statement makes or carries takes the statement that writes
        // the nearest parent of its new side.
        let stmts = match new.first() {
            Some(first) if stmt == 0 => self.enclosing_stmt(first),
            _ => BTreeSet::from([stmt]),
        };
        // A unit with no known statement has no message, so it is never coarse.
        if stmt != 0 && !old.is_empty() && !new.is_empty() {
            let equal = self.align(&old, &new);
            let inside = if equal.is_empty() { self.insides(&old, &new) } else { Vec::new() };
            if !equal.is_empty() || !inside.is_empty() {
                let all = old
                    .iter()
                    .flat_map(|o| new.iter().map(move |n| (o, n)))
                    .filter(|(o, n)| self.kept_alike(o, n))
                    .count();
                self.coarse.push(Coarse {
                    stmt,
                    old: old.clone(),
                    new: new.clone(),
                    unique: !equal.is_empty() && all == equal.len(),
                    equal,
                    inside,
                    slot: None,
                });
            }
        }
        let one = old.len() == 1 && new.len() == 1;
        let same_kind = one && self.old_els[ofile].list[os[0]].kind == self.new_els[nfile].list[ns[0]].kind;
        match (old.len(), new.len()) {
            (0, _) => new.into_iter().for_each(|n| {
                if self.holds_old(&n) {
                    self.orphans((String::new(), None), (n.0.clone(), Some(n.1)));
                }
                self.records.push(Record::of(Kind::Added, (Vec::new(), vec![n]), stmts.clone()));
            }),
            (_, 0) => old
                .into_iter()
                .for_each(|o| self.records.push(Record::of(Kind::Removed, (vec![o], Vec::new()), stmts.clone()))),
            _ if same_kind => {
                let mut record = Record::of(Kind::Changed, (old.clone(), new.clone()), stmts);
                record.changed = true;
                record.own = self.own_change(&old[0], &new[0]);
                self.records.push(record);
                self.link(&((ofile.clone(), Some(os[0])), (nfile.clone(), Some(ns[0]))));
            }
            _ => self.records.push(Record::of(Kind::Group, (old, new), stmts)),
        }
    }

    /// True if a new element holds an old token: an added item around a moved run of
    /// statements, whose children are pairs of their own.
    pub(crate) fn holds_old(&self, (file, n): &At) -> bool {
        let el = &self.new_els[file].list[*n];
        self.map.toks[file].0[el.lo..el.hi].iter().any(|prov| matches!(prov, Prov::Old { .. }))
    }

    /// The pairs of equal elements of two runs, longest common run by equal tokens, with no
    /// pair of blank doc lines.
    pub(crate) fn align(&self, old: &[At], new: &[At]) -> Vec<(At, At)> {
        Lcs { k: old.len(), m: new.len() }
            .run(|i, j| self.kept_alike(&old[i], &new[j]))
            .into_iter()
            .map(|(i, j)| (old[i].clone(), new[j].clone()))
            .collect()
    }

    /// True if two elements of one unit are code that did not change: equal counted tokens,
    /// and not a doc line or a comment line with no text, which is like layout. The statement
    /// must write the new element again: a new element whose tokens a hole or a move carries
    /// (from any old place) is not written again. The two elements are at the same place under
    /// their parents (`Els::place`), or their owners have equal tokens (`Els::owner`: a closure
    /// that stays whole and moves to a different call): two parameters of two different
    /// closures are no pair.
    fn kept_alike(&self, o: &At, n: &At) -> bool {
        let (ofile, i) = o;
        let el = &self.old_els[ofile].list[*i];
        let text = &self.map.old[ofile].tokens.toks[el.lo].text;
        let blank = el.hi - el.lo == 1 && text.trim_start_matches(['/', '!']).trim().is_empty() && text.starts_with("//");
        !blank && self.equal(o, n) && !self.carries(o, n) && self.written(n) && self.same_place(o, n)
    }

    /// True if two elements are at the same place under their parents, or their owners have
    /// equal tokens.
    fn same_place(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (olds, news) = (&self.old_els[ofile], &self.new_els[nfile]);
        let texts = |node: &semilla_syntax::rs::SyntaxNode| {
            node.descendants_with_tokens()
                .filter_map(semilla_syntax::rs::NodeOrToken::into_token)
                .filter(|tok| !tok.kind().is_trivia())
                .map(|tok| tok.text().to_string())
                .collect::<Vec<_>>()
        };
        let owners = olds.owner(*o).zip(news.owner(*n));
        olds.place(*o) == news.place(*n) || owners.is_some_and(|(a, b)| texts(&a) == texts(&b))
    }

    /// True if a statement writes a token of new element `n`: a token that no hole and no move
    /// carries from the old tree.
    fn written(&self, (nfile, n): &At) -> bool {
        let el = &self.new_els[nfile].list[*n];
        self.map.toks[nfile].0[el.lo..el.hi].iter().any(|prov| !matches!(prov, Prov::Old { .. }))
    }

    /// True if two elements have equal tokens.
    pub(crate) fn equal(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        let (ta, tb) = (&self.map.old[ofile].tokens, &self.map.new[nfile].tokens);
        a.hi - a.lo == b.hi - b.lo && (a.lo..a.hi).zip(b.lo..b.hi).all(|(i, j)| ta.toks[i].text == tb.toks[j].text)
    }

    /// True if two elements have equal counted tokens: a `,` at the end of a list does not
    /// count, as in the compare of the files. When the last token of either element is such a
    /// `,` (a match arm that moves to the end of its list), the last `,` of the other element
    /// does not count either. A pair that differs only there is kept.
    fn equal_counted(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        let (sa, sb) = (&self.map.old[ofile], &self.map.new[nfile]);
        let at_end = sa.end_commas.contains(&a.hi.saturating_sub(1)) || sb.end_commas.contains(&b.hi.saturating_sub(1));
        let loose = |src: &crate::source::Source, i: usize, hi: usize| at_end && i + 1 == hi && src.tokens.toks[i].text == ",";
        let counted_a = (a.lo..a.hi)
            .filter(|i| !sa.end_commas.contains(i) && !loose(sa, *i, a.hi))
            .map(|i| &sa.tokens.toks[i].text);
        let counted_b = (b.lo..b.hi)
            .filter(|j| !sb.end_commas.contains(j) && !loose(sb, *j, b.hi))
            .map(|j| &sb.tokens.toks[j].text);
        counted_a.eq(counted_b)
    }

    /// True if a pair has only kept tokens and kept comments, each from the other side.
    fn same(&self, o: &At, f: &At) -> bool {
        let (ofile, nfile) = (&o.0, &f.0);
        let (a, b) = (&self.old_els[ofile].list[o.1], &self.new_els[nfile].list[f.1]);
        let made = self.map.toks[nfile].0[b.lo..b.hi].iter().any(|prov| matches!(prov, Prov::Made(_)));
        // A `,` that no statement removes is one that the compare does not count.
        let toks = &self.map.old[ofile].tokens.toks;
        let gone = self.map.deleters[ofile].0[a.lo..a.hi]
            .iter()
            .zip(&toks[a.lo..a.hi])
            .any(|(stmt, tok)| stmt.is_some() && !(*stmt == Some(0) && tok.text == ","));
        let units = self.units_changed(o, f);
        !made && !gone && !units && self.equal_counted(o, f)
    }

    /// True if a comment unit in the range of either side is made or removed.
    pub(crate) fn units_changed(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        let old_units = self.map.old[ofile].tokens.comment_units();
        let new_units = self.map.new[nfile].tokens.comment_units();
        let gone = old_units
            .iter()
            .zip(&self.map.deleters[ofile].1)
            .any(|((start, _), stmt)| stmt.is_some() && a.start <= *start && *start < a.end);
        let made = new_units
            .iter()
            .zip(&self.map.toks[nfile].1)
            .any(|((start, _), prov)| matches!(prov, Prov::Made(_)) && b.start <= *start && *start < b.end);
        gone || made
    }

    /// True if the tokens of a pair outside its child elements differ. A separator that goes
    /// or comes with a child is a part of that child (see `holders.rs`).
    pub(crate) fn own_change(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        let (ta, tb) = (&self.map.old[ofile].tokens, &self.map.new[nfile].tokens);
        let own_a = (a.lo..a.hi)
            .filter(|i| self.holder(true, ofile, *i) == Some(*o))
            .map(|i| &ta.toks[i].text);
        let own_b = (b.lo..b.hi)
            .filter(|i| self.holder(false, nfile, *i) == Some(*n))
            .map(|i| &tb.toks[i].text);
        !own_a.eq(own_b)
    }

    /// The statements that make a token or remove a token in a unit.
    pub(crate) fn stmts_of(&self, old: &[At], new: &[At]) -> BTreeSet<usize> {
        let removed = old.iter().flat_map(|(file, o)| {
            let el = &self.old_els[file].list[*o];
            self.map.deleters[file].0[el.lo..el.hi].iter().flatten().copied()
        });
        let made = new.iter().flat_map(|(file, n)| {
            let el = &self.new_els[file].list[*n];
            self.map.toks[file].0[el.lo..el.hi].iter().filter_map(|prov| match prov {
                Prov::Made(stmt) => Some(*stmt),
                _ => None,
            })
        });
        removed.chain(made).collect()
    }

    /// The first statement that removes a token of old element `o`, else the statement that
    /// carries one of its tokens, else 0.
    pub(crate) fn first_stmt_old(&self, (file, o): &At) -> usize {
        let el = &self.old_els[file].list[*o];
        let removed = self.map.deleters[file].0[el.lo..el.hi].iter().flatten().copied().next();
        let carried = || {
            self.map.images[file].0[el.lo..el.hi]
                .iter()
                .flatten()
                .find_map(|(nfile, tok)| Pairs::carrier(&self.map.toks[nfile].0[*tok]))
        };
        removed.or_else(carried).unwrap_or(0)
    }

    /// The statement of a new element whose tokens no statement makes or carries: old code
    /// that a statement puts into new code of its own (`…` in the NEW of a `wrap`, `$x` of a
    /// `replace`) is a part of that statement. It is the statement of the smallest edit whose
    /// hole holds the first old token of the element; else each statement that writes a token
    /// of the nearest parent element with a written token. The order of the statements never
    /// counts. Empty when no parent has a token of a statement.
    pub(crate) fn enclosing_stmt(&self, (file, n): &At) -> BTreeSet<usize> {
        let els = &self.new_els[file];
        let el = &els.list[*n];
        let hole = self.map.toks[file].0[el.lo..el.hi].iter().find_map(|prov| match prov {
            Prov::Old { file, index, .. } => self.hole_stmt_at(file, self.map.old[file].tokens.toks[*index].start),
            _ => None,
        });
        if let Some(stmt) = hole {
            return [stmt].into();
        }
        let made = |i: &usize| -> BTreeSet<usize> {
            (self.map.toks[file].0[els.list[*i].lo..els.list[*i].hi].iter())
                .filter_map(|prov| match prov {
                    Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
                    _ => None,
                })
                .collect()
        };
        std::iter::successors(el.parent, |k| els.list[*k].parent)
            .map(|i| made(&i))
            .find(|stmts| !stmts.is_empty())
            .unwrap_or_default()
    }

    /// The first statement that makes a token of new element `n`, else the statement that
    /// carries one of its tokens, else 0.
    pub(crate) fn first_stmt_new(&self, (file, n): &At) -> usize {
        let provs = &self.map.toks[file].0[self.new_els[file].list[*n].lo..self.new_els[file].list[*n].hi];
        let made = provs.iter().find_map(|prov| match prov {
            Prov::Made(stmt) if *stmt != 0 => Some(*stmt),
            _ => None,
        });
        made.or_else(|| provs.iter().find_map(Pairs::carrier)).unwrap_or(0)
    }

    /// The move or copy statement that carries a token.
    pub(crate) fn carrier(prov: &Prov) -> Option<usize> {
        match prov {
            Prov::Old {
                carry: Carry::Move(stmt) | Carry::Copy(stmt),
                ..
            } => Some(*stmt),
            _ => None,
        }
    }
}

impl Record {
    pub(crate) fn of(kind: Kind, (old, new): (Vec<At>, Vec<At>), stmts: BTreeSet<usize>) -> Record {
        Record {
            kind,
            old,
            new,
            stmts,
            changed: false,
            own: false,
            stated: false,
            with_file: None,
        }
    }
}

/// The longest common run of two lists of lengths `k` and `m`.
pub(crate) struct Lcs {
    pub(crate) k: usize,
    pub(crate) m: usize,
}

impl Lcs {
    /// The pairs of indexes of the longest common run, in order, by the equality `eq`.
    pub(crate) fn run(&self, eq: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
        let (k, m) = (self.k, self.m);
        let mut table = vec![vec![0usize; m + 1]; k + 1];
        let cells: Vec<(usize, usize)> = (0..k).rev().flat_map(|i| (0..m).rev().map(move |j| (i, j))).collect();
        for (i, j) in cells {
            table[i][j] = if eq(i, j) {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
        let walk = std::iter::successors(Some((0usize, 0usize)), |(i, j)| {
            (*i < k && *j < m).then(|| match () {
                () if eq(*i, *j) => (i + 1, j + 1),
                () if table[i + 1][*j] >= table[*i][j + 1] => (i + 1, *j),
                () => (*i, j + 1),
            })
        });
        walk.filter(|(i, j)| *i < k && *j < m && eq(*i, *j)).collect()
    }
}
