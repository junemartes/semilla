//! The map of the diff (design 90): the MIR alignment of each body pair, its projection onto
//! the syntax tree, and the one fact.
//!
//! - The alignment (R90.1-1) is the element compare of design 40.3 with one more step: the
//!   elements that differ pair inside each aligned region (`semilla_normal::elements`). The
//!   owner rule of design 40.3 gives each element that differs the smallest changed node that
//!   contains it. `owners::assign` keeps the result of each node (`StepReport::node_mir`).
//! - The projection (R90.2-1 to R90.2-6) gives each changed node of the syntax diff one kind.
//!   A node with no MIR element keeps the matcher of today, with the mark "syntax only".
//! - The one fact (R90.3-1): each entry of the map is a fact of the step with its kind, its
//!   nodes, its source, and its check. A fact of the agent is the source of its entries.
//!
//! - Design 92: a syntax-only node with no partner is an addition or a removal (R92.3-1), the
//!   nodes of one change make one entry (R92.6-1), and an entry has one kind (R92.7-1).
//!
//! Each rule reads data that the step already has: no search, no solver.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::front::WAITS;
use semilla_core::{Anchor, AstEntry, AstMap, AstState, Compare, EntryKind, Fact, NodeMir, Position};
use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

use crate::StepOutcome;

mod control;
pub(crate) mod inner;
mod member;
mod trim;
pub(crate) use control::{CONTROL_WORDS, RULE_CONTROL};
pub(crate) use member::Members;

pub const RULE_SAME: &str = "R90.2-1";

/// [R90.2-1] The check words of an entry whose nodes each align with an equal MIR element.
pub(crate) const SAME_WORDS: &str = "equal MIR";
pub const RULE_REPLACE: &str = "R90.2-2";
pub const RULE_ADD: &str = "R90.2-3";
pub const RULE_TYPE: &str = "R90.2-4";
pub const RULE_PAIR: &str = "R90.2-5";
pub const RULE_SYNTAX: &str = "R90.2-6";
pub const RULE_OPEN: &str = "R90.6-1";
pub const RULE_NO_PARTNER: &str = "R92.3-1";
pub const RULE_NO_EDIT: &str = "R92.4-1";

/// The kind of one changed node, with the mark "syntax only" and the check.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct NodeKind {
    pub kind: EntryKind,
    pub syntax_only: bool,
    /// The rule of the check.
    pub rule: &'static str,
    /// What the check found.
    pub check: String,
    /// [R94.3-2] [R94.4-3] The cause of the mark "the order can matter" (design 94).
    pub order: Option<String>,
}

/// [R93.1-1] The read form of a [`NodeKind`] (the stored form of a step result): the rule is
/// a text, and the read keeps each text one time.
#[derive(serde::Deserialize)]
struct NodeKindRead {
    kind: EntryKind,
    syntax_only: bool,
    rule: String,
    check: String,
    order: Option<String>,
}

impl<'de> serde::Deserialize<'de> for NodeKind {
    fn deserialize<D: serde::Deserializer<'de>>(reader: D) -> Result<NodeKind, D::Error> {
        let read = <NodeKindRead as serde::Deserialize>::deserialize(reader)?;
        Ok(NodeKind {
            kind: read.kind,
            syntax_only: read.syntax_only,
            rule: semilla_core::stored::static_text(&read.rule),
            check: read.check,
            order: read.order,
        })
    }
}

impl NodeKind {
    fn new(kind: EntryKind, syntax_only: bool, rule: &'static str, check: String) -> NodeKind {
        NodeKind {
            kind,
            syntax_only,
            rule,
            check,
            order: None,
        }
    }
}

/// [R94.1-1] The kind of a node from the transformations of the step (design 94), else `found`.
fn transformed(outcome: &StepOutcome, index: usize, found: NodeKind) -> NodeKind {
    match outcome.transforms.nodes.get(&index) {
        Some(kind) if !found.syntax_only => kind.clone(),
        _ => found,
    }
}

/// The kind of the item of an anchor of one side.
fn item_kind(anchor: Option<&semilla_core::Anchor>, tree: &Workspace) -> Option<ItemKind> {
    anchor.and_then(|anchor| tree.items.get(&anchor.item)).map(|item| item.kind)
}

/// [R120.7-1] [R123-9] True for the kind of an item whose type the compiler gives (the name
/// record, `y`): a `const`, a `static`, a type alias or an associated type, a field, a function.
fn declared(kind: Option<ItemKind>) -> bool {
    matches!(
        kind,
        Some(ItemKind::Const | ItemKind::Static | ItemKind::Type | ItemKind::Field | ItemKind::Fn)
    )
}

/// [R120.7-1] [R123-9] True for an edit of the type of a declaration (a signature edit, or a
/// changed field) whose type by the compiler (`type_of`, `fn_sig`, the name record) is the same
/// in the two trees: an alias in the type is its target. With no record of a tree: false.
fn same_value_type(edit: &Edit, trees: [&Workspace; 2]) -> bool {
    // The type of a declaration: a signature (not a body that a trait method gets or loses), a
    // changed node of a field, or a changed node of the signature of a function. A changed node
    // of a body is code.
    let declaration = [(&edit.before, trees[0]), (&edit.after, trees[1])].iter().all(|(anchor, tree)| {
        anchor.as_ref().is_some_and(|anchor| {
            item_kind(Some(anchor), tree) == Some(ItemKind::Field) || anchor.path.first().is_some_and(|segment| segment.to_string() == "sig")
        })
    });
    let body = [edit.node_before, edit.node_after].contains(&Some("body"));
    let typed = (edit.kind == EditKind::Signature && !body) || (matches!(edit.kind, EditKind::Modified | EditKind::Replaced) && declaration);
    let [Some(old), Some(new)] = [(&edit.before, trees[0]), (&edit.after, trees[1])].map(|(anchor, tree)| {
        let anchor = anchor.as_ref()?;
        declared(item_kind(Some(anchor), tree)).then(|| tree.value_type(&anchor.item)).flatten()
    }) else {
        return false;
    };
    typed && old == new
}

/// [R120.7-1] True for an edit of a `const` or a `static`: its value is in the compiled code of
/// its uses.
fn value_item(edit: &Edit, trees: [&Workspace; 2]) -> bool {
    matches!(item_kind(edit.after.as_ref(), trees[1]), Some(ItemKind::Const | ItemKind::Static))
}

/// [R120.7-3] [R123-9] The versions whose trees have no name record, for a signature edit of a
/// declaration whose type the compiler gives: its kind needs the type by the compiler, so it
/// waits for the front end. `None` when each tree has its record, or for an edit of another item.
fn value_type_waits(edit: &Edit, trees: [&Workspace; 2]) -> Option<String> {
    let value = |anchor: &Option<semilla_core::Anchor>, tree: &Workspace| declared(item_kind(anchor.as_ref(), tree));
    let both = edit.kind == EditKind::Signature && value(&edit.before, trees[0]) && value(&edit.after, trees[1]);
    let versions: Vec<&str> = ["the old version", "the new version"]
        .into_iter()
        .zip(trees)
        .filter(|(_, tree)| tree.names.get().is_none())
        .map(|(version, _)| version)
        .collect();
    (both && !versions.is_empty()).then(|| versions.join(" and "))
}

/// The type of a field (`T.x`) or the enum of a variant (`E::V`).
fn owner_type(path: &str, kind: ItemKind) -> &str {
    let cut = if kind == ItemKind::Field { path.rfind('.') } else { path.rfind("::") };
    cut.map_or(path, |at| &path[..at])
}

