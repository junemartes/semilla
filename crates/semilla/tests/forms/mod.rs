//! The trees of a check in a test: the records of a tree with the find function of the test,
//! and the set of the changed bodies. A test renames no path.

use std::collections::BTreeSet;
use std::sync::Arc;

use semilla_normal::BodyRecord;
use semilla_smt::mir::{Bodies, Changes, Ir, Lookup};

/// The records of one tree. The trees of one check share one find function.
pub(crate) struct Records<'a, F> {
    pub(crate) records: &'a [BodyRecord],
    pub(crate) find: &'a F,
}

impl<F: Fn(&[BodyRecord], &str) -> Option<Arc<Ir>>> Bodies for Records<'_, F> {
    fn body(&self, name: &str) -> Option<Arc<Ir>> {
        (self.find)(self.records, name)
    }
}

impl<'a, F: Fn(&[BodyRecord], &str) -> Option<Arc<Ir>>> Lookup for Records<'a, F> {
    type Changes = Names<'a>;
    type Own = Self;

    fn rename(&self, text: &str) -> String {
        text.to_string()
    }
}

/// The bodies that the step changes, by name.
pub(crate) struct Names<'a>(pub(crate) &'a BTreeSet<String>);

impl Changes for Names<'_> {
    fn changed(&self, name: &str) -> bool {
        self.0.contains(name)
    }
}
