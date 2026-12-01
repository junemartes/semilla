//! [R119-15] The node of an added or a removed member is one edit. A member is a node of an
//! item with a name: a field, a variant, a parameter of a function. Each changed node of a use
//! of the member (a field of a struct literal, a pattern, a `match` arm, a call) is an edit of
//! its own: the uses in one item make one entry. The declaration nodes stay in the entry of the
//! member, so the `added` or the `removed` statement of the member states that entry, and each
//! use is stated by its own fact or is a proposal of Semilla.
//!
//! [R119-27] The member list of an item is a part of the member that changes the list: an edit
//! of the head of an item whose only difference is the delimiters of its member list (a unit
//! variant that gets a field: `Other` becomes `Other( )`) joins the entry of the member.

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

    /// True for a node of a member of the trees of the map ([`Self::member_edit`]).
    fn is_member(&self, edit: &Edit) -> bool {
        Self::member_edit(self.trees, edit)
    }

    /// True for a node that adds or removes a member: a field or a variant of a type that the
    /// two trees have, or a parameter of a function signature.
    pub(crate) fn member_edit(trees: [&Workspace; 2], edit: &Edit) -> bool {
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
            && super::item_kind(Some(anchor), trees[side]).is_some_and(|kind| matches!(kind, ItemKind::Field | ItemKind::Variant));
        (parameter || field) && super::is_type_change(edit, trees)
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
    /// R120.5-1). [R119-27] Then the edit of the delimiters of a member list joins the entry of
    /// the member that changes the list.
    pub(crate) fn split(&self, outcome: &mut StepOutcome, map: &mut AstMap) {
        self.uses(outcome)
            .into_values()
            .for_each(|nodes| super::split_off(outcome, self.trees, map, self.indices, &nodes));
        let sites = self.list_sites(outcome);
        super::join_each(outcome, map, self.indices, &sites);
    }

    /// [R119-27] For each edit of the delimiters of a member list: the edit and each member edit
    /// of its item (an added or a removed member of the item, the edit of its member list).
    fn list_sites(&self, outcome: &StepOutcome) -> Vec<BTreeSet<usize>> {
        let item_of = |index: usize| outcome.edits[index].anchor().map(|anchor| anchor.item.clone());
        self.indices
            .iter()
            .copied()
            .filter(|index| outcome.edits[*index].kind == EditKind::Signature && Self::delimiters_only(self.trees, &outcome.edits[*index]))
            .filter_map(|index| Some((index, item_of(index)?)))
            .map(|(index, item)| {
                let members = self.indices.iter().copied().filter(|other| {
                    let edit = &outcome.edits[*other];
                    let list = edit.kind == EditKind::Members && item_of(*other).as_ref() == Some(&item);
                    let member = self.is_member(edit) && item_of(*other).is_some_and(|path| path.starts_with(&format!("{item}.")));
                    list || member
                });
                std::iter::once(index).chain(members).collect::<BTreeSet<usize>>()
            })
            .filter(|site| site.len() > 1)
            .collect()
    }

    /// [R119-27] True for an edit of the member list of an item: the edit of its member list,
    /// or an edit of its head whose only difference is the delimiters of the member list.
    pub(crate) fn list_edit(trees: [&Workspace; 2], edit: &Edit) -> bool {
        let whole = [&edit.before, &edit.after]
            .iter()
            .all(|anchor| anchor.as_ref().is_some_and(|anchor| anchor.path.is_empty()));
        whole && (edit.kind == EditKind::Members || (edit.kind == EditKind::Signature && Self::delimiters_only(trees, edit)))
    }

    /// [R119-27] True when the head of the item of an edit has the same tokens on the two sides
    /// without its member list: the edit changes only the delimiters of the list.
    fn delimiters_only(trees: [&Workspace; 2], edit: &Edit) -> bool {
        let [Some(old), Some(new)] = [0, 1].map(|side| {
            let anchor = if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }?;
            let item = trees[side].items.get(&anchor.item).filter(|_| anchor.path.is_empty())?;
            matches!(item.kind, ItemKind::Struct | ItemKind::Variant)
                .then(|| Self::head_tokens(trees[side], item))
                .flatten()
        }) else {
            return false;
        };
        old == new
    }

    /// [R119-27] The tokens of the head of an item without its member list: each token of the
    /// node of the item that is not trivia and that is not in an attribute, in the visibility,
    /// or in the field list.
    fn head_tokens(tree: &Workspace, item: &semilla_syntax::Item) -> Option<Vec<String>> {
        use semilla_syntax::rs::{self, AstNode, Edition, SyntaxElement, SyntaxKind, TextRange, TextSize};
        let (start, end) = crate::macros::Lines::item(tree, item)?;
        let text = tree.rust_files.get(&item.file)?;
        let (source, _) = rs::parse_checked(text, Edition::CURRENT);
        let range = TextRange::new(TextSize::try_from(start).ok()?, TextSize::try_from(end).ok()?);
        let covering = match source.syntax().covering_element(range) {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(token) => token.parent(),
        }?;
        let node = covering.ancestors().find(|node| rs::code_range(node) == (start..end))?;
        let outside = [
            SyntaxKind::ATTR,
            SyntaxKind::VISIBILITY,
            SyntaxKind::RECORD_FIELD_LIST,
            SyntaxKind::TUPLE_FIELD_LIST,
        ];
        Some(
            node.children_with_tokens()
                .filter(|child| !outside.contains(&child.kind()))
                .flat_map(|child| match child {
                    SyntaxElement::Node(inner) => inner.descendants_with_tokens().filter_map(SyntaxElement::into_token).collect(),
                    SyntaxElement::Token(token) => vec![token],
                })
                .filter(|token| !token.kind().is_trivia())
                .map(|token| token.text().to_string())
                .collect(),
        )
    }
}