/// [R90.2-4] True for a node of a declaration whose change is a type change: a signature (not
/// of a macro definition: it has no MIR, R90.2-6), the member list of a struct or an enum, and
/// a field or a variant of a type that the two trees have (a field of an added type is a part
/// of the addition).
fn is_type_change(edit: &Edit, trees: [&Workspace; 2]) -> bool {
    let kinds = [item_kind(edit.before.as_ref(), trees[0]), item_kind(edit.after.as_ref(), trees[1])];
    // [R92.6-1] An added or a removed part of a signature (a parameter, a bound, a return
    // type): a part of the signature that changes.
    let in_signature = [&edit.before, &edit.after]
        .iter()
        .filter_map(|anchor| anchor.as_ref())
        .any(|anchor| anchor.path.first().is_some_and(|segment| segment.to_string() == "sig"));
    if in_signature && matches!(edit.kind, EditKind::Inserted | EditKind::Deleted) && !kinds.iter().flatten().any(|kind| *kind == ItemKind::Macro) {
        return true;
    }
    match edit.kind {
        // [R120.7-1] A `const` or a `static` whose type by the compiler is the same on the two
        // sides: the edit changes its value, not its type. [R123-9] A declaration, a field, or a
        // part of a signature whose type by the compiler is the same on the two sides.
        EditKind::Signature | EditKind::Modified | EditKind::Replaced if same_value_type(edit, trees) => false,
        // [R122-1] An impl header whose head by the compiler is the same on the two sides: the
        // edit changes the spelling of the header, not a type.
        EditKind::Signature if crate::facts::impl_head_spelling(edit, trees[0], trees[1]).is_some() => false,
        EditKind::Signature => !kinds.iter().flatten().any(|kind| *kind == ItemKind::Macro),
        // [R92.6-1] The member list of a variant is a part of the definition of its enum.
        EditKind::Members => kinds
            .iter()
            .flatten()
            .any(|kind| matches!(kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Variant)),
        EditKind::ItemAdded | EditKind::ItemRemoved | EditKind::Modified | EditKind::Replaced => {
            [&edit.before, &edit.after].iter().zip(kinds).any(|(anchor, kind)| match (anchor, kind) {
                (Some(anchor), Some(kind @ (ItemKind::Field | ItemKind::Variant))) => {
                    let owner = owner_type(&anchor.item, kind);
                    trees.iter().all(|tree| tree.items.contains_key(owner))
                }
                _ => false,
            })
        }
        _ => false,
    }
}

/// The count text of the elements of a node.
fn elements(count: usize, word: &str) -> String {
    format!("{count} {word} MIR element{}", if count == 1 { "" } else { "s" })
}

/// [R90.2-1 to R90.2-6, R90.6-1] The kind of one changed node from its MIR evidence (design
/// 90). `fact` is the fact of today that holds the node.
pub fn node_kind(edit: &Edit, mir: Option<&NodeMir>, fact: Option<&Fact>, trees: [&Workspace; 2]) -> NodeKind {
    // [R90.2-5] A rename or a move of an item (a pair of the hints, the compiler identity, or
    // the matcher): the pair passed its check, so the fact exists. A renamed local is not a
    // definition: its kind comes from the MIR.
    if let Some(fact) = fact.filter(|fact| {
        matches!(fact.category, semilla_core::Category::Rename | semilla_core::Category::Move)
            && !matches!(fact.part.as_str(), "body" | "parameter rename" | "indirect change")
    }) {
        let kind = if fact.category == semilla_core::Category::Rename {
            EntryKind::Rename
        } else {
            EntryKind::Move
        };
        return NodeKind::new(kind, false, RULE_PAIR, "the pair check holds".into());
    }
    // [R120.7-3] The kind of a changed `const` or `static` needs its type by the compiler.
    if let Some(version) = value_type_waits(edit, trees) {
        return NodeKind::new(
            EntryKind::Waits,
            false,
            RULE_VALUE_WAITS,
            format!(
                "the kind of a changed declaration needs its type by the compiler; {WAITS}: it needs the name record of the compiler for {version}"
            ),
        );
    }
    // [R90.2-4] A signature, a field, or a variant.
    if is_type_change(edit, trees) {
        return NodeKind::new(
            EntryKind::TypeChange,
            false,
            RULE_TYPE,
            "a changed declaration; the uses with a MIR change are its bodies".into(),
        );
    }
    let owned = mir
        .map(|mir| (mir.paired, mir.alone))
        .filter(|(paired, alone)| paired.iter().chain(alone).any(|count| *count > 0));
    if let Some((paired, alone)) = owned {
        // [R90.2-3] Each element of an added node is new; each element of a removed node is
        // removed. An element of the other side that the node owns is an element of an
        // enclosing node (a branch of a `match` with a new arm).
        // A whole added or removed item also owns the changed elements of its uses (a symbol
        // link, design 44): it stays an addition or a removal.
        if edit.kind == EditKind::ItemAdded {
            return NodeKind::new(EntryKind::Add, false, RULE_ADD, elements(alone[1] + paired[1], "new or changed"));
        }
        if edit.kind == EditKind::ItemRemoved {
            return NodeKind::new(EntryKind::Delete, false, RULE_ADD, elements(alone[0] + paired[0], "removed or changed"));
        }
        let added = edit.kind == EditKind::Inserted;
        let removed = edit.kind == EditKind::Deleted;
        if added && alone[1] > 0 {
            return NodeKind::new(EntryKind::Add, false, RULE_ADD, elements(alone[1], "new"));
        }
        if removed && alone[0] > 0 {
            return NodeKind::new(EntryKind::Delete, false, RULE_ADD, elements(alone[0], "removed"));
        }
        // [R90.2-2] A node with a changed element.
        let count = paired[0].max(paired[1]) + alone[0] + alone[1];
        return NodeKind::new(EntryKind::Replace, false, RULE_REPLACE, elements(count, "changed"));
    }
    // [R120.7-1] A new value of a `const` or a `static` with the same type: the compiled code
    // of its uses has the value, so the edit is no syntax only, also with no element of its own.
    if edit.kind == EditKind::Signature && same_value_type(edit, trees) && value_item(edit, trees) {
        return NodeKind::new(
            EntryKind::Replace,
            false,
            RULE_VALUE,
            "a changed declaration with the same type by the compiler; the uses with a MIR change are its bodies".into(),
        );
    }
    // [R123-9] The same type by the compiler with another text: an alias written as its target,
    // or the other way. The spelling of the type changes, not the type.
    if same_value_type(edit, trees) {
        let ty = edit
            .after
            .as_ref()
            .and_then(|anchor| trees[1].value_type(&anchor.item))
            .unwrap_or_default();
        return NodeKind::new(
            EntryKind::Replace,
            false,
            RULE_SPELLING,
            format!("the same type by the compiler (`{ty}`): the text of the declaration changes, not its type"),
        );
    }
    let mir = mir.cloned().unwrap_or_default();
    if mir.one_side {
        return match edit.kind {
            EditKind::ItemRemoved | EditKind::Deleted => NodeKind::new(EntryKind::Delete, false, RULE_ADD, "a body of the old MIR only".into()),
            EditKind::ItemAdded | EditKind::Inserted => NodeKind::new(EntryKind::Add, false, RULE_ADD, "a body of the new MIR only".into()),
            // [R120.7-2] A changed node in a body that the compare has on one side only: the
            // edit changes the node, so the kind is a change; the compare gives no element.
            _ => NodeKind::new(
                EntryKind::Replace,
                false,
                RULE_ONE_SIDE,
                "a changed node of a body that the compare has on one side only".into(),
            ),
        };
    }
    // A doc text, a comment, a visibility, and an attribute have no MIR element of their own.
    let no_element = matches!(edit.kind, EditKind::Docs | EditKind::Comment | EditKind::Visibility | EditKind::Attrs);
    if !no_element {
        // [R90.6-1] No unique answer: an element that differs with no owner, or no element data.
        if mir.doubt {
            return NodeKind::new(EntryKind::NotMapped, false, RULE_OPEN, "the alignment gives no unique answer".into());
        }
        // [R90.2-1] Each element of the node aligns with an equal element.
        if mir.equal {
            return NodeKind::new(EntryKind::SameCode, false, RULE_SAME, SAME_WORDS.into());
        }
    }
    // [R90.2-6] No MIR element: the matcher of today.
    let kind = match edit.kind {
        EditKind::ItemAdded | EditKind::Inserted => EntryKind::Add,
        EditKind::ItemRemoved | EditKind::Deleted => EntryKind::Delete,
        EditKind::Moved => EntryKind::Move,
        _ => EntryKind::Replace,
    };
    NodeKind::new(kind, true, RULE_SYNTAX, "no MIR element; the matcher".into())
}

