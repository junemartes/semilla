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

use semilla_core::EntryKind;
use semilla_syntax::{EditKind, Workspace};

use crate::diffmap::NodeKind;
use crate::transforms::Applied;
use crate::{BodyOracle, MapAnswer, MapQuery, MirPlace, StepInput, StepOutcome};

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
                    out.old.push(path.clone())
                } else {
                    out.new.push(path.clone())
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
                    .map(|line| format!(", line {line}"))
                    .unwrap_or_default();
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
        let item = edit
            .after
            .as_ref()
            .or(edit.before.as_ref())
            .map(|anchor| anchor.item.clone())
            .unwrap_or_default();
        let old_item = edit.before.as_ref().map(|anchor| anchor.item.clone()).unwrap_or_default();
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
            let side = if edit.kind == EditKind::ItemAdded { 1 } else { 0 };
            let member = if side == 1 { &edit.after } else { &edit.before }
                .as_ref()
                .map(|anchor| anchor.item.clone())
                .unwrap_or_default();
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

/// [R104.4-1] [R104.5-1] [R104.6-1] The statements of the step that the map check reads: each
/// statement with a list, and each statement whose check of design 94 does not hold.
pub(crate) fn plan(input: &StepInput, bodies: &dyn BodyOracle, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    let statements = crate::transforms::statements(input);
    let open: Vec<(bool, String, String)> = statements
        .into_iter()
        .filter(|key| key.1.contains(',') || key.2.contains(',') || outcome.transforms.failed.contains_key(key))
        .collect();
    let renames = crate::checks::body_renames(&outcome.renames.items, input.before, input.after);
    if !open.is_empty() {
        let mut paths: Vec<Vec<String>> = Vec::new();
        let mut queries = Vec::new();
        for (_, body, callee) in &open {
            let all: Vec<String> = list(body).into_iter().chain(list(callee)).collect();
            queries.push(query(trees, &all));
            paths.push(all);
        }
        let answers = bodies.code_maps(input.step, &renames, &queries);
        let before: BTreeMap<(bool, String, String), String> = outcome.transforms.failed.clone();
        for (at, key) in open.iter().enumerate() {
            let (inline, body, callee) = key;
            let answer = answers.as_ref().and_then(|list| list.get(at));
            let Some(answer) = answer else {
                outcome.transforms.failed.insert(
                    key.clone(),
                    with_first(
                        &before,
                        key,
                        format!("not checked ({RULE_LIMIT}): the step has no compiled code for the map check"),
                    ),
                );
                continue;
            };
            let map = found(answer, trees);
            if let Some(cause) = &map.refused {
                outcome.transforms.failed.insert(key.clone(), with_first(&before, key, cause.clone()));
                continue;
            }
            // [R94.5-1] [R104.4-3] A member with `#[track_caller]` is no callee that goes in.
            if let Some(member) = answer
                .inner
                .iter()
                .enumerate()
                .flat_map(|(side, list)| list.iter().map(move |name| (side, name)))
                .find(|(side, name)| {
                    trees[*side]
                        .items
                        .get(*name)
                        .is_some_and(|item| item.attrs.iter().any(|attr| attr.contains("track_caller")))
                })
            {
                outcome.transforms.failed.insert(
                    key.clone(),
                    with_first(
                        &before,
                        key,
                        format!(
                            "not checked ({RULE_LIMIT}): the member `{}` has `#[track_caller]`: the caller location is a value that the call gives",
                            member.1
                        ),
                    ),
                );
                continue;
            }
            if map.moved == 0 {
                outcome.transforms.failed.insert(
                    key.clone(),
                    with_first(
                        &before,
                        key,
                        format!(
                            "the map check finds no moved code: no element of {} is equal under the maps ({RULE_MAP})",
                            sets_text(body, callee, *inline)
                        ),
                    ),
                );
                continue;
            }
            let nodes = set_nodes(input, outcome, &paths[at], &map);
            // A node of an extract or an inline of design 94 between two members is a part of
            // the map (the map check reads the same code with each member in at its call).
            let members = &paths[at];
            let of_members = |text: &str| list(text).iter().all(|path| members.contains(path));
            let mut edits: Vec<usize> = nodes
                .iter()
                .filter(|(_, covered)| *covered)
                .map(|(edit, _)| *edit)
                .filter(|edit| {
                    outcome.transforms.nodes.get(edit).is_none_or(|kind| {
                        matches!(kind.kind, EntryKind::Extract | EntryKind::Inline) && kind.rule != RULE_MAP && kind.rule != RULE_DERIVED
                    })
                })
                .collect();
            if !edits.is_empty() {
                outcome.transforms.applied.retain(|applied| {
                    !(of_members(&applied.body) && of_members(&applied.callee) && !applied.body.contains(',') && !applied.callee.contains(','))
                });
                outcome
                    .transforms
                    .left
                    .retain(|left| !(members.contains(&left.body) && members.contains(&left.callee)));
                outcome.transforms.joins.retain(|(a, b)| !edits.contains(a) && !edits.contains(b));
            }
            edits.sort();
            if edits.is_empty() {
                outcome.transforms.failed.insert(
                    key.clone(),
                    with_first(
                        &before,
                        key,
                        format!(
                            "the map check explains no changed node of {} ({RULE_MAP})",
                            sets_text(body, callee, *inline)
                        ),
                    ),
                );
                continue;
            }
            let left = map.left[0].len() + map.left[1].len();
            let calls = if map.calls.is_empty() {
                "no call".to_string()
            } else {
                format!("{} call(s): {}", map.calls.len(), map.calls.join(", "))
            };
            let rest = if left == 0 {
                String::new()
            } else {
                format!("; {left} element place(s) differ: real edits inside the map ({RULE_INSIDE})")
            };
            let check = format!(
                "the map of code of {} ({RULE_ENTRY}): {} element place(s) are moved code (equal under the maps); the check put in {calls}{rest}",
                sets_text(body, callee, *inline),
                map.moved
            );
            let kind = if *inline { EntryKind::Inline } else { EntryKind::Extract };
            for edit in &edits {
                outcome.transforms.nodes.insert(
                    *edit,
                    NodeKind {
                        kind,
                        syntax_only: false,
                        rule: RULE_MAP,
                        check: check.clone(),
                        order: None,
                    },
                );
                outcome.transforms.stated.insert(*edit);
            }
            for edit in edits.iter().skip(1) {
                outcome.transforms.joins.push((*edit, edits[0]));
            }
            outcome.transforms.failed.remove(key);
            let inside: Vec<usize> = nodes.iter().filter(|(_, covered)| !covered).map(|(edit, _)| *edit).collect();
            // [R104.4-2] A real edit inside the map stays a real edit: its code differs in the
            // alignment of a root, so Semilla does not derive it as an added or a removed part.
            for edit in &inside {
                let Some(mir) = outcome.report.node_mir.get(edit) else { continue };
                let roots_of = &map.roots_of;
                let roots: BTreeSet<String> = (0..2)
                    .flat_map(|side| mir.places[side].iter().filter_map(move |place| roots_of.get(&(side, place.clone()))))
                    .flatten()
                    .cloned()
                    .collect();
                if roots.is_empty() {
                    continue;
                }
                let names: Vec<String> = roots.iter().map(|name| format!("`{name}`")).collect();
                outcome.transforms.possible.insert(
                    *edit,
                    format!(
                        "a real edit inside the map of code ({RULE_INSIDE}): after the check, this code differs in {}",
                        names.join(", ")
                    ),
                );
            }
            outcome
                .transforms
                .applied
                .retain(|applied| (applied.inline, &applied.body, &applied.callee) != (*inline, body, callee));
            outcome.transforms.applied.push(Applied {
                inline: *inline,
                body: body.clone(),
                callee: callee.clone(),
                edits: edits.clone(),
                explained: map.moved,
                left,
            });
            outcome.transforms.maps.push(MapEntry {
                inline: *inline,
                body: body.clone(),
                callee: callee.clone(),
                first: edits[0],
                inside,
                source: String::new(),
            });
        }
    }
}

/// [R106.1-1] The maps of code that Semilla derives alone (R104.7-1): phase 3 of a step, after
/// each statement of phase 1 took its nodes (design 106).
pub(crate) fn plan_derived(input: &StepInput, bodies: &dyn BodyOracle, outcome: &mut StepOutcome) {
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

/// [R104.7-1] [R104.7-2] The possible moves of code across methods: a body with a removed
/// statement and another body with an added statement. The map check of the two bodies on the
/// two sides decides: a region of each that is equal under one map of the locals, and that
/// explains each place of the two statements, is a map that Semilla derives when it is the only
/// one; else the two entries stay with the hint of the statement of the map.
fn derive_moves(input: &StepInput, bodies: &dyn BodyOracle, renames: &BTreeMap<String, String>, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    let mut removed: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut added: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, edit) in outcome
        .edits
        .iter()
        .enumerate()
        .filter(|(index, edit)| crate::astmap::is_node(edit) && !outcome.transforms.nodes.contains_key(index))
    {
        match (edit.kind, edit.before.as_ref(), edit.after.as_ref()) {
            (EditKind::Deleted, Some(anchor), _) if !anchor.path.is_empty() => removed.entry(anchor.item.clone()).or_default().push(index),
            (EditKind::Inserted, _, Some(anchor)) if !anchor.path.is_empty() => added.entry(anchor.item.clone()).or_default().push(index),
            _ => {}
        }
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for from in removed.keys() {
        for to in added.keys() {
            let same = outcome.renames.items.get(from).unwrap_or(from) == to;
            if !same
                && trees[0].items.contains_key(from)
                && trees[1].items.contains_key(to)
                && trees[1].items.contains_key(from)
                && trees[0].items.contains_key(to)
            {
                pairs.push((from.clone(), to.clone()));
            }
        }
    }
    // [R104.3-4] A pair of bodies that the agent refused is no map that Semilla derives.
    pairs.retain(|(from, to)| !input.step.agent.refusals.iter().any(|refusal| refusal.old == *from && refusal.new == *to));
    pairs.truncate(MOST_QUERIES);
    if pairs.is_empty() {
        return;
    }
    let queries: Vec<MapQuery> = pairs.iter().map(|(from, to)| query(trees, &[from.clone(), to.clone()])).collect();
    let Some(answers) = bodies.code_maps(input.step, renames, &queries) else {
        return;
    };
    // Each removed node and each added node: the maps that explain it.
    let mut fits: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut results: Vec<Option<(Found, Vec<usize>)>> = Vec::new();
    for (at, ((from, to), answer)) in pairs.iter().zip(&answers).enumerate() {
        let crossed: Vec<&(String, String, Vec<MirPlace>, Vec<MirPlace>)> =
            answer.crossed.iter().filter(|(_, _, old, _)| old.len() >= MOVE_ELEMENTS).collect();
        if crossed.is_empty() || answer.roots.iter().any(|root| root.refused.is_some()) {
            results.push(None);
            continue;
        }
        let map = found(answer, trees);
        let mut covered = Vec::new();
        for edit in removed[from].iter().chain(&added[to]) {
            let Some(mir) = outcome.report.node_mir.get(edit) else { continue };
            let old_side = outcome.edits[*edit].kind == EditKind::Deleted;
            let places = &mir.places[if old_side { 0 } else { 1 }];
            let hit = crossed.iter().any(|(_, _, old, new)| {
                places
                    .iter()
                    .all(|place| if old_side { old.contains(place) } else { new.contains(place) })
            });
            if !places.is_empty() && hit {
                covered.push(*edit);
                fits.entry(*edit).or_default().push(at);
            }
        }
        results.push(Some((map, covered)));
    }
    for (at, result) in results.into_iter().enumerate() {
        let Some((map, covered)) = result else { continue };
        let (from, to) = &pairs[at];
        let has_old = covered.iter().any(|edit| outcome.edits[*edit].kind == EditKind::Deleted);
        let has_new = covered.iter().any(|edit| outcome.edits[*edit].kind == EditKind::Inserted);
        let only = covered.iter().all(|edit| fits.get(edit).is_some_and(|list| list.len() == 1));
        let template = crate::transforms::template(false, from, to);
        if has_old && has_new && only {
            let check = format!(
                "the map of code of the old `{from}` into the new `{to}`: {} element place(s) are moved code (equal under one map of the locals); Semilla derives it alone (the only map that fits); to refuse it: `semilla pair refuse {from} {to} --reason '…'` ({})",
                map.moved,
                crate::identity::RULE_REFUSED
            );
            let mut edits = covered.clone();
            edits.sort();
            for edit in &edits {
                outcome.transforms.nodes.insert(
                    *edit,
                    NodeKind {
                        kind: EntryKind::Extract,
                        syntax_only: false,
                        rule: RULE_DERIVED,
                        check: check.clone(),
                        order: None,
                    },
                );
            }
            for edit in edits.iter().skip(1) {
                outcome.transforms.joins.push((*edit, edits[0]));
            }
            outcome.transforms.maps.push(MapEntry {
                inline: false,
                body: from.clone(),
                callee: to.clone(),
                first: edits[0],
                inside: Vec::new(),
                source: "Semilla".into(),
            });
        } else if has_old || has_new {
            // [R104.7-2] Not sure: the hunks stay, with the statement of the map as the hint.
            outcome.transforms.notes.push(format!("`{from}` → `{to}`: a possible move of code across methods ({RULE_HINT}): the map check finds equal code in the two bodies, and Semilla is not sure (another map fits, or a part of a region differs); the statement of the map explains it"));
            outcome.transforms.templates.push(template);
            for edit in covered {
                outcome.transforms.possible.insert(edit, format!("a possible move of code across methods: the map check finds this code equal in `{from}` and `{to}` ({RULE_HINT}); Semilla is not sure"));
            }
        }
    }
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
