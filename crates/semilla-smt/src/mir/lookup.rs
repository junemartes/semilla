//! The interface of a check to the trees of its caller: the forms of the bodies of a tree, the
//! rename of a text, and the test of the step.
//!
//! The caller asks for a form only when the check needs it, so a check decodes only the bodies
//! that it reads. The old tree and the new tree of one check have the same type.

use std::sync::Arc;

use super::Ir;

/// The forms of the bodies of a tree, by name.
pub trait Bodies {
    /// The form of the body with this name, or `None` if the tree has no form of it.
    fn body(&self, name: &str) -> Option<Arc<Ir>>;
}

/// The test of a step on a body of the workspace.
pub trait Changes {
    /// True if the step changes the body with this name (an added or a removed body counts).
    fn changed(&self, name: &str) -> bool;
}

/// One tree of the workspace for a check: its bodies, the rename of its texts, and the types of
/// the other inputs of a check on it.
pub trait Lookup: Bodies {
    /// The test of the step of the check.
    type Changes: Changes;
    /// The bodies of the intent crate of a property check (closures, relations).
    type Own: Bodies;

    /// The text of the new tree for a callee text of this tree: the rename map of the step for
    /// the old tree, the identity for the new tree.
    fn rename(&self, text: &str) -> String;
}