/// [R90.2-1] Gives each node of the map its kind and its entry, after the AST pass of design 79
/// (`astmap::apply`). `indices` has the index of the edit of each entry. A node that the
/// projection decides is mapped (R90.6-1: only a node with no unique answer is not mapped).
/// Returns the entries that are not mapped now and were mapped by the AST pass: they need a
/// template.
pub(crate) fn nodes(outcome: &StepOutcome, trees: [&Workspace; 2], map: &mut AstMap, indices: &[usize]) -> Vec<usize> {
    let mut open = Vec::new();
    let context = control::Context { edits: &outcome.edits };
    for (place, (entry, index)) in map.entries.iter_mut().zip(indices).enumerate() {
        let edit = &outcome.edits[*index];
        let fact = outcome
            .fact_of
            .get(*index)
            .copied()
            .flatten()
            .and_then(|fact| outcome.report.facts.get(fact));
        let found = transformed(
            outcome,
            *index,
            no_partner(
                claimed(
                    context.kind(edit, node_kind(edit, outcome.report.node_mir.get(index), fact, trees)),
                    entry,
                    edit,
                    trees,
                ),
                entry,
                edit,
            ),
        );
        entry.entry = match (fact, outcome.owners.get(*index).copied().flatten()) {
            (Some(fact), _) => fact.id.clone(),
            (None, Some(claim)) => outcome.report.claims.get(claim).map_or_default(|claim| claim.claim.clone()),
            (None, None) => String::new(),
        };
        set_state(entry, &found, &mut open, place);
        // [R90.6-1] A node that stays "not mapped" (a syntax-only node of the matcher of today)
        // has the kind "not mapped".
        entry.kind = Some(if entry.state == AstState::NotMapped {
            EntryKind::NotMapped
        } else {
            found.kind
        });
        entry.syntax_only = found.syntax_only;
    }
    open
}

/// [R90.6-1] A node that an anchor of a claim maps is stated: with no unique alignment, it is a
/// changed node of the claim ("replace"), not a request.
/// A node of test, bench, or example code with no unique alignment keeps the state of the
/// matcher of today (R79.3-2): no claim can name it (the intent crate links the libraries), so
/// a request could never be met. Its kind comes from the edit.
fn claimed(found: NodeKind, entry: &AstEntry, edit: &Edit, trees: [&Workspace; 2]) -> NodeKind {
    if found.kind == EntryKind::NotMapped && entry.state == AstState::Claim {
        return NodeKind::new(
            EntryKind::Replace,
            found.syntax_only,
            RULE_REPLACE,
            "a node of a claim with no unique alignment".into(),
        );
    }
    let test = [(&edit.before, 0), (&edit.after, 1)]
        .iter()
        .any(|(anchor, side)| anchor.as_ref().is_some_and(|anchor| crate::astmap::test_code(trees[*side], &anchor.item)));
    if found.kind == EntryKind::NotMapped && entry.state == AstState::Semilla && (entry.rule == crate::astmap::RULE_NO_CODE || test) {
        let kind = match edit.kind {
            EditKind::ItemAdded | EditKind::Inserted => EntryKind::Add,
            EditKind::ItemRemoved | EditKind::Deleted => EntryKind::Delete,
            _ => EntryKind::Replace,
        };
        return NodeKind::new(
            kind,
            found.syntax_only,
            RULE_OPEN,
            "test code with no unique alignment; no claim names test code (R79.3-2)".into(),
        );
    }
    found
}

/// [R92.3-1] A syntax-only node that the matcher of today leaves with no partner (the AST pass
/// gives it no rule) is an addition or a removal (decision 13.6 of the draft of the intent
/// language): an added node "add", a removed node "delete". The check gives who reaches it in
/// the other tree (the name record). A syntax-only node of another edit keeps its answer.
fn no_partner(found: NodeKind, entry: &AstEntry, edit: &Edit) -> NodeKind {
    if !found.syntax_only || entry.state != AstState::NotMapped {
        return found;
    }
    let kind = match edit.kind {
        EditKind::ItemAdded | EditKind::Inserted => EntryKind::Add,
        EditKind::ItemRemoved | EditKind::Deleted => EntryKind::Delete,
        _ => return found,
    };
    // A statement has the item of its body as who reaches it.
    let item = edit.anchor().filter(|anchor| !anchor.path.is_empty()).map(|anchor| anchor.item.clone());
    let reach = match (entry.by.is_empty(), item) {
        (false, _) => entry.by.clone(),
        (true, Some(item)) => format!("a statement of `{item}`"),
        (true, None) => "who reaches it: no data".to_string(),
    };
    NodeKind::new(kind, true, RULE_NO_PARTNER, format!("no MIR element and no partner; {reach}"))
}

/// The state of one entry of the map from its kind.
fn set_state(entry: &mut AstEntry, found: &NodeKind, open: &mut Vec<usize>, place: usize) {
    if found.kind == EntryKind::NotMapped {
        if entry.state != AstState::NotMapped {
            entry.state = AstState::NotMapped;
            entry.by = String::new();
            entry.rule = RULE_OPEN.into();
            open.push(place);
        }
        return;
    }
    // [R90.2-6] A node with no MIR element keeps the answer of the matcher of today (the AST
    // pass of design 79). A claim keeps its anchor: it is the source of the entry.
    // [R92.3-1] A syntax-only node with no partner is an addition or a removal: it has who
    // reaches it, not a request.
    if entry.state == AstState::NotMapped && (!found.syntax_only || found.rule == RULE_NO_PARTNER) {
        entry.state = AstState::Semilla;
        entry.by = if found.rule == RULE_NO_PARTNER {
            found.check.clone()
        } else {
            format!("the map of the diff: {}", found.kind.name())
        };
        entry.rule = found.rule.into();
        // [R92.5-1] A node with no partner keeps its texts and its template: the line "not
        // stated" of its entry gives the template as the statement that states the entry.
        if found.rule != RULE_NO_PARTNER {
            entry.template = String::new();
            entry.before = String::new();
            entry.after = String::new();
        }
    }
}

/// The priority of a kind for the kind of an entry with more than one node: a real edit first.
/// [R106.12-2] A node that is not mapped makes its entry "not mapped": the lines of the entry stay
/// in the remaining diff.
fn priority(kind: EntryKind) -> u8 {
    match kind {
        EntryKind::NotMapped => 0,
        EntryKind::Waits => 1,
        EntryKind::TypeChange => 2,
        EntryKind::Replace => 3,
        EntryKind::Add => 4,
        EntryKind::Delete => 5,
        EntryKind::Extract => 6,
        EntryKind::Inline => 7,
        EntryKind::Reorder => 8,
        EntryKind::Rename => 9,
        EntryKind::Move => 10,
        EntryKind::SameCode => 11,
    }
}

/// The kind of each node of the map (in the order of the entries of the map), after the AST pass
/// and the projection (`nodes`).
fn node_kinds(outcome: &StepOutcome, trees: [&Workspace; 2], map: &AstMap, indices: &[usize]) -> Vec<NodeKind> {
    let context = control::Context { edits: &outcome.edits };
    map.entries
        .iter()
        .zip(indices)
        .map(|(entry, index)| {
            let edit = &outcome.edits[*index];
            let fact = outcome
                .fact_of
                .get(*index)
                .copied()
                .flatten()
                .and_then(|fact| outcome.report.facts.get(fact));
            let found = transformed(
                outcome,
                *index,
                claimed(
                    context.kind(edit, node_kind(edit, outcome.report.node_mir.get(index), fact, trees)),
                    entry,
                    edit,
                    trees,
                ),
            );
            // [R92.3-1] A syntax-only node with no partner: the projection gave its kind and who
            // reaches it.
            if entry.rule == RULE_NO_PARTNER {
                return NodeKind::new(found.kind, true, RULE_NO_PARTNER, entry.by.clone());
            }
            match (entry.state, found.syntax_only) {
                // [R90.2-6] The matcher of today leaves a node with no MIR element with no partner.
                (AstState::NotMapped, true) => NodeKind::new(
                    EntryKind::NotMapped,
                    true,
                    RULE_SYNTAX,
                    format!("no MIR element; the matcher of today maps no partner ({})", entry.rule),
                ),
                (AstState::NotMapped, false) => NodeKind::new(EntryKind::NotMapped, false, RULE_OPEN, "the alignment gives no unique answer".into()),
                _ => found,
            }
        })
        .collect()
}

