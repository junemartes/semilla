//! The map of the diff (design 90): the MIR alignment of each body pair, its projection onto
//! the syntax tree, and the one fact.
//!
//! - The alignment (R90.1-1) is the element compare of design 40.3 with one more step: the
//!   elements that differ pair inside each aligned region (`semilla_normal::elements`). The
//!   check of a step has no edit list, so no changed node of the map belongs to a fact: each
//!   fact has the kind of an entry with no node (R90.3-2).
//! - The one fact (R90.3-1): each entry of the map is a fact of the step with its kind, its
//!   nodes, its source, and its check. A fact of the agent is the source of its entries.
//!
//! - Design 92: a syntax-only node with no partner is an addition or a removal (R92.3-1), the
//!   nodes of one change make one entry (R92.6-1), and an entry has one kind (R92.7-1).
//!
//! Each rule reads data that the step already has: no search, no solver.

use std::collections::BTreeSet;

use semilla_core::{AstMap, EntryKind, Fact};

use crate::StepOutcome;

pub(crate) mod inner;

/// [R90.2-1] The check words of an entry whose nodes each align with an equal MIR element.
pub(crate) const SAME_WORDS: &str = "equal MIR";
pub const RULE_PAIR: &str = "R90.2-5";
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

impl NodeKind {}

/// [R90.3-1] Gives each fact of the step the fields of the one fact (design 90): its nodes, its
/// kind, its check, its source, and the mark "not stated" (R90.5-2). It runs after the facts of
/// the agent and the claims of the intent files have their results.
pub(crate) fn entries(outcome: &mut StepOutcome) {
    if outcome.report.ast.is_none() {
        return;
    }
    // The check of a step has no edit list: no node of the map belongs to a fact.
    let agents = outcome.report.agent_facts.clone();
    let explained = outcome.explained.clone();
    let doc_test_facts = outcome.doc_test_facts.clone();
    for fact in &mut outcome.report.facts {
        fact.nodes = Vec::new();
        // [R94.1-2] The entry of the code that a transformation does not explain keeps its
        // kind and its check.
        let (kind, syntax_only, check) = match fact.kind {
            Some(kind) if fact.part == "transformation" => (kind, false, fact.check.clone()),
            _ => no_node_kind(fact),
        };
        fact.kind = Some(kind);
        // [R123-14] A doc test is compiled code of a test target: its entry is never "syntax only".
        // [R123-19] So is the entry of a fact that owns the code of a macro call with a changed doc
        // test of a made item.
        fact.syntax_only = syntax_only && fact.part != "doc test" && !doc_test_facts.contains(&fact.id);
        fact.check = check;
        fact.check_head = 0;
        // [R94.3-2] [R94.4-3] A transformation whose parts depend on each other.
        fact.order = no_node_order(fact);
        if let Some(cause) = &fact.order
            && fact.no_edit()
        {
            fact.check = format!("{}, {cause}", crate::transforms::RULE_ORDER);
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
        let proved = item.as_ref().is_some_and(|item| explained.contains(item));
        fact.source = source;
        // [R90.5-2] A real edit that no statement names.
        fact.not_stated = fact.counts_as_real() && fact.source.is_empty() && !proved;
    }
}

/// [R94.4-3] The mark "the order can matter" of an entry with no node: an item with a new order
/// to an item that can give a macro (design 54.2).
fn no_node_order(fact: &Fact) -> Option<String> {
    (fact.part == "macro scope")
        .then(|| "an item gets a new order to an item that can give a macro: a macro call can get a different definition (design 54.2)".into())
}

/// [R90.3-2] The kind of an entry with no changed node: the compiled code of a body with no edit
/// at its place, or a line of the public API. The entry keeps its fact of today.
fn no_node_kind(fact: &Fact) -> (EntryKind, bool, String) {
    use semilla_core::Category;
    let kind = match fact.category {
        Category::Added => EntryKind::Add,
        Category::Removed => EntryKind::Delete,
        Category::Rename => EntryKind::Rename,
        Category::Move => EntryKind::Move,
        // [R94.4-1] Items at a new place in their module: the same items in another order.
        Category::Layout if fact.description.contains("at a new place") => EntryKind::Reorder,
        // [R94.4-3] An item with a new order to an item that can give a macro.
        Category::Macro if fact.part == "macro scope" => EntryKind::Reorder,
        // A new layout: the tokens are equal.
        Category::Layout => EntryKind::SameCode,
        _ => EntryKind::Replace,
    };
    // [R92.4-1] An entry with no node and no changed line of its own is not a real edit: the
    // compiled code of a body with no edit at its place, or a line of the public API of a pair.
    let no_edit = fact.positions.is_empty() && fact.at.is_some() && fact.part != "identity";
    let check = match kind {
        // [R90.2-5] A pair of items: the fact exists only when the pair passes its check.
        EntryKind::Rename | EntryKind::Move if no_edit => {
            format!("{RULE_NO_EDIT}, a line of the public API of a pair; the pair check holds ({RULE_PAIR})")
        }
        EntryKind::Rename | EntryKind::Move => format!("{RULE_PAIR}, the pair check holds"),
        EntryKind::SameCode => "R90.3-2, equal tokens (a new layout)".to_string(),
        EntryKind::Reorder if fact.part == "macro scope" => format!("{}, the items in another order", crate::transforms::RULE_ORDER),
        EntryKind::Reorder => format!(
            "{}, the items in another order with equal tokens; the compiled code is the same",
            crate::transforms::RULE_SAME_ORDER
        ),
        _ if no_edit => format!("{RULE_NO_EDIT}, no node and no changed line of its own"),
        _ => "R90.3-2, no changed node (the fact of today)".to_string(),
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
