//! Design 104: the map of code across functions (N bodies into M bodies).
//!
//! - [R104.4-1] One check for a set of old bodies and a set of new bodies: on each side, each
//!   member that only members call goes in at each of its calls (the callee that goes in of
//!   design 94 and 95); each other member is a root; the two texts of each root align. An element
//!   that is equal on the two sides is "moved code" (equal code under the maps of the alignment).
//! - [R104.4-2] Each other element is a real edit inside the map: its node keeps its own kind,
//!   check, and lines, and the entry of the map links it.
//! - [R104.4-3] The limits of design 94.5 hold (`#[track_caller]`, recursion, the generic and the
//!   unwind rules of the inline): where the check cannot decide, the statement is false with the
//!   cause "not checked", never "moved code".
//! - [R104.5-1] The statements `#[extract]` and `#[inlined]` take a list on each side.
//! - [R104.6-1] One entry for the statement: the two sets, the count of the moved elements, each
//!   call that the check put in, and the real edits inside the map as links to their entries.
//! - [R104.7-1] [R104.7-2] A removed region of one body that is equal to an added region of
//!   another body under one map of the locals: Semilla derives the map when exactly one fits and
//!   the map explains each place of the two regions; else the hunks stay with a hint (the
//!   statement of the map).
//!
//! The pass reads the data of the step and one check of the oracle for each set. No search over
//! maps, no solver.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::{EditKind, Workspace};

use crate::{BodyOracle, MapAnswer, MapQuery, MirPlace, StepInput, StepOutcome};

mod moves;
mod plan;

use moves::derive_moves;
pub(crate) use plan::plan;

/// The name of the phase in the timing of a step.
pub const PHASE: &str = "the map of code across functions (design 104)";

pub const RULE_MAP: &str = "R104.4-1";
pub const RULE_INSIDE: &str = "R104.4-2";
pub const RULE_LIMIT: &str = "R104.4-3";
pub const RULE_FORM: &str = "R104.5-1";
pub const RULE_ENTRY: &str = "R104.6-1";
pub const RULE_DERIVED: &str = "R104.7-1";
pub const RULE_HINT: &str = "R104.7-2";

/// [R104.7-1] The least count of the elements of a region that moves between two bodies (a
/// smaller region is a usual edit). (Decided by Claude.)
pub const MOVE_ELEMENTS: usize = 2;

/// [R104.7-1] The most queries of the possible moves of a step (Decided by Claude).
const MOST_QUERIES: usize = 8;

/// The parts of a side of a statement: `A,B` gives `A` and `B`.
fn list(text: &str) -> Vec<String> {
    text.split(',').filter(|part| !part.is_empty()).map(str::to_string).collect()
}

/// True if `path` is `root` or an item in it.
fn under(path: &str, root: &str) -> bool {
    path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with("::"))
}

/// The query of the sets of a statement: each path on each side where the tree has it.
fn query(trees: [&Workspace; 2], paths: &[String]) -> MapQuery {
    let mut out = MapQuery::default();
    for path in paths {
        for (side, tree) in trees.iter().enumerate() {
            if let Some(item) = tree.items.get(path) {
                if side == 0 {
                    out.old.push(path.clone());
                } else {
                    out.new.push(path.clone());
                }
                // A public item: a different crate can call it, so it is a root.
                if item.vis == "pub" {
                    out.roots[side].push(path.clone());
                }
            }
        }
    }
    out
}

/// The result of the map check of one set, for the nodes of the step.
#[derive(Clone, Debug, Default)]
struct Found {
    /// The places that the map explains on each side (moved code and equal code).
    explained: [BTreeSet<MirPlace>; 2],
    /// The places that differ after the check.
    left: [BTreeSet<MirPlace>; 2],
    moved: usize,
    calls: Vec<String>,
    /// The places of the calls that the check put in.
    calls_at: [BTreeSet<MirPlace>; 2],
    /// The roots whose alignment has each place that differs.
    roots_of: BTreeMap<(usize, MirPlace), BTreeSet<String>>,
    refused: Option<String>,
}

/// Reads one answer: the places that it explains and the places that differ.
fn found(answer: &MapAnswer, trees: [&Workspace; 2]) -> Found {
    let mut out = Found::default();
    if !answer.missing.is_empty() {
        out.refused = Some(format!(
            "no compiled body of {} on its side",
            answer.missing.iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", ")
        ));
    }
    if answer.roots.is_empty() && out.refused.is_none() {
        out.refused =
            Some("no member of the set is a body of the two sides that a member outside the set can call (name the callers too)".to_string());
    }
    for root in &answer.roots {
        if let Some(cause) = &root.refused {
            out.refused.get_or_insert_with(|| format!("not checked ({RULE_LIMIT}): {cause}"));
            continue;
        }
        for side in 0..2 {
            for element in &root.left[side] {
                if let Some(place) = &element.tokens {
                    out.left[side].insert(place.clone());
                }
            }
        }
        for side in 0..2 {
            for place in &root.places[side] {
                out.explained[side].insert(place.clone());
            }
            for (callee, at) in &root.calls[side] {
                let line = at
                    .as_ref()
                    .and_then(|place| crate::transforms::line_of(trees[side], &place.0, place.1))
                    .map_or_default(|line| format!(", line {line}"));
                out.calls.push(format!(
                    "`{callee}` in the {} `{}`{line}",
                    if side == 0 { "old" } else { "new" },
                    root.name
                ));
                // The place of a call that the check put in: the code of the callee is there.
                if let Some(place) = at {
                    out.calls_at[side].insert(place.clone());
                }
            }
            for element in &root.left[side] {
                if let Some(place) = &element.tokens {
                    out.roots_of.entry((side, place.clone())).or_default().insert(root.name.clone());
                }
            }
        }
        out.moved += root.moved;
    }
    // [R104.7-1] The code that moves between two roots is moved code.
    for (_, _, old, new) in answer.crossed.iter().filter(|(_, _, old, _)| old.len() >= MOVE_ELEMENTS) {
        for place in old {
            out.left[0].remove(place);
        }
        for place in new {
            out.left[1].remove(place);
        }
        out.moved += old.len() + new.len();
    }
    for side in 0..2 {
        let calls = out.calls_at[side].clone();
        out.explained[side].extend(calls);
        let left = out.left[side].clone();
        out.explained[side].retain(|place| !left.contains(place));
    }
    for (_, _, old, new) in answer.crossed.iter().filter(|(_, _, old, _)| old.len() >= MOVE_ELEMENTS) {
        out.explained[0].extend(old.iter().cloned());
        out.explained[1].extend(new.iter().cloned());
    }
    out
}