/// [R106.12-1] [R106.12-2] The entries of the map are the facts of the syntax diff (design 106,
/// pass A). The compiled code changes no entry: two facts whose nodes own one changed MIR
/// element stay two entries, and a fact with nodes of more than one compiled kind stays one
/// entry. A transformation joins no entries (R106.13-1, R106.15-2). [`entries`] gives each such
/// entry a label of pass B. Here each node gets its kind. It runs in the AST pass, after the projection and before the facts of the agent, the gap list,
/// and the tags: they read the facts of the result.
pub(crate) fn shape(outcome: &mut StepOutcome, trees: [&Workspace; 2], map: &mut AstMap, indices: &[usize]) {
    let kinds = node_kinds(outcome, trees, map, indices);
    // [R106.13-1] [R106.15-2] A transformation joins no entries, also the transformation of a
    // statement of the agent: pass A cannot see the compiled region of a transformation, so
    // the join is a label of pass B ([`entries`]).
    // [R92.7-1] The kind of each node of a fact.
    let count = outcome.report.facts.len();
    let mut held: Vec<Vec<(usize, NodeKind)>> = vec![Vec::new(); count];
    for (place, index) in indices.iter().enumerate() {
        if let Some(fact) = outcome.fact_of.get(*index).copied().flatten().filter(|fact| *fact < count) {
            held[fact].push((place, kinds[place].clone()));
        }
    }
    for nodes in &mut held {
        fact_kinds(outcome, nodes.iter_mut().map(|(place, found)| (indices[*place], found)));
        for (place, found) in nodes.iter() {
            // [R92.6-1] A node that the change of its fact explains is mapped.
            let entry = &mut map.entries[*place];
            if found.kind != kinds[*place].kind && entry.state == AstState::NotMapped {
                entry.state = AstState::Semilla;
                entry.by = "a part of one change (the fact of the syntax diff)".into();
                entry.rule = RULE_ONE_CHANGE.into();
                entry.template = String::new();
                entry.before = String::new();
                entry.after = String::new();
            }
            if entry.kind.is_some() {
                entry.kind = Some(found.kind);
            }
        }
    }
    let first_id = outcome
        .report
        .facts
        .iter()
        .filter_map(|fact| fact.id.strip_prefix('f').and_then(|number| number.parse::<usize>().ok()))
        .max()
        .unwrap_or(0)
        + 1;
    // [R94.1-2] The code that a transformation does not explain: a real edit of its own.
    for (at, left) in outcome.transforms.left.clone().into_iter().enumerate() {
        let fact = crate::transforms::left_fact(trees, &left, first_id + at);
        outcome.transforms.left[at].fact.clone_from(&fact.id);
        outcome.report.facts.push(fact);
    }
    // The entry of each node after the changes.
    for (entry, index) in map.entries.iter_mut().zip(indices) {
        if let Some(fact) = outcome
            .fact_of
            .get(*index)
            .copied()
            .flatten()
            .and_then(|fact| outcome.report.facts.get(fact))
        {
            entry.entry.clone_from(&fact.id);
        }
    }
}

/// [R106.13-1] [R106.15-2] The other facts of each fact (by their index) that a transformation
/// joins to it in the compiled code, with the kind of the transformation and `true` when a
/// statement of the agent owns the two nodes: a label of pass B on the entries of pass A.
fn joined_facts(outcome: &StepOutcome) -> Vec<BTreeMap<usize, (EntryKind, bool)>> {
    let count = outcome.report.facts.len();
    let stated = &outcome.transforms.stated;
    let fact_at = |index: usize| outcome.fact_of.get(index).copied().flatten().filter(|fact| *fact < count);
    let mut joined = vec![BTreeMap::new(); count];
    for (a, b) in &outcome.transforms.joins {
        let (Some(x), Some(y)) = (fact_at(*a), fact_at(*b)) else { continue };
        let Some(kind) = outcome
            .transforms
            .nodes
            .get(b)
            .or_else(|| outcome.transforms.nodes.get(a))
            .map(|found| found.kind)
        else {
            continue;
        };
        let label = (kind, stated.contains(a) && stated.contains(b));
        if x != y {
            joined[x].insert(y, label);
            joined[y].insert(x, label);
        }
    }
    joined
}

/// [R92.6-1] [R104.8-1] The kinds of the nodes of one fact (`nodes`: the index of the edit of
/// each node, and its kind): [`one_change`], but a call at a use of a changed signature follows
/// it only when its compiled code changes only in the arguments that the signature adds,
/// removes, or moves. A call that does one more thing keeps its own kind and gets the cause (a
/// real edit of its own: the label of its entry names it, R106.12-2).
fn fact_kinds<'a>(outcome: &StepOutcome, nodes: impl Iterator<Item = (usize, &'a mut NodeKind)>) {
    let mut nodes: Vec<(usize, &mut NodeKind)> = nodes.collect();
    if nodes.iter().any(|(_, found)| found.kind == EntryKind::TypeChange) {
        for (index, found) in nodes.iter_mut().filter(|(_, found)| found.kind != EntryKind::TypeChange) {
            if let Some(cause) = call_does_more(outcome, *index) {
                found.check = format!(
                    "{}; the call does one more thing than the counterpart of the signature ({RULE_CALL}): {cause}",
                    found.check
                );
                found.rule = RULE_CALL;
            }
        }
    }
    one_change(nodes.into_iter().filter(|(_, found)| found.rule != RULE_CALL).map(|(_, found)| found));
}

/// [R92.6-1] The kinds of the nodes of one fact that come from one change (design 92):
/// - a forced edit at a use of a changed declaration (a site of design 22.6, an edit whose MIR
///   changes with the declaration) is a part of the type change (R90.2-4: the entry lists each
///   use whose MIR changes): each other node of a fact with a type change is a type change;
/// - an old node and a new node that one fact pairs (a removed and an added node of one fact of
///   the syntax diff) are one replace: the old node becomes the new node.
fn one_change<'a>(nodes: impl Iterator<Item = &'a mut NodeKind>) {
    let mut nodes: Vec<&mut NodeKind> = nodes.collect();
    let has = |nodes: &[&mut NodeKind], kind: EntryKind| nodes.iter().any(|found| found.kind == kind);
    let to = if has(&nodes, EntryKind::TypeChange) {
        // Each other node of the fact is a forced edit at a use of the declaration.
        for found in nodes.iter_mut().filter(|found| found.kind != EntryKind::TypeChange) {
            found.kind = EntryKind::TypeChange;
            found.check = format!("{}; a use of a changed declaration (R90.2-4, {RULE_ONE_CHANGE})", found.check);
        }
        return;
    } else if has(&nodes, EntryKind::Add) && has(&nodes, EntryKind::Delete) {
        Some((
            EntryKind::Replace,
            "an old node and a new node of one fact: the old node becomes the new node",
        ))
    } else {
        None
    };
    let Some((kind, why)) = to else { return };
    for found in nodes
        .iter_mut()
        .filter(|found| found.kind != kind && matches!(found.kind, EntryKind::Replace | EntryKind::Add | EntryKind::Delete))
    {
        found.kind = kind;
        found.check = format!("{}; {why} ({RULE_ONE_CHANGE})", found.check);
    }
}

const RULE_ONE_CHANGE: &str = "R92.6-1";
/// [R120.7-1] The rule of a changed value of a `const` or a `static` with the same type.
const RULE_VALUE: &str = "R120.7-1";
const RULE_VALUE_WAITS: &str = "R120.7-3";
/// [R123-9] The rule of a changed declaration whose type by the compiler is the same.
const RULE_SPELLING: &str = "R123-9";
/// [R120.7-2] The rule of a changed node in a body of one MIR side only.
const RULE_ONE_SIDE: &str = "R120.7-2";

/// [R104.8-1] The rule of a call that does one more thing than the counterpart of a changed
/// signature.
pub const RULE_CALL: &str = "R104.8-1";

