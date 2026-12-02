//! The limits of "same code" for one node (design 111).
//!
//! - [R111.1-1] A node whose control dependence changes is never "same code": equal MIR of the
//!   node shows that its own code is equal, not that it runs under the same conditions.
//! - [R111.2-1] A node with no compiled element of its own is never "same code" from an empty
//!   compare: an added or a removed node is an addition or a removal.

use semilla_core::{Anchor, EntryKind, Segment};
use semilla_syntax::{Edit, EditKind};

use super::{NodeKind, RULE_ADD};

/// [R111.1-1] The rule of a node with equal MIR and a new control dependence.
pub(crate) const RULE_CONTROL: &str = semilla_core::report::RULE_CONTROL_MOVE;
/// [R111.2-1] The rule of an added or a removed node that owns no element of its own.
pub(crate) const RULE_NO_OWN_CODE: &str = "R111.2-1";

/// [R111.2-1] The words of the check of a node that owns no MIR element (R123-1 reads them).
pub(crate) const OWN_CODE_WORDS: &str = "no compare of its own code";

/// [R111.1-1] The words of the check before the change of the control dependence.
pub(crate) const CONTROL_WORDS: &str = "its control dependence changes: ";

/// [R111.1-1] The words of the check of a node with equal MIR.
const MIR_WORDS: &str = "equal MIR of the node";

/// [R134-2] The words of the check of a node with equal tokens at a new place.
const TOKEN_WORDS: &str = "equal tokens of the node";

/// [R134-1] The rule of a changed node whose compiled elements have no unique owner.
pub(crate) const RULE_NO_UNIQUE_OWNER: &str = "R134-1";

/// [R111.2-1] The node kind of the syntax diff for an item inside a body.
const INNER_ITEM: &str = "item_stmt";

/// The edits of a step, for the rules of the context of one node.
pub(crate) struct Context<'a> {
    pub(crate) edits: &'a [Edit],
}

impl Context<'_> {
    /// The kind of a node after the rules of design 111: a node of the kind "same code" keeps it
    /// only when it has code of its own and its control dependence does not change.
    /// [R123-4] A changed inner item owns no element of the body, so an element of the body
    /// with no owner is no doubt about this node: the node keeps the kind of R111.2-1, not the
    /// kind of R134-1.
    /// [R134-2] A node with equal tokens at a new place (a moved node of the syntax diff) whose
    /// control dependence changes is a move under a new control dependence in each run: the
    /// syntax gives the kind, and the compiled code gives only the judgment.
    pub(crate) fn kind(&self, edit: &Edit, found: NodeKind) -> NodeKind {
        let inner = [edit.node_before, edit.node_after].contains(&Some(INNER_ITEM));
        if found.kind == EntryKind::Move && edit.kind == EditKind::Moved {
            return self.control(edit).map_or(found, |change| Self::moved(TOKEN_WORDS, &change));
        }
        if found.kind != EntryKind::SameCode && !(inner && found.rule == RULE_NO_UNIQUE_OWNER) {
            return found;
        }
        let (kind, side) = match edit.kind {
            EditKind::ItemAdded | EditKind::Inserted => (EntryKind::Add, "an added"),
            EditKind::ItemRemoved | EditKind::Deleted => (EntryKind::Delete, "a removed"),
            // [R111.2-1] A changed inner item (an inner `use` line, an inner `const`) owns no
            // element of the body: the compare of the body says nothing about its meaning.
            _ if inner => {
                return NodeKind::new(
                    EntryKind::Replace,
                    false,
                    super::RULE_REPLACE,
                    format!("a changed inner item with no MIR element of its own ({RULE_NO_OWN_CODE}): {OWN_CODE_WORDS}"),
                );
            }
            _ => return self.control(edit).map_or(found, |change| Self::moved(MIR_WORDS, &change)),
        };
        // [R111.2-1] The node owns no element that differs, and it is on one side only: an inner
        // item or a declaration has no element of its own in the body, so the compare of the
        // body says nothing about it.
        NodeKind::new(
            kind,
            false,
            RULE_ADD,
            format!("{side} node with no MIR element of its own ({RULE_NO_OWN_CODE}): {OWN_CODE_WORDS}"),
        )
    }

    /// [R111.1-1] The kind of a node with equal code (`equal`: the MIR or the tokens) whose
    /// control dependence changes.
    fn moved(equal: &str, change: &str) -> NodeKind {
        NodeKind::new(EntryKind::Move, false, RULE_CONTROL, format!("{equal}, and {CONTROL_WORDS}{change}"))
    }

    /// [R111.1-1] The change of the control dependence of a node of the two trees, or `None`. The
    /// control dependence of a place is the chain of its enclosing nodes: the item and the path
    /// of its parent. It changes when the chain changes (the node moves into or out of a branch,
    /// a loop, a closure, or a `match` arm, or to another item), or when another edit of the step
    /// changes an enclosing node of a node that changes its place in the block (the condition of
    /// a branch, the guard of an arm, the head of a loop).
    fn control(&self, edit: &Edit) -> Option<String> {
        let (before, after) = (edit.before.as_ref()?, edit.after.as_ref()?);
        let (old, new) = (before.parent()?, after.parent()?);
        if old.item != new.item || old.path != new.path {
            return Some(format!("it moves from the block `{old}` to the block `{new}`"));
        }
        // A node at the same place keeps its guards: an edit of a guard is an entry of its own.
        if before == after {
            return None;
        }
        let guards = |side: usize, chain: &Anchor| {
            self.edits.iter().find_map(|other| {
                let anchor = if side == 0 { other.before.as_ref() } else { other.after.as_ref() }?;
                Self::guard(chain, anchor).then(|| anchor.to_string())
            })
        };
        guards(0, &old)
            .or_else(|| guards(1, &new))
            .map(|at| format!("an edit at `{at}` changes a node that encloses the block `{new}`"))
    }

    /// True when `other` is the place of a node that encloses the block `chain`, or a place in
    /// the head of such a node: a condition, a scrutinee, a pattern, a guard, or the iterator of
    /// a loop. A place in another block of the node (the other branch, another arm) is no head.
    fn guard(chain: &Anchor, other: &Anchor) -> bool {
        if other.item != chain.item || other.path.starts_with(&chain.path) {
            return false;
        }
        // Each prefix of the chain that ends at a statement or a tail is an enclosing node.
        chain
            .path
            .iter()
            .enumerate()
            .filter(|(_, segment)| matches!(segment, Segment::Stmt(_) | Segment::Tail))
            .any(|(at, _)| {
                other.path.starts_with(&chain.path[..=at])
                    && other.path.get(at + 1).is_none_or(|segment| match segment {
                        Segment::Role(role) => {
                            !matches!(role.as_str(), "then" | "else" | "body") && role.rsplit_once('.').is_none_or(|(_, last)| last != "body")
                        }
                        Segment::Stmt(_) | Segment::Tail => true,
                    })
            })
    }
}

#[cfg(test)]
mod tests;
