//! The walk of the graph of the mentions for `Keys::reach_hash`: Tarjan, with no recursion.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hasher as _;
use std::rc::Rc;

use rustc_data_structures::fingerprint::Fingerprint;
use rustc_data_structures::stable_hash::StableHasher;
use rustc_middle::ty::TyCtxt;
use rustc_span::def_id::DefId;

use super::{Keys, bytes};

/// An open item of the walk: its mentions and the index of the next one to follow.
struct Frame {
    item: DefId,
    next: Vec<DefId>,
    at: usize,
}

/// One walk from one item. It stores the hash of each part that it closes in `Keys::reach`.
pub(super) struct ReachWalk<'k, 'tcx> {
    keys: &'k Keys,
    tcx: TyCtxt<'tcx>,
    generic_places: bool,
    /// The order of each started item, and the lowest order that it reaches.
    index: HashMap<DefId, (usize, usize)>,
    on_stack: HashSet<DefId>,
    stack: Vec<DefId>,
    frames: Vec<Frame>,
    counter: usize,
}

impl<'k, 'tcx> ReachWalk<'k, 'tcx> {
    pub(super) fn new(keys: &'k Keys, tcx: TyCtxt<'tcx>, generic_places: bool) -> Self {
        Self {
            keys,
            tcx,
            generic_places,
            index: HashMap::new(),
            on_stack: HashSet::new(),
            stack: Vec::new(),
            frames: Vec::new(),
            counter: 0,
        }
    }

    pub(super) fn run(mut self, def: DefId) {
        let started = self.start(def);
        self.frames.push(started);
        while let Some(frame) = self.frames.last_mut() {
            if frame.at < frame.next.len() {
                let next = frame.next[frame.at];
                frame.at += 1;
                let item = frame.item;
                self.follow(item, next);
                continue;
            }
            let frame = self.frames.pop().expect("a frame");
            self.close(&frame);
        }
    }

    fn start(&mut self, item: DefId) -> Frame {
        self.index.insert(item, (self.counter, self.counter));
        self.counter += 1;
        self.stack.push(item);
        self.on_stack.insert(item);
        Frame {
            item,
            next: self.keys.mentions(self.tcx, item),
            at: 0,
        }
    }

    /// Follows the edge from the open item `item` to `next`.
    fn follow(&mut self, item: DefId, next: DefId) {
        if self.keys.reach.borrow().contains_key(&(next, self.generic_places)) {
            return;
        }
        match self.index.get(&next).copied() {
            None => {
                let started = self.start(next);
                self.frames.push(started);
            }
            Some((order, _)) if self.on_stack.contains(&next) => {
                let entry = self.index.get_mut(&item).expect("an open item");
                entry.1 = entry.1.min(order);
            }
            Some(_) => {}
        }
    }

    /// Closes an item with no edge left. A root of a part hashes and stores the part.
    fn close(&mut self, frame: &Frame) {
        let (order, low) = self.index[&frame.item];
        if let Some(parent) = self.frames.last() {
            let parent_entry = self.index.get_mut(&parent.item).expect("an open item");
            parent_entry.1 = parent_entry.1.min(low);
        }
        if order != low {
            return;
        }
        let members = self.pop_part(frame.item);
        let hash = self.part_hash(&members);
        let mut reach = self.keys.reach.borrow_mut();
        for member in members {
            reach.insert((member, self.generic_places), hash);
        }
    }

    /// The members of the part of the root `root`: the items on the stack above it, and the root.
    fn pop_part(&mut self, root: DefId) -> Vec<DefId> {
        let mut members = Vec::new();
        while let Some(member) = self.stack.pop() {
            self.on_stack.remove(&member);
            members.push(member);
            if member == root {
                break;
            }
        }
        members
    }

    /// The hash of a part: the facts of each member, and the hash of each part that it reaches.
    fn part_hash(&self, members: &[DefId]) -> Fingerprint {
        let (keys, tcx) = (self.keys, self.tcx);
        let mut own: Vec<(Fingerprint, Fingerprint, Rc<str>)> = Vec::new();
        let mut outside: BTreeSet<Fingerprint> = BTreeSet::new();
        for member in members {
            let (path, closure, generic, place) = keys.item(tcx, *member);
            let named = closure || (self.generic_places && generic);
            own.push((
                path,
                keys.mir(tcx, *member).unwrap_or(Fingerprint::ZERO),
                if named { place } else { Rc::from("") },
            ));
            for next in keys.mentions(tcx, *member) {
                if let Some(found) = keys.reach.borrow().get(&(next, self.generic_places)) {
                    outside.insert(*found);
                }
            }
        }
        own.sort();
        let mut hasher = StableHasher::new();
        for (path, hash, place) in &own {
            hasher.write(&bytes(*path));
            hasher.write(&bytes(*hash));
            hasher.write_u64(place.len() as u64);
            hasher.write(place.as_bytes());
        }
        for found in &outside {
            hasher.write(&bytes(*found));
        }
        hasher.finish()
    }
}