/// The head and the arguments of a call text `HEAD(A, B)`: the last group in parentheses at the
/// end of the text, split at the commas of depth 0.
fn call_parts(text: &str) -> Option<(&str, Vec<String>)> {
    let text = text.trim();
    let inner = text.strip_suffix(')')?;
    let mut depth = 0i32;
    let mut open = None;
    for (at, c) in inner.char_indices().rev() {
        match c {
            ')' | ']' | '}' => depth += 1,
            '(' | '[' | '{' if depth > 0 => depth -= 1,
            '(' => {
                open = Some(at);
                break;
            }
            _ => {}
        }
    }
    let open = open?;
    let (head, args) = (&inner[..open], &inner[open + 1..]);
    if head.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let (mut depth, mut current) = (0i32, String::new());
    for c in args.chars() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push(current.split_whitespace().collect::<Vec<_>>().join(" "));
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    if !current.trim().is_empty() {
        out.push(current.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    Some((head, out))
}

/// True if `small` is a subsequence of `large`.
fn subsequence(small: &[String], large: &[String]) -> bool {
    let mut rest = large.iter();
    small.iter().all(|item| rest.any(|other| other == item))
}

/// [R104.8-1] The cause when a call node at a use of a changed signature does one more thing
/// than the counterpart: the callee of the call changes, an argument changes, or the compiled
/// code of the node has elements that the counterpart does not give (old code that goes when the
/// signature only adds arguments, new code when it only removes them). `None`: the node is no
/// call, or it follows.
pub(crate) fn call_does_more(outcome: &StepOutcome, edit: usize) -> Option<String> {
    let found = outcome.edits.get(edit)?;
    let (old, new) = (found.text_before.as_deref()?, found.text_after.as_deref()?);
    let mir = outcome.report.node_mir.get(&edit)?;
    call_texts_do_more(old, new, mir.alone)
}

/// [R104.8-1] [`call_does_more`] on the two texts of the call and the counts of the elements of
/// the node with no partner (old 0, new 1).
pub(crate) fn call_texts_do_more(old: &str, new: &str, alone: [usize; 2]) -> Option<String> {
    let ((old_head, old_args), (new_head, new_args)) = (call_parts(old)?, call_parts(new)?);
    let flat = |text: &str| text.split_whitespace().collect::<String>();
    if flat(old_head) != flat(new_head) {
        return None;
    }
    let mut sorted = (old_args.clone(), new_args.clone());
    sorted.0.sort();
    sorted.1.sort();
    let added = old_args.len() < new_args.len() && subsequence(&old_args, &new_args);
    let removed = old_args.len() > new_args.len() && subsequence(&new_args, &old_args);
    let moved = old_args.len() == new_args.len() && sorted.0 == sorted.1;
    if !(added || removed || moved) {
        let changed: Vec<String> = old_args
            .iter()
            .zip(&new_args)
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("`{a}` → `{b}`"))
            .take(2)
            .collect();
        return Some(if changed.is_empty() {
            format!("the arguments change: `{old}` → `{new}`")
        } else {
            format!("an argument changes: {}", changed.join(", "))
        });
    }
    // The compiled code: old code that goes for an added argument, or new code for a removed one.
    if added && alone[0] > 0 {
        return Some(format!("{} element(s) of the old compiled code of the call go", alone[0]));
    }
    if removed && alone[1] > 0 {
        return Some(format!("{} new element(s) of compiled code come in the call", alone[1]));
    }
    None
}

/// [R92.7-1] The fact of the nodes of one kind of a fact: the texts of the nodes, their lines,
/// and the category and the compare result of the fact. The lines below the fact (the bodies,
/// the spotlight) stay with the fact.
fn split_fact(fact: &Fact, nodes: &[(&AstEntry, &Edit)], id: usize, trees: [&Workspace; 2]) -> Fact {
    let file_of = |edit: &Edit| {
        edit.file.clone().or_else(|| {
            [(&edit.after, 1), (&edit.before, 0)].iter().find_map(|(anchor, side)| {
                anchor
                    .as_ref()
                    .and_then(|anchor| trees[*side].items.get(&anchor.item))
                    .map(|item| item.file.clone())
            })
        })
    };
    let positions = Position::normal(
        nodes
            .iter()
            .filter_map(|(_, edit)| {
                Some(Position {
                    file: file_of(edit)?,
                    old: edit.after.is_none(),
                    start: edit.line,
                    end: edit.line,
                })
            })
            .collect(),
    );
    let texts: Vec<String> = nodes
        .iter()
        .map(|(entry, edit)| {
            let side = |text: &Option<String>| text.as_deref().map(semilla_core::text::flat_text);
            let sides = match (side(&edit.text_before), side(&edit.text_after)) {
                (Some(old), Some(new)) => format!(": `{old}` → `{new}`"),
                (Some(old), None) => format!(": `{old}`"),
                (None, Some(new)) => format!(": `{new}`"),
                (None, None) => String::new(),
            };
            format!("{} {} `{}`{sides}", entry.change, entry.node, entry.at)
        })
        .collect();
    let first = nodes[0].1;
    Fact {
        id: format!("f{id}"),
        at: first
            .anchor()
            .cloned()
            .or_else(|| fact.at.clone())
            .map(|anchor| Anchor::item(&anchor.item))
            .or_else(|| fact.at.clone()),
        file: file_of(first).or_else(|| fact.file.clone()),
        positions,
        part: fact.part.clone(),
        description: texts.join("; "),
        status: fact.status.clone(),
        category: fact.category,
        compare: fact.compare,
        test: fact.test,
        ..Default::default()
    }
}

/// [R106.17-2] The mark in the check of a fact that pass A made from the nodes of one site of
/// a statement in two facts or more ([`join_site`]). [`entries`] writes the full check.
const MERGED: &str = "one change (R92.6-1)";

/// [R106.17-2] The sites of one statement of the agent (pass A: the syntax fit of the
/// statement): the nodes of the sites in a fact with other nodes leave it ([`split_off`]), then
/// the facts that hold the nodes of one site join the first one. A fact of the syntax diff with
/// two sites of the statement stays one fact.
pub(crate) fn join_sites(outcome: &mut StepOutcome, trees: [&Workspace; 2], map: &mut AstMap, indices: &[usize], sites: &[BTreeSet<usize>]) {
    let all: BTreeSet<usize> = sites.iter().flatten().copied().collect();
    split_off(outcome, trees, map, indices, &all);
    for site in sites {
        join_site(outcome, map, indices, site);
    }
}

/// [R106.20-1] The sites of the stated pairs of types: the join of [`join_sites`], then the
/// text of each joined fact from its nodes (R101.7-1), with the lines of the facts that it
/// joined.
pub(crate) fn join_rebuilt(outcome: &mut StepOutcome, trees: [&Workspace; 2], map: &mut AstMap, indices: &[usize], sites: &[BTreeSet<usize>]) {
    join_sites(outcome, trees, map, indices, sites);
    for site in sites {
        let Some(fact) = site.iter().find_map(|index| outcome.fact_of.get(*index).copied().flatten()) else {
            continue;
        };
        let lines = outcome.report.facts[fact].positions.clone();
        rebuild(outcome, trees, map, indices, fact);
        let all = lines.into_iter().chain(outcome.report.facts[fact].positions.iter().cloned()).collect();
        outcome.report.facts[fact].positions = Position::normal(all);
    }
}

/// [R106.18-1] The facts that hold the nodes of each site join the first one (a site of a
/// stated extract, inline, or map of code: no node leaves its fact).
pub(crate) fn join_each(outcome: &mut StepOutcome, map: &mut AstMap, indices: &[usize], sites: &[BTreeSet<usize>]) {
    for site in sites {
        join_site(outcome, map, indices, site);
    }
}

/// [R106.17-2] The facts that hold the nodes of one site join the first one.
fn join_site(outcome: &mut StepOutcome, map: &mut AstMap, indices: &[usize], site: &BTreeSet<usize>) {
    let held: BTreeSet<usize> = site.iter().filter_map(|index| outcome.fact_of.get(*index).copied().flatten()).collect();
    let mut held = held.into_iter();
    let Some(into) = held.next() else {
        return;
    };
    let rest: Vec<usize> = held.collect();
    if rest.is_empty() {
        return;
    }
    let into_id = outcome.report.facts[into].id.clone();
    for from in &rest {
        let fact = outcome.report.facts[*from].clone();
        if let Some(flow) = outcome.report.flow.as_mut() {
            move_lines(flow, &fact.id, &into_id);
        }
        absorb(&mut outcome.report.facts[into], fact);
    }
    let count = outcome.report.facts.len();
    let gone: BTreeSet<usize> = rest.iter().copied().collect();
    let new_index: Vec<Option<usize>> = (0..count)
        .scan(0, |next, fact| {
            let at = (!gone.contains(&fact)).then_some(*next);
            *next += usize::from(at.is_some());
            Some(at)
        })
        .collect();
    for slot in &mut outcome.fact_of {
        if let Some(fact) = slot.filter(|fact| *fact < count) {
            *slot = new_index[if gone.contains(&fact) { into } else { fact }];
        }
    }
    let mut at = 0;
    outcome.report.facts.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
    for (entry, index) in map.entries.iter_mut().zip(indices) {
        if let Some(fact) = outcome
            .fact_of
            .get(*index)
            .copied()
            .flatten()
            .and_then(|fact| outcome.report.facts.get(fact))
        {
            entry.entry.clone_from(&fact.id);
        }
    }
}

/// [R92.6-1] Adds the fact `from` of one change to the fact `into`: the texts, the lines, the
/// bodies, and the marks of the two facts.
fn absorb(into: &mut Fact, from: Fact) {
    into.description = format!("{}; {}", into.description, from.description);
    into.positions = Position::normal(into.positions.iter().cloned().chain(from.positions).collect());
    for body in from.affected {
        if !into.affected.contains(&body) {
            into.affected.push(body);
        }
    }
    for body in from.equal_sites {
        if !into.equal_sites.contains(&body) && !into.affected.contains(&body) {
            into.equal_sites.push(body);
        }
    }
    into.equal_sites.retain(|body| !into.affected.contains(body));
    into.sites.extend(from.sites);
    for (symbol, bodies) in from.through {
        let known = into.through.entry(symbol).or_default();
        let new: Vec<String> = bodies.into_iter().filter(|body| !known.contains(body)).collect();
        known.extend(new);
    }
    if from.compare == Compare::CodeDifferent || into.compare == Compare::Off {
        into.compare = from.compare;
    }
    let join = |a: Option<String>, b: Option<String>| match (a, b) {
        (Some(a), Some(b)) if a != b => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    };
    into.spotlight |= from.spotlight;
    into.spotlight_why = join(into.spotlight_why.take(), from.spotlight_why);
    into.note = join(into.note.take(), from.note);
    // [R106.21-1] The joined fact keeps each mark of the two facts, one time each.
    into.reason = join(into.reason.take(), from.reason);
    into.branches = join(into.branches.take(), from.branches);
    let comments: Vec<_> = from.comments.into_iter().filter(|comment| !into.comments.contains(comment)).collect();
    into.comments.extend(comments);
    let causes: Vec<String> = from.causes.into_iter().filter(|cause| !into.causes.contains(cause)).collect();
    into.causes.extend(causes);
    into.unsafe_code |= from.unsafe_code;
    into.test &= from.test;
    into.other_edits = into.other_edits.max(from.other_edits).saturating_sub(1);
    into.check = MERGED.into();
}

/// [R92.6-1] The lines of the graph section of a fact go to the fact that holds it now.
fn move_lines(flow: &mut semilla_core::report::FlowReport, from: &str, into: &str) {
    for lines in [&mut flow.facts, &mut flow.equivalence, &mut flow.expansion_lines] {
        let Some(moved) = lines.remove(from) else { continue };
        let known = lines.entry(into.to_string()).or_default();
        let new: Vec<String> = moved.into_iter().filter(|line| !known.contains(line)).collect();
        known.extend(new);
    }
    if let Some(moved) = flow.reaches.remove(from) {
        flow.reaches.entry(into.to_string()).or_insert(moved);
    }
}

/// [R97.4-1] Moves a set of nodes to a fact of their own: each fact with nodes of the set and
/// other nodes gives a new fact with the nodes of the set (design 97). The old fact keeps its
/// text and its other nodes, as a split by kind does (R92.7-1).
pub(crate) fn split_off(outcome: &mut StepOutcome, trees: [&Workspace; 2], map: &mut AstMap, indices: &[usize], moved: &BTreeSet<usize>) {
    let left = trim::Left::before(outcome, moved);
    let count = outcome.report.facts.len();
    let place_of: BTreeMap<usize, usize> = indices.iter().enumerate().map(|(place, index)| (*index, place)).collect();
    let mut next_id = outcome
        .report
        .facts
        .iter()
        .filter_map(|fact| fact.id.strip_prefix('f').and_then(|number| number.parse::<usize>().ok()))
        .max()
        .unwrap_or(0)
        + 1;
    let mut target: Option<usize> = None;
    for fact in 0..count {
        let held: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| outcome.fact_of.get(*index).copied().flatten() == Some(fact))
            .collect();
        let (inside, outside): (Vec<usize>, Vec<usize>) = held.iter().partition(|index| moved.contains(index));
        if inside.is_empty() || outside.is_empty() {
            continue;
        }
        let at = if let Some(at) = target {
            at
        } else {
            let nodes: Vec<(&AstEntry, &Edit)> = inside
                .iter()
                .filter_map(|index| Some((map.entries.get(*place_of.get(index)?)?, &outcome.edits[*index])))
                .collect();
            if nodes.is_empty() {
                continue;
            }
            let mut part = split_fact(&outcome.report.facts[fact], &nodes, next_id, trees);
            part.check = String::new();
            next_id += 1;
            outcome.report.facts.push(part);
            outcome.report.facts.len() - 1
        };
        target = Some(at);
        for index in inside {
            outcome.fact_of[index] = Some(at);
        }
    }
    // [R120.5-1] A fact that keeps nodes keeps only the parts of its own nodes.
    left.trim(outcome);
    for (entry, index) in map.entries.iter_mut().zip(indices) {
        if let Some(fact) = outcome
            .fact_of
            .get(*index)
            .copied()
            .flatten()
            .and_then(|fact| outcome.report.facts.get(fact))
        {
            entry.entry.clone_from(&fact.id);
        }
    }
}

