//! [R94.3-1] [R94.3-2] [R94.4-1] [R94.4-2] [R94.4-3] The kind of one node of an extracted or an
//! inlined variable, or of a statement or an arm with a new place in its block.

use std::collections::BTreeSet;

use semilla_core::{Anchor, EntryKind};
use semilla_syntax::{Edit, Workspace};

use super::{
    RULE_INDEPENDENT, RULE_ORDER, RULE_PURE_CALL, RULE_REGION_ORDER, RULE_REGION_VARIABLE, RULE_SAME_ORDER, RULE_VARIABLE, RULE_VARIABLE_ORDER,
    arm_index, arm_patterns, block_of, body_of, dependence_text, disjoint, kind_of,
};
use crate::diffmap::NodeKind;
use crate::{BodyStatus, MirReorder, StepOutcome};

/// A node kind of a transformation, with no syntax-only mark.
fn node(kind: EntryKind, rule: &'static str, check: String, order: Option<String>) -> NodeKind {
    NodeKind {
        kind,
        syntax_only: false,
        rule,
        check,
        order,
    }
}

/// The parts of the body of one open node that the rules of its kind read.
pub(super) struct OpenNode<'a> {
    trees: [&'a Workspace; 2],
    outcome: &'a StepOutcome,
    index: usize,
    edit: &'a Edit,
    status: Option<&'a BodyStatus>,
    /// [R95.1-1] [R95.1-2] The new order of the region of the node: the node owns no element of
    /// a real edit of the body (the residue), and each other edit keeps its own kind.
    reorder: Option<&'a MirReorder>,
    partial: bool,
    /// The text of the calls with no effect (R95.2-1), or an empty text.
    pure: String,
    /// The text of a check of a region, or an empty text.
    region: &'static str,
}

