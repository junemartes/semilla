//! The control-flow map (L2, design 98): each graph change of the step goes to exactly one entry
//! of the map of the diff (design 90).
//!
//! A graph change is an added, a removed, or a changed point, or an added or a removed arrow
//! (design 60). The graph compare (`flow.rs`) gives each change its anchor: the MIR elements of
//! its point. After the map of the diff is complete (the kinds, the merges, the splits, the
//! entries of the code left by a transformation), this pass gives each change its entry:
//!
//! 1. [R98.2-1] the projection of design 90: the entry of the node that owns a MIR element of the
//!    point (`StepReport::node_mir`, the owner rule of design 40.3);
//! 2. [R98.3-1] else the entry of the smallest changed node that holds the place of the point,
//!    with the mark "implicit"; a point that the source has no node for (a check, the panic of a
//!    check, a point of a macro of another crate) has the mark too;
//! 3. else the entry of the body (the entry with the most changes of the body, else its entry of
//!    the section "compiled code that changes with no edit"), with the mark "implicit";
//! 4. [R98.4-1] a body with no edit: its entry of the section "compiled code that changes with no
//!    edit" (R92.4-1), else a line of its own in that section;
//! 5. [R98.6-1] a change whose entry is a transformation is explained by the check of the
//!    transformation (the entry lists none), unless its place is code that the check does not
//!    explain (R94.1-2): then it goes to that real edit. The equal MIR of a body (at a level of
//!    the normal form) explains each change of the body.
//!
//! The map gives no proof (R98.9-1): it changes no compare result, no proof result, and no kind.

use std::collections::BTreeMap;

use semilla_core::{EntryKind, Fact};

use crate::MirPlace;
use crate::flow::{BodyChanges, Element, Part};

mod entries;

/// The name of the phase in the timing of a step.
pub const PHASE: &str = "the control-flow map (design 98)";

/// The rules of design 98.
pub const RULE_PAIR: &str = "R98.1-1";
pub const RULE_ENTRY: &str = "R98.2-1";
pub const RULE_IMPLICIT: &str = "R98.3-1";
pub const RULE_NO_ENTRY: &str = "R98.4-1";
pub const RULE_EXPLAINED: &str = "R98.6-1";

/// The entry of one graph change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placed {
    /// The index of the fact, or `None`: no entry (a line of its own, R98.4-1).
    fact: Option<usize>,
    implicit: bool,
    /// [R98.6-1] The words of the check that explains the change.
    explained: Option<String>,
}

/// The order of the sections for the choice between two entries: a real edit, then "not
/// mapped", "compiled code that changes with no edit", a transformation, "syntax only".
fn rank(fact: &Fact) -> u8 {
    match fact.section() {
        Some(0) => 0,
        Some(2) => 1,
        Some(1) => 2,
        Some(3) => 3,
        Some(4) => 4,
        _ => 5,
    }
}

fn number(fact: &Fact) -> usize {
    fact.id.strip_prefix('f').and_then(|number| number.parse().ok()).unwrap_or(usize::MAX)
}

/// The entry of a list of candidates: the first section, then the lowest number.
fn best(facts: &[Fact], found: &[usize]) -> Option<usize> {
    found
        .iter()
        .copied()
        .filter(|at| *at < facts.len())
        .min_by_key(|at| (rank(&facts[*at]), number(&facts[*at])))
}

/// [R98.6-1] The words of the check of a transformation entry.
fn check_words(fact: &Fact) -> String {
    match fact.kind {
        Some(EntryKind::Extract) => "the check of the extract".into(),
        Some(EntryKind::Inline) => "the check of the inline".into(),
        Some(EntryKind::Reorder) => "the check of the new order".into(),
        Some(EntryKind::Rename) => "the check of the rename".into(),
        Some(EntryKind::Move) => "the check of the move".into(),
        _ => "the equal MIR of the node (same code)".into(),
    }
}

/// True for an entry of the section "compiled code that changes with no edit" (R92.4-1).
fn no_edit(fact: &Fact) -> bool {
    fact.section() == Some(1)
}

/// The count of the graph changes of an element: one for each part (the point and each arrow).
fn units(element: &Element) -> usize {
    element.parts.len()
}

/// The groups of the flow lines: the order key, and the counts with the names.
type FlowGroups = Vec<((u8, String), (usize, usize, Vec<String>))>;