/// [R101.7-1] The text and the lines of a fact from its nodes, after a split moved some of its
/// nodes to the entries of other statements: the fact keeps its number and its check.
pub(crate) fn rebuild(outcome: &mut StepOutcome, trees: [&Workspace; 2], map: &AstMap, indices: &[usize], fact: usize) {
    let place_of: BTreeMap<usize, usize> = indices.iter().enumerate().map(|(place, index)| (*index, place)).collect();
    let held: Vec<usize> = indices
        .iter()
        .copied()
        .filter(|index| outcome.fact_of.get(*index).copied().flatten() == Some(fact))
        .collect();
    let nodes: Vec<(&AstEntry, &Edit)> = held
        .iter()
        .filter_map(|index| Some((map.entries.get(*place_of.get(index)?)?, &outcome.edits[*index])))
        .collect();
    if nodes.is_empty() {
        return;
    }
    let old = &outcome.report.facts[fact];
    let number = old.id.strip_prefix('f').and_then(|number| number.parse().ok()).unwrap_or(0);
    let mut part = split_fact(old, &nodes, number, trees);
    part.check.clone_from(&old.check);
    part.id.clone_from(&old.id);
    // [R106.21-1] The text from the nodes keeps each note of a public API change of the old
    // text: the edits of the nodes do not have it, and each output shows it with the fact.
    let kept_notes: String = old.api_notes().into_iter().filter(|note| !part.description.contains(note)).collect();
    part.description.push_str(&kept_notes);
    let fresh = Fact {
        id: part.id.clone(),
        at: part.at.clone(),
        file: part.file.clone(),
        positions: part.positions.clone(),
        description: part.description.clone(),
        ..old.clone()
    };
    outcome.report.facts[fact] = fresh;
}