impl<'a> OpenNode<'a> {
    /// The parts of the node of an edit, or `None` if the edit has no anchor.
    pub(super) fn new(trees: [&'a Workspace; 2], outcome: &'a StepOutcome, index: usize) -> Option<Self> {
        let edit = &outcome.edits[index];
        let anchor = edit.after.as_ref().or(edit.before.as_ref())?;
        let compared = body_of(outcome, &anchor.item);
        let status = compared.map(|body| &body.status);
        let mir = outcome.report.node_mir.get(&index);
        let reorder = compared
            .and_then(|body| body.elements.as_ref())
            .and_then(|diff| diff.reorder.as_ref())
            .filter(|reorder| mir.is_none_or(|mir| (0..2).all(|side| mir.places[side].iter().all(|place| !reorder.residue[side].contains(place)))));
        let partial = reorder.is_some_and(|reorder| reorder.residue.iter().any(|list| !list.is_empty()));
        let pure = reorder.map_or(String::new(), |reorder| {
            if reorder.pure_calls > 0 {
                format!("; the effect summary of {} call(s) has no effect ({RULE_PURE_CALL})", reorder.pure_calls)
            } else {
                String::new()
            }
        });
        let region = if partial {
            "; the check reads the region: the other edits of the body are real edits"
        } else {
            ""
        };
        Some(OpenNode {
            trees,
            outcome,
            index,
            edit,
            status,
            reorder,
            partial,
            pure,
            region,
        })
    }

    /// [R94.3-1] [R94.3-2] The kind of a node of an extracted or an inlined variable.
    pub(super) fn variable(&self, inline: bool) -> NodeKind {
        let (pure, region) = (&self.pure, self.region);
        let kind = kind_of(inline);
        // A node of the variable that owns no element that differs, in a body whose
        // elements that differ each have an other owner (design 41.7: the edit is idle).
        let idle = self
            .outcome
            .report
            .node_mir
            .get(&self.index)
            .is_some_and(|mir| mir.equal && !mir.doubt && mir.places.iter().all(BTreeSet::is_empty));
        let rule = if self.partial {
            RULE_REGION_VARIABLE
        } else if self.reorder.is_some_and(|reorder| reorder.pure_calls > 0 && reorder.flips > 0) {
            RULE_PURE_CALL
        } else {
            RULE_VARIABLE
        };
        match (self.status, self.reorder) {
            (Some(BodyStatus::Equal { .. }), _) => node(
                kind,
                RULE_VARIABLE,
                "equal MIR after the normal form (the copy and move chains of a local)".into(),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder)) if reorder.flips == 0 => node(
                kind,
                rule,
                format!("equal MIR after the normal form, under one map of the locals and the blocks{region}"),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder)) if reorder.dependent.is_empty() => node(
                kind,
                rule,
                format!(
                    "the MIR differs only in the order of {} pair(s) of independent parts{pure}{region}",
                    reorder.flips
                ),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder)) => {
                let cause = format!(
                    "the place where the value is evaluated moves: {}",
                    dependence_text(self.trees[0], &reorder.dependent)
                );
                node(kind, RULE_VARIABLE_ORDER, cause.clone(), Some(cause))
            }
            (Some(BodyStatus::Different { .. }), None) if idle => node(
                kind,
                RULE_VARIABLE,
                "equal MIR at its place: each element that differs is an element of an other edit".into(),
                None,
            ),
            // [R94.3-2] The MIR changes more than the order (an evaluation more or less):
            // a real edit.
            _ => node(
                EntryKind::Replace,
                RULE_VARIABLE_ORDER,
                format!(
                    "an {} variable: the MIR is not equal after the normal form, and it is not a new order of the same parts",
                    if inline { "inlined" } else { "extracted" }
                ),
                None,
            ),
        }
    }

    /// [R94.4-3] The cause of two arms whose patterns can both match one value.
    fn overlap(&self, old: &Anchor, new: &Anchor) -> Option<String> {
        match arm_index(new).and_then(|to| arm_patterns(self.trees[0], old, to)) {
            Some((own, passed)) => passed
                .iter()
                .find(|other| !disjoint(&own, other))
                .map(|other| format!("the patterns `{own}` and `{other}` can both match one value")),
            None => Some("the patterns of the arms are not known".to_string()),
        }
    }

    /// [R94.4-1] [R94.4-2] [R94.4-3] The kind of a node of a statement or an arm with a new
    /// place in its block, or `None` if the node keeps its kind.
    pub(super) fn moved(&self, arm: bool) -> Option<NodeKind> {
        let (pure, region) = (&self.pure, self.region);
        let (Some(old), Some(new)) = (self.edit.before.as_ref(), self.edit.after.as_ref()) else {
            return None;
        };
        // A statement that moves to a different block keeps the kind "move".
        if block_of(old) != block_of(new) {
            return None;
        }
        let overlap = if arm { self.overlap(old, new) } else { None };
        let what = if arm { "arms" } else { "statements" };
        let pure_rule = if self.reorder.is_some_and(|reorder| reorder.pure_calls > 0) {
            RULE_PURE_CALL
        } else {
            RULE_INDEPENDENT
        };
        let (same_rule, independent_rule) = if self.partial {
            (RULE_REGION_ORDER, RULE_REGION_ORDER)
        } else {
            (RULE_SAME_ORDER, pure_rule)
        };
        let found = match (self.status, self.reorder, overlap) {
            (_, _, Some(cause)) => node(EntryKind::Reorder, RULE_ORDER, cause.clone(), Some(cause)),
            (Some(BodyStatus::Equal { .. }), _, None) => node(
                EntryKind::Reorder,
                RULE_SAME_ORDER,
                format!("the {what} in another order; the compiled code is the same"),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder), None) if reorder.flips == 0 => node(
                EntryKind::Reorder,
                same_rule,
                format!(
                    "the {what} in another order; the MIR is equal under one map of the locals and the blocks: the compiled code is the same{region}"
                ),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder), None) if reorder.dependent.is_empty() => node(
                EntryKind::Reorder,
                independent_rule,
                format!(
                    "the {what} in another order; the parts are independent ({} pair(s) of MIR elements change order{pure}){region}",
                    reorder.flips
                ),
                None,
            ),
            (Some(BodyStatus::Different { .. }), Some(reorder), None) => {
                let cause = dependence_text(self.trees[0], &reorder.dependent);
                node(EntryKind::Reorder, RULE_ORDER, cause.clone(), Some(cause))
            }
            // The MIR changes more than the order: the node keeps its kind.
            _ => return None,
        };
        Some(found)
    }
}
