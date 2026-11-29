//! The two trees and the intent crate of a property check as one workspace of the machine.

use std::cell::RefCell;

use super::{AFTER, Arc, BEFORE, BTreeMap, Bodies, Changes, Ir, Lookup, Version, prefixed, record_name};

/// One workspace for the runs of a property check: a name with the prefix `before::` is a body
/// of the old tree, a name with the prefix `after::` a body of the new tree, and each other name
/// a body of the intent crate. A callee of a body of a tree keeps the prefix of its tree.
pub(super) struct Joined<'a, L: Lookup> {
    old: &'a Version<'a, L>,
    new: &'a Version<'a, L>,
    own: &'a L::Own,
    /// The forms of the trees with the prefixes, made one time each.
    cache: RefCell<BTreeMap<String, Option<Arc<Ir>>>>,
}

impl<'a, L: Lookup> Joined<'a, L> {
    pub(super) fn new(old: &'a Version<'a, L>, new: &'a Version<'a, L>, own: &'a L::Own) -> Self {
        Joined {
            old,
            new,
            own,
            cache: RefCell::new(BTreeMap::new()),
        }
    }
}

impl<L: Lookup> Bodies for Joined<'_, L> {
    fn body(&self, name: &str) -> Option<Arc<Ir>> {
        if let Some(found) = self.cache.borrow().get(name) {
            return found.clone();
        }
        let form = match record_name(name) {
            (BEFORE, rest) => self.old.workspace.body(rest).map(|ir| Arc::new(prefixed(&ir, BEFORE))),
            (AFTER, rest) => self.new.workspace.body(rest).map(|ir| Arc::new(prefixed(&ir, AFTER))),
            _ => self.own.body(name),
        };
        self.cache.borrow_mut().insert(name.to_string(), form.clone());
        form
    }
}

impl<L: Lookup> Changes for Joined<'_, L> {
    /// A body of a tree that the step changes. A body of the intent crate is not a body of the
    /// step.
    fn changed(&self, name: &str) -> bool {
        match record_name(name) {
            (BEFORE, rest) => self.old.changed.changed(rest),
            (AFTER, rest) => self.new.changed.changed(rest),
            _ => false,
        }
    }
}

impl<L: Lookup> Lookup for Joined<'_, L> {
    type Changes = Self;
    type Own = L::Own;

    /// One function that the step does not change is one function in the two trees: its text
    /// loses the prefix of its tree.
    fn rename(&self, text: &str) -> String {
        match record_name(text) {
            (BEFORE, rest) if !self.old.changed.changed(rest) => text[BEFORE.len()..].to_string(),
            (AFTER, rest) if !self.new.changed.changed(rest) => text[AFTER.len()..].to_string(),
            _ => text.to_string(),
        }
    }
}