/// [R90.3-1] Gives each fact of the step the fields of the one fact (design 90): its nodes, its
/// kind, its check, its source, and the mark "not stated" (R90.5-2). It runs after the facts of
/// the agent and the claims of the intent files have their results.
pub(crate) fn entries(outcome: &mut StepOutcome, trees: [&Workspace; 2]) {
    let Some(map) = outcome.report.ast.clone() else { return };
    let indices: Vec<usize> = outcome
        .edits
        .iter()
        .enumerate()
        .filter(|(_, edit)| crate::astmap::is_node(edit))
        .map(|(index, _)| index)
        .collect();
    // The nodes of each fact, with their kinds and their claims.
    let count = outcome.report.facts.len();
    let kinds = node_kinds(outcome, trees, &map, &indices);
    let one_element = shared_facts(outcome, &indices, &kinds);
    let mut held: Vec<Vec<(usize, NodeKind, &AstEntry)>> = vec![Vec::new(); count];
    for (place, ((entry, index), found)) in map.entries.iter().zip(&indices).zip(kinds).enumerate() {
        let Some(fact) = outcome.fact_of.get(*index).copied().flatten().filter(|fact| *fact < count) else {
            continue;
        };
        held[fact].push((place + 1, found, entry));
    }
    for nodes in &mut held {
        fact_kinds(outcome, nodes.iter_mut().map(|(number, found, _)| (indices[*number - 1], found)));
    }
    let ids: Vec<String> = outcome.report.facts.iter().map(|fact| fact.id.clone()).collect();
    let joined = joined_facts(outcome);
    let derived: Vec<String> = joined
        .iter()
        .enumerate()
        .map(|(fact, links)| format!("{}{}", statement_parts(&joined, fact, &ids), joined_label(links, &ids)))
        .collect();
    // The file edits of each fact (a file is not a node of a tree).
    let mut files: Vec<Option<EditKind>> = vec![None; count];
    for (index, edit) in outcome.edits.iter().enumerate().filter(|(_, edit)| !crate::astmap::is_node(edit)) {
        if let Some(fact) = outcome.fact_of.get(index).copied().flatten().filter(|fact| *fact < count) {
            files[fact] = Some(edit.kind);
        }
    }
    let agents = outcome.report.agent_facts.clone();
    let explained = outcome.explained.clone();
    // [R94.4-3] The types whose members get a new order, and the bodies that the order changes.
    let reordered = crate::transforms::reordered_types(outcome);
    let changed_bodies: Vec<(String, String, String)> = reordered
        .iter()
        .flat_map(|(ty, id)| {
            crate::transforms::changed_by(outcome, ty)
                .into_iter()
                .map(move |body| (body.name.clone(), ty.clone(), id.clone()))
        })
        .collect();
    let doc_test_facts = outcome.doc_test_facts.clone();
    for (fact_index, fact) in outcome.report.facts.iter_mut().enumerate() {
        let nodes = &held[fact_index];
        fact.nodes = nodes.iter().map(|(number, ..)| *number).collect();
        // [R106.21-4] Of the nodes with the first kind, a node that the check of a
        // transformation explains gives the check: a node of the site that the compiled check
        // refuses is not the first node of the entry.
        let explained_by_check = |number: usize| outcome.transforms.nodes.contains_key(&indices[number - 1]);
        let (kind, syntax_only, check, start) = match nodes
            .iter()
            .min_by_key(|(number, found, _)| (priority(found.kind), !explained_by_check(*number), found.syntax_only))
        {
            Some((_, found, _)) => {
                let more = if nodes.len() > 1 {
                    format!("; {} nodes", nodes.len())
                } else {
                    String::new()
                };
                let labels = labels(found.kind, nodes, one_element[fact_index].iter().map(|other| ids[*other].as_str()));
                // [R106.17-2] The mark of an entry that pass A made from the nodes of one site.
                let shaped = if fact.check == MERGED { format!("; {MERGED}") } else { String::new() };
                // [R106.21-2] The start of the check that the kind gives, before the labels.
                let start = format!("{}, {}", found.rule, found.check);
                (
                    found.kind,
                    nodes.iter().all(|(_, found, _)| found.syntax_only),
                    format!("{start}{more}{shaped}{labels}{}", derived[fact_index]),
                    start.len(),
                )
            }
            // [R94.1-2] The entry of the code that a transformation does not explain keeps its
            // kind and its check.
            None if fact.part == "transformation" && fact.kind.is_some() => (fact.kind.unwrap_or(EntryKind::Replace), false, fact.check.clone(), 0),
            None => {
                let (kind, syntax_only, check) = no_node_kind(fact, files[fact_index]);
                (kind, syntax_only, check, 0)
            }
        };
        fact.kind = Some(kind);
        // [R123-14] A doc test is compiled code of a test target: its entry is never "syntax only".
        // [R123-19] So is the entry of a fact that owns the code of a macro call with a changed doc
        // test of a made item.
        fact.syntax_only = syntax_only && fact.part != "doc test" && !doc_test_facts.contains(&fact.id);
        fact.check = check;
        fact.check_head = start;
        // [R94.3-2] [R94.4-3] A transformation whose parts depend on each other.
        fact.order = nodes.iter().find_map(|(_, found, _)| found.order.clone().filter(|_| found.kind == kind));
        if fact.order.is_none() && nodes.is_empty() {
            fact.order = no_node_order(fact, &reordered, &changed_bodies);
            if let Some(cause) = &fact.order
                && fact.no_edit()
            {
                fact.check = format!("{}, {cause}", crate::transforms::RULE_ORDER);
                fact.check_head = 0;
            }
        }
        // [R90.3-1] The source: the facts of the agent that state the entry, and the claims
        // whose anchors map its nodes.
        let mut source: Vec<String> = Vec::new();
        let item = fact.at.as_ref().map(|at| at.item.clone());
        // [R122-2] A sentence (`change`) states no move: it is the source of an entry of moved
        // code only when its scope names the item of a site.
        for agent in agents
            .iter()
            .filter(|agent| agent.holds && (agent.kind != "change" || fact.sentence_explains(&agent.scope_roots)))
        {
            let below = agent.facts.contains(&fact.id) || agent.partial.iter().any(|part| part.split([' ', ':']).next() == Some(fact.id.as_str()));
            let change = agent.kind == "change"
                && item
                    .as_ref()
                    .is_some_and(|item| agent.places.iter().any(|place| place == item || item.starts_with(&format!("{place}::"))));
            if (below || change) && !source.contains(&agent.id) {
                source.push(agent.id.clone());
            }
        }
        for (_, _, entry) in nodes.iter().filter(|(_, _, entry)| entry.state == AstState::Claim) {
            for id in entry.by.split(", ").filter(|id| !id.is_empty()) {
                if !source.iter().any(|known| known == id) {
                    source.push(id.to_string());
                }
            }
        }
        let proved = item.as_ref().is_some_and(|item| explained.contains(item));
        fact.source = source;
        // [R90.5-2] A real edit that no statement names.
        fact.not_stated = fact.counts_as_real() && fact.source.is_empty() && !proved;
    }
}

/// [R106.12-1] The other facts of each fact (by their index) whose nodes own a changed MIR element
/// of a node of the fact by its place (rules 1 and 1b of design 40.3), with the same kind: the
/// compiled code of the two entries shares a changed element. `kinds` has the kind of each node of the map.
fn shared_facts(outcome: &StepOutcome, indices: &[usize], kinds: &[NodeKind]) -> Vec<BTreeSet<usize>> {
    let count = outcome.report.facts.len();
    let fact_at = |index: usize| outcome.fact_of.get(index).copied().flatten().filter(|fact| *fact < count);
    let place_of: BTreeMap<usize, usize> = indices.iter().enumerate().map(|(place, index)| (*index, place)).collect();
    let mut shared = vec![BTreeSet::new(); count];
    for (place, index) in indices.iter().enumerate() {
        let (Some(mir), Some(own)) = (outcome.report.node_mir.get(index), fact_at(*index)) else {
            continue;
        };
        for other in &mir.shared {
            let (Some(theirs), Some(other_place)) = (fact_at(*other), place_of.get(other)) else {
                continue;
            };
            if theirs != own && kinds[place].kind == kinds[*other_place].kind {
                shared[own].insert(theirs);
                shared[theirs].insert(own);
            }
        }
    }
    shared
}