/// [R98.2-2] The short form of the graph changes of an entry: the counts by kind in the order
/// added, removed, changed, then the arrows; a single point has its text; a kind whose changes
/// are each implicit has the mark.
#[must_use]
pub fn summary(parts: &[(Part, bool)]) -> String {
    fn plural(label: &str, count: usize) -> String {
        if count == 1 {
            return label.to_string();
        }
        // [R100.4-1] `call moved in` gives `calls moved in`.
        if let Some((head, rest)) = label.split_once(" moved ") {
            return format!("{} moved {rest}", plural(head, count));
        }
        match label {
            "branch" => "branches".into(),
            "entry" => "entries".into(),
            label if label.starts_with("changed ") => match label {
                "changed condition" | "changed call target" | "changed panic call" | "changed check" | "changed loop" => format!("{label}s"),
                other => format!("{other}s"),
            },
            other => format!("{other}s"),
        }
    }
    // The kinds of each group in the order of their first change.
    let mut order: Vec<(u8, String)> = Vec::new();
    let mut groups: BTreeMap<(u8, String), (usize, usize, Vec<String>)> = BTreeMap::new();
    for (part, implicit) in parts {
        let key = (part.group, part.label.clone());
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        let entry = groups.entry(key).or_default();
        entry.0 += 1;
        entry.1 += usize::from(*implicit);
        if !part.text.is_empty() && !entry.2.contains(&part.text) {
            entry.2.push(part.text.clone());
        }
    }
    order.sort_by_key(|(group, _)| *group);
    let groups: FlowGroups = order
        .into_iter()
        .map(|key| {
            let value = groups.remove(&key).unwrap_or_default();
            (key, value)
        })
        .collect();
    let mut out = Vec::new();
    for ((group, label), (count, implicit, texts)) in groups {
        let sign = match group {
            0 | 3 => "+",
            1 | 4 => "−",
            _ => "",
        };
        let mut marks: Vec<String> = Vec::new();
        if count == 1 && texts.len() == 1 && group != 2 {
            marks.push(format!("`{}`", semilla_core::text::flat_text(&texts[0])));
        } else if count == 1 && texts.len() == 1 {
            marks.push(texts[0].clone());
        }
        if implicit == count {
            marks.push("implicit".into());
        } else if implicit > 0 {
            marks.push(format!("{implicit} implicit"));
        }
        let marks = if marks.is_empty() {
            String::new()
        } else {
            format!(" ({})", marks.join(", "))
        };
        out.push(format!("{sign}{count} {}{marks}", plural(&label, count)));
    }
    out.join(", ")
}

/// The places of the anchor of one side.
fn anchor_places(element: &Element) -> impl Iterator<Item = &(usize, MirPlace)> {
    element.anchor.elements.iter().chain(element.anchor.points.iter())
}

/// [R98.2-1] Gives each graph change of the step its entry (design 98), and the graph part of
/// each entry. It runs after the map of the diff is complete (`diffmap::entries`).
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let bodies: Vec<BodyChanges> = std::mem::take(&mut outcome.flow_changes);
    if bodies.is_empty() || outcome.report.flow.is_none() {
        outcome.flow_changes = bodies;
        return;
    }
    let full_step = semilla_core::budget::step_text_command(outcome.report.step);
    let placed = entries::Placing::new(input, outcome).place(&bodies);
    let facts = &outcome.report.facts;
    let mut tally = entries::Tally::default();
    for (body, list) in bodies.iter().zip(&placed) {
        tally.add_body(facts, body, list);
    }
    let flow = outcome.report.flow.as_mut().expect("the flow data");
    tally.fact_entries(facts, &bodies, flow, &full_step);
    for (body, list) in bodies.iter().zip(&placed) {
        entries::explained_line(facts, body, list, flow);
    }
    tally.finish(flow);
    // [R102.4-3] The points with no pair of each body pair with a graph on the two sides.
    for body in bodies.iter().filter(|body| body.points[0] > 0 && body.points[1] > 0) {
        let alone = body
            .elements
            .iter()
            .flat_map(|element| &element.parts)
            .filter(|part| matches!(part.group, 0 | 1))
            .count();
        flow.pairing.insert(body.name.clone(), [alone, body.points[0] + body.points[1]]);
    }
    // [R106.22-1] The causes of the compiled differences read the bodies after the map.
    outcome.flow_changes = bodies;
}

/// [R106.22-2] True for a graph change that the source does not show: an implicit change (no
/// source node), a drop, an unwind path, or a new target of the same call.
fn hidden(part: &Part, implicit: bool) -> bool {
    implicit || part.label == "changed call target" || part.label.contains("drop") || part.label.contains("unwind")
}

/// [R106.22-2] The short form of the hidden graph changes (`true`) or of the other graph
/// changes (`false`) of an entry.
fn hidden_summary(parts: &[(Part, bool)], which: bool) -> String {
    let chosen: Vec<(Part, bool)> = parts
        .iter()
        .filter(|(part, implicit)| hidden(part, *implicit) == which)
        .cloned()
        .collect();
    summary(&chosen)
}

/// True for the line of a body that one tree has (`graph added: 6 points, 5 arrows`).
fn head_whole(line: &str) -> bool {
    line.starts_with("graph added") || line.starts_with("graph removed")
}

/// [R98.5-1] The lines of the full text: each graph change with its entry (design 98).
#[must_use]
pub fn lines(flow: &semilla_core::report::FlowReport) -> Vec<String> {
    let Some(cover) = &flow.cover else { return Vec::new() };
    let mut out = vec![format!("    each control-flow change (of {}):", cover.total)];
    out.extend(cover.list.iter().map(|line| format!("      {line}")));
    out
}
