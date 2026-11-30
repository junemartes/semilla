//! [R119-15] The node of an added or a removed member is one edit. A member is a node of an
//! item with a name: a field, a variant, a parameter of a function. Each changed node of a use
//! of the member (a field of a struct literal, a pattern, a `match` arm, a call) is an edit of
//! its own: the uses in one item make one entry. The declaration nodes stay in the entry of the
//! member, so the `added` or the `removed` statement of the member states that entry, and each
//! use is stated by its own fact or is a proposal of Semilla.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::AstMap;
use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

use crate::StepOutcome;

/// The nodes of the map of one step, with the two trees.
pub(crate) struct Members<'a> {
    trees: [&'a Workspace; 2],
    indices: &'a [usize],
}

impl<'a> Members<'a> {
    pub(crate) fn new(trees: [&'a Workspace; 2], indices: &'a [usize]) -> Self {
        Members { trees, indices }
    }

    /// True for a node that adds or removes a member: a field or a variant of a type that the
    /// two trees have, or a parameter of a function signature.
    fn is_member(&self, edit: &Edit) -> bool {
        // A part of a signature on one side only is an added or a removed part.
        let (anchor, side) = match (edit.kind, &edit.before, &edit.after) {
            (EditKind::ItemAdded | EditKind::Inserted, _, after) | (EditKind::Signature, None, after) => (after.as_ref(), 1),
            (EditKind::ItemRemoved | EditKind::Deleted, before, _) | (EditKind::Signature, before, None) => (before.as_ref(), 0),
            _ => (None, 0),
        };
        let Some(anchor) = anchor else { return false };
        let segments: Vec<String> = anchor.path.iter().map(ToString::to_string).collect();
        let parameter = matches!(segments.as_slice(), [sig, param] if sig == "sig" && param.starts_with("param["));
        let field = anchor.path.is_empty()
            && super::item_kind(Some(anchor), self.trees[side]).is_some_and(|kind| matches!(kind, ItemKind::Field | ItemKind::Variant));
        (parameter || field) && super::is_type_change(edit, self.trees)
    }

    /// The use nodes of each fact with a member node, grouped by the fact and the item of the
    /// use: each node of the fact that is no declaration node and that is not in the node of a
    /// member of the fact (a field of a new variant stays with the variant).
    fn uses(&self, outcome: &StepOutcome) -> BTreeMap<(usize, String), BTreeSet<usize>> {
        let fact_of = |index: &usize| outcome.fact_of.get(*index).copied().flatten();
        let members: BTreeMap<usize, Vec<String>> = self
            .indices
            .iter()
            .filter(|index| self.is_member(&outcome.edits[**index]))
            .filter_map(|index| Some((fact_of(index)?, outcome.edits[*index].anchor()?.to_string())))
            .fold(BTreeMap::new(), |mut members, (fact, item)| {
                members.entry(fact).or_insert_with(Vec::new).push(item);
                members
            });
        // The place of a node is in a member when it is the place of the member or a place under
        // it (`E::V.f` under `E::V`, `f/sig/param[b]` itself).
        let inside = |place: &str, of: &[String]| {
            of.iter()
                .any(|member| place == member || [".", "::", "/"].iter().any(|sep| place.starts_with(&format!("{member}{sep}"))))
        };
        self.indices
            .iter()
            .filter_map(|index| Some((*index, fact_of(index)?)))
            .filter_map(|(index, fact)| Some((index, fact, members.get(&fact)?)))
            .filter(|(index, _, _)| !super::is_type_change(&outcome.edits[*index], self.trees))
            .filter_map(|(index, fact, of)| Some((index, fact, of, outcome.edits[index].anchor()?)))
            .filter(|(_, _, of, anchor)| !inside(&anchor.to_string(), of))
            .fold(BTreeMap::new(), |mut groups, (index, fact, _, anchor)| {
                let item = anchor.item.clone();
                groups.entry((fact, item)).or_insert_with(BTreeSet::new).insert(index);
                groups
            })
    }

    /// Moves the uses of each item to an entry of their own (R97.4-1, with the trim of
    /// R120.5-1).
    pub(crate) fn split(&self, outcome: &mut StepOutcome, map: &mut AstMap) {
        self.uses(outcome)
            .into_values()
            .for_each(|nodes| super::split_off(outcome, self.trees, map, self.indices, &nodes));
    }
}