/// [R106.12-1] [R106.12-2] The labels of pass B on an entry of pass A (design 106): the other
/// entries whose compiled code shares a changed element with this entry (`shared`), and the nodes whose
/// compiled kind is not the kind of the entry (`kind`), with the cause of a call that does one
/// more thing (R104.8-1). Empty for an entry with no label.
fn labels<'a>(kind: EntryKind, nodes: &[(usize, NodeKind, &AstEntry)], shared: impl Iterator<Item = &'a str>) -> String {
    let mut text = String::new();
    let shared: Vec<&str> = shared.collect();
    if !shared.is_empty() {
        let _ = write!(
            text,
            "; the compiled code of this entry and of {} shares a changed MIR element (R106.12-1)",
            shared.join(", ")
        );
    }
    let mut other: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (number, found, _) in nodes.iter().filter(|(_, found, _)| found.kind != kind) {
        let name = if found.rule == RULE_CALL {
            format!("{}, a call that does one more thing ({RULE_CALL})", found.kind.name())
        } else {
            found.kind.name().to_string()
        };
        other.entry(name).or_default().push(format!("n{number}"));
    }
    if !other.is_empty() {
        let parts: Vec<String> = other.iter().map(|(name, numbers)| format!("{} {name}", numbers.join(" "))).collect();
        let _ = write!(text, "; the nodes of other kinds: {} (R106.12-2)", parts.join(", "));
    }
    text
}

/// [R120.10-1] The words of an entry that is one part of the entries of one statement of the
/// agent: the entries that the transformations of the statement join (`joined`, R106.15-2), in
/// the order of the list. Empty for an entry with no such join.
fn statement_parts(joined: &[BTreeMap<usize, (EntryKind, bool)>], fact: usize, ids: &[String]) -> String {
    let mut parts: BTreeSet<usize> = BTreeSet::from([fact]);
    let mut queue = vec![fact];
    while let Some(at) = queue.pop() {
        let next: Vec<usize> = joined[at]
            .iter()
            .filter(|(other, (_, stated))| *stated && !parts.contains(*other))
            .map(|(other, _)| *other)
            .collect();
        parts.extend(next.iter().copied());
        queue.extend(next);
    }
    if parts.len() < 2 {
        return String::new();
    }
    let place = parts.iter().position(|part| *part == fact).map_or(0, |at| at + 1);
    let names: Vec<&str> = parts.iter().map(|part| ids[*part].as_str()).collect();
    format!(
        "; part {place} of {} of one statement of the agent: {} (R120.10-1)",
        parts.len(),
        names.join(", ")
    )
}

/// [R106.13-1] [R106.15-2] The label of pass B on an entry that a transformation joins to other
/// entries in the compiled code (`joined`: the index of each other fact, with the kind of the
/// transformation and `true` for a transformation of a statement). Empty for an entry with no
/// such join.
fn joined_label(joined: &BTreeMap<usize, (EntryKind, bool)>, ids: &[String]) -> String {
    let mut by_kind: BTreeMap<(bool, &str), Vec<&str>> = BTreeMap::new();
    for (other, (kind, stated)) in joined {
        by_kind.entry((*stated, kind.name())).or_default().push(ids[*other].as_str());
    }
    let mut text = String::new();
    for ((stated, kind), others) in &by_kind {
        let whose = if *stated {
            "of a statement of the agent (R106.15-2)"
        } else {
            "that Semilla derives (R106.13-1)"
        };
        let _ = write!(
            text,
            "; the compiled code of this entry and of {} is one {kind} {whose}",
            others.join(", ")
        );
    }
    text
}

/// [R94.4-3] The mark "the order can matter" of an entry with no node: an item with a new order
/// to an item that can give a macro (design 54.2), and the compiled code of a body with no edit
/// whose MIR a new order of the members of a type changes (a derived `Ord`, `Debug`, a read of
/// a discriminant).
fn no_node_order(fact: &Fact, reordered: &[(String, String)], changed: &[(String, String, String)]) -> Option<String> {
    if fact.part == "macro scope" {
        return Some("an item gets a new order to an item that can give a macro: a macro call can get a different definition (design 54.2)".into());
    }
    let _ = reordered;
    changed.iter().find(|(body, _, _)| fact.affected.contains(body)).map(|(body, ty, id)| {
        let id = if id.is_empty() { String::new() } else { format!(" ({id})") };
        format!("the new order of the members of `{ty}`{id} changes the MIR of `{body}`: it reads the order")
    })
}

/// [R90.3-2] The kind of an entry with no changed node: a file edit, the compiled code of a body
/// with no edit at its place, or a line of the public API. The entry keeps its fact of today.
fn no_node_kind(fact: &Fact, file: Option<EditKind>) -> (EntryKind, bool, String) {
    use semilla_core::Category;
    let kind = match (file, fact.category) {
        (Some(EditKind::FileAdded), _) | (None, Category::Added) => EntryKind::Add,
        (Some(EditKind::FileRemoved), _) | (None, Category::Removed) => EntryKind::Delete,
        (None, Category::Rename) => EntryKind::Rename,
        (None, Category::Move) => EntryKind::Move,
        // [R94.4-1] Items at a new place in their module: the same items in another order.
        (None, Category::Layout) if fact.description.contains("at a new place") => EntryKind::Reorder,
        // [R94.4-3] An item with a new order to an item that can give a macro.
        (None, Category::Macro) if fact.part == "macro scope" => EntryKind::Reorder,
        // A new layout: the tokens are equal.
        (None, Category::Layout) => EntryKind::SameCode,
        (Some(_) | None, _) => EntryKind::Replace,
    };
    // [R92.4-1] An entry with no node and no changed line of its own is not a real edit: the
    // compiled code of a body with no edit at its place, or a line of the public API of a pair.
    let no_edit = fact.positions.is_empty() && fact.at.is_some() && fact.part != "identity";
    let check = match (file, kind) {
        (Some(_), _) => "R90.3-2, a file edit (no tree)".to_string(),
        // [R90.2-5] A pair of items: the fact exists only when the pair passes its check.
        (None, EntryKind::Rename | EntryKind::Move) if no_edit => {
            format!("{RULE_NO_EDIT}, a line of the public API of a pair; the pair check holds ({RULE_PAIR})")
        }
        (None, EntryKind::Rename | EntryKind::Move) => format!("{RULE_PAIR}, the pair check holds"),
        (None, EntryKind::SameCode) => "R90.3-2, equal tokens (a new layout)".to_string(),
        (None, EntryKind::Reorder) if fact.part == "macro scope" => format!("{}, the items in another order", crate::transforms::RULE_ORDER),
        (None, EntryKind::Reorder) => format!(
            "{}, the items in another order with equal tokens; the compiled code is the same",
            crate::transforms::RULE_SAME_ORDER
        ),
        (None, _) if no_edit => format!("{RULE_NO_EDIT}, no node and no changed line of its own"),
        (None, _) => "R90.3-2, no changed node (the fact of today)".to_string(),
    };
    (kind, false, check)
}

/// [R90.7-1] The problems of the properties of the map of a step: complete (each changed node
/// is in exactly one entry) and checked (each entry has a check). An empty list: the map
/// keeps the properties.
#[must_use]
pub fn problems(map: &AstMap, facts: &[Fact]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    for fact in facts {
        if fact.kind.is_none() || fact.check.is_empty() {
            problems.push(format!("{} has no kind or no check", fact.id));
        }
        for node in &fact.nodes {
            if !seen.insert(*node) {
                problems.push(format!("n{node} is in two entries"));
            }
        }
    }
    for (index, entry) in map.entries.iter().enumerate() {
        if entry.kind.is_none() {
            problems.push(format!("n{} has no kind", index + 1));
        }
        if entry.entry.is_empty() && !seen.contains(&(index + 1)) {
            problems.push(format!("n{} is in no entry", index + 1));
        }
    }
    problems
}
