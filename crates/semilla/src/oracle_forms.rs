//! The trees of a step as the solver reads them: the form of a body by its name, the rename of
//! a text of the old tree, and the set of the changed bodies.

use std::collections::BTreeSet;
use std::sync::Arc;

use semilla_smt::mir::{Bodies, Changes, Ir, Lookup};

use super::{EquivSide, record_form};

/// One tree of a check. The solver decodes the form of a record only when it asks for it.
pub(crate) struct TreeForms<'a> {
    pub(crate) side: &'a EquivSide<'a>,
    /// The target and the build settings of the record that asks (empty: any target).
    pub(crate) target: &'a str,
    pub(crate) unit: &'a str,
    pub(crate) rename: Rename<'a>,
}

/// The map of a callee text of a tree to the text of the new tree.
#[derive(Clone, Copy)]
pub(crate) enum Rename<'a> {
    /// The rename map of the step (the old tree).
    Paths(&'a [(String, String)]),
    /// The identity (the new tree, or a check with no rename).
    Same,
}

impl<'a> TreeForms<'a> {
    /// A tree whose records of any target count (the trees of a claim check).
    pub(crate) fn any_target(side: &'a EquivSide<'a>, rename: Rename<'a>) -> Self {
        TreeForms {
            side,
            target: "",
            unit: "",
            rename,
        }
    }
}

impl Rename<'_> {
    pub(crate) fn text(self, text: &str) -> String {
        match self {
            Rename::Paths(renames) => semilla_normal::paths::rename(text, renames),
            Rename::Same => text.to_string(),
        }
    }
}

impl Bodies for TreeForms<'_> {
    fn body(&self, name: &str) -> Option<Arc<Ir>> {
        self.side.find(name, self.target, self.unit).and_then(record_form)
    }
}

impl<'a> Lookup for TreeForms<'a> {
    type Changes = ChangedSet<'a>;
    type Own = OwnForms<'a>;

    fn rename(&self, text: &str) -> String {
        self.rename.text(text)
    }
}

/// The bodies that the step changes, by name.
pub(crate) struct ChangedSet<'a>(pub(crate) &'a BTreeSet<String>);

impl Changes for ChangedSet<'_> {
    fn changed(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}

/// The bodies of the intent crate with a form, by record name.
pub(crate) struct OwnForms<'a>(pub(crate) &'a [semilla_normal::BodyRecord]);

impl Bodies for OwnForms<'_> {
    fn body(&self, name: &str) -> Option<Arc<Ir>> {
        self.0
            .iter()
            .find(|record| record.name == name && record.q.is_some())
            .and_then(record_form)
    }
}