/// The nodes of the step in the items of a set, with their places: the edit, and true if each
/// place of the node is explained by the map.
fn set_nodes(input: &StepInput, outcome: &StepOutcome, paths: &[String], map: &Found) -> Vec<(usize, bool)> {
    let index_of = crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before);
    let mut out = Vec::new();
    for (index, edit) in outcome.edits.iter().enumerate().filter(|(_, edit)| crate::astmap::is_node(edit)) {
        let item = edit.after.as_ref().or(edit.before.as_ref()).map_or_default(|anchor| anchor.item.clone());
        let old_item = edit.before.as_ref().map_or_default(|anchor| anchor.item.clone());
        if !paths.iter().any(|path| under(&item, path) || under(&old_item, path)) {
            continue;
        }
        let Some(mir) = outcome.report.node_mir.get(&index) else { continue };
        let places = &mir.places;
        let whole = matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved);
        let covered = (0..2).all(|side| {
            places[side]
                .iter()
                .all(|place| map.explained[side].contains(place) && !map.left[side].contains(place))
        });
        let some = places.iter().any(|list| !list.is_empty()) || whole;
        // An added or a removed member: no place in its body differs after the check, and the
        // check put some of its code in (an element of its body is explained).
        let member_clean = !whole || {
            let side = usize::from(edit.kind == EditKind::ItemAdded);
            let member = if side == 1 { &edit.after } else { &edit.before }
                .as_ref()
                .map_or_default(|anchor| anchor.item.clone());
            let of_member: Vec<&crate::BodyComparison> = outcome
                .bodies
                .iter()
                .filter(|body| index_of.item_of(body).is_some_and(|item| under(&item, &member)))
                .collect();
            let inside = |place: &MirPlace| of_member.iter().any(|body| crate::transforms::inside(place, Some(body)));
            !of_member.is_empty() && !map.left[side].iter().any(inside) && map.explained[side].iter().any(inside)
        };
        out.push((index, some && covered && member_clean));
    }
    out
}

/// The text of the sets of a statement.
fn sets_text(body: &str, callee: &str, inline: bool) -> String {
    let quote = |text: &str| list(text).iter().map(|path| format!("`{path}`")).collect::<Vec<_>>().join(", ");
    if inline {
        format!("the new {} with the code of the old {}", quote(body), quote(callee))
    } else {
        format!("the old {} into the new {}", quote(body), quote(callee))
    }
}

/// [R106.1-1] The maps of code that Semilla derives alone (R104.7-1): phase 3 of a step, after
/// each statement of phase 1 took its nodes (design 106).
pub(crate) fn plan_derived(input: &StepInput, bodies: &impl BodyOracle, outcome: &mut StepOutcome) {
    let renames = crate::checks::body_renames(&outcome.renames.items, input.before, input.after);
    derive_moves(input, bodies, &renames, outcome);
}

/// [R104.6-1] The entry of a map of code: the statement (or Semilla), its first node, and the
/// nodes of the real edits inside the map.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MapEntry {
    pub inline: bool,
    pub body: String,
    pub callee: String,
    pub first: usize,
    pub inside: Vec<usize>,
    /// "Semilla" for a map that Semilla derives alone (R104.7-1); empty for a statement.
    pub source: String,
}

/// [R104.6-1] The real edits inside each map, as links to their entries, in the check of the
/// entry of the map (after the facts of the map exist).
pub(crate) fn finish(outcome: &mut StepOutcome) {
    let maps = outcome.transforms.maps.clone();
    for entry in maps {
        let Some(first) = outcome.fact_of.get(entry.first).copied().flatten() else {
            continue;
        };
        let mut links: Vec<String> = entry
            .inside
            .iter()
            .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
            .filter(|fact| *fact != first)
            .filter_map(|fact| outcome.report.facts.get(fact).map(|fact| fact.id.clone()))
            .collect();
        links.sort();
        links.dedup();
        if links.is_empty() {
            continue;
        }
        if let Some(fact) = outcome.report.facts.get_mut(first) {
            fact.check = format!("{}; the real edits inside the map: {}", fact.check, links.join(", "));
        }
    }
}

/// [R94.6-1] [R104.4-1] The cause of a statement whose map check does not hold: the cause of the
/// check of R94.6-1 first (a statement of one callee), then the cause of the map check.
fn with_first(before: &BTreeMap<(bool, String, String), String>, key: &(bool, String, String), cause: String) -> String {
    match before.get(key) {
        Some(first) => format!("{first}; the map check ({RULE_MAP}): {cause}"),
        None => cause,
    }
}
