//! [R103.3-1] [R103.3-3] [R103.4-1] The check of one pair of types over the nodes of a step.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use semilla_core::report::{EntryKind, NodeMir};

use super::{BodyCheck, Checked, TypeMap, check_body, part_of_type, tables, type_path};
use crate::{BodyStatus, MirTable, StepInput, StepOutcome};

/// The token places of the elements of a node on each side.
type Places = [BTreeSet<(String, usize, usize)>; 2];

/// [R103.3-1] [R103.3-3] [R103.4-1] The check of one pair: the bodies, the nodes that follow, the
/// declaration nodes, and the uses that do more.
pub(super) fn check_pair(input: &StepInput, outcome: &StepOutcome, map: &TypeMap, result: &mut Checked, taken: &BTreeSet<usize>) {
    let (old, new) = map.types();
    // [R106.3-3] The map of a conversion from the new value to the old value reads the new type
    // as its "old" side: the entry names the type of the old tree first.
    if map.reversed {
        result.old.clone_from(&new);
        result.new.clone_from(&old);
    } else {
        result.old.clone_from(&old);
        result.new.clone_from(&new);
    }
    result.lines.clone_from(&map.lines);
    let old_path = type_path(&old).map_or_default(|(path, _)| path);
    let pair = PairCheck {
        input,
        outcome,
        map,
        checks: body_checks(outcome, map, result),
        old_path,
    };
    let nodes: Vec<usize> = (0..outcome.edits.len())
        .filter(|index| crate::astmap::is_node(&outcome.edits[*index]))
        .collect();
    for edit in nodes {
        pair.node(edit, result, taken);
    }
    result.bodies = pair.bodies(result);
}

/// [R103.3-1] Each table of a body pair: an element follows when it follows in each table that
/// has its place. A body whose tables are all equal under the map goes to `result.equal`.
fn body_checks(outcome: &StepOutcome, map: &TypeMap, result: &mut Checked) -> BTreeMap<String, Vec<(BodyCheck, Arc<MirTable>)>> {
    let mut checks: BTreeMap<String, Vec<(BodyCheck, Arc<MirTable>)>> = BTreeMap::new();
    for (body, list) in tables(outcome) {
        let found: Vec<(BodyCheck, Arc<MirTable>)> = list.into_iter().map(|table| (check_body(map, &table), table)).collect();
        if found.iter().any(|(check, _)| check.mentions) {
            if found.iter().all(|(check, _)| check.all()) {
                result.equal.push(body.clone());
            }
            checks.insert(body, found);
        }
    }
    checks
}

/// The step, the map of one pair, and the checks of its bodies.
struct PairCheck<'a, 's, 'w> {
    input: &'a StepInput<'s, 'w>,
    outcome: &'a StepOutcome,
    map: &'a TypeMap,
    checks: BTreeMap<String, Vec<(BodyCheck, Arc<MirTable>)>>,
    /// The path of the old type.
    old_path: String,
}

impl PairCheck<'_, '_, '_> {
    /// The check of one node: a declaration node, a node that follows, or a use that does more.
    fn node(&self, edit: usize, result: &mut Checked, taken: &BTreeSet<usize>) {
        let outcome = self.outcome;
        // [R106.1-1] A statement can take a node of a part that Semilla derives; a pair that
        // Semilla derives takes no node that another part has.
        // [R106.2-5] A node of another statement stays in the check of a statement: the plan
        // decides the owner of the place (`one_owner_of_kinds`).
        let held = if result.derived {
            outcome.transforms.nodes.contains_key(&edit)
        } else {
            false
        };
        if taken.contains(&edit) || held {
            return;
        }
        let anchors = [outcome.edits[edit].before.as_ref(), outcome.edits[edit].after.as_ref()];
        let items: Vec<&str> = anchors.iter().flatten().map(|anchor| anchor.item.as_str()).collect();
        // The declaration of a type of the pair (the type, its fields, its variants).
        if items
            .iter()
            .any(|item| part_of_type(item, &self.map.new_path) || part_of_type(item, &self.old_path))
        {
            result.edits.push(edit);
            return;
        }
        let fact = outcome
            .fact_of
            .get(edit)
            .copied()
            .flatten()
            .and_then(|fact| outcome.report.facts.get(fact));
        let trees = [self.input.before, self.input.after];
        let kind = crate::diffmap::node_kind(&outcome.edits[edit], outcome.report.node_mir.get(&edit), fact, trees);
        if kind.syntax_only {
            return;
        }
        let empty = [BTreeSet::new(), BTreeSet::new()];
        let mir = outcome.report.node_mir.get(&edit);
        let places = mir.map_or(&empty, |mir| &mir.places);
        if kind.kind == EntryKind::TypeChange && places[0].is_empty() && places[1].is_empty() {
            self.signature_node(edit, &items, result);
            return;
        }
        if !matches!(kind.kind, EntryKind::Replace | EntryKind::Add | EntryKind::Delete | EntryKind::TypeChange)
            || (places[0].is_empty() && places[1].is_empty())
        {
            return;
        }
        let Some(mir) = mir else { return };
        let (follows, line) = self.elements_follow(mir, places);
        if follows {
            result.edits.push(edit);
            result.follows.push(edit);
        } else if mir.bodies.iter().any(|body| self.checks.contains_key(body)) {
            result.more.push((edit, line.map_or(0, |line| line + 1)));
        }
    }

    /// [R103.3-3] A changed signature that changes only by the map: the compiled signature of the
    /// body is equal under the map, and the text of the part (a parameter, the result, a bound, a
    /// `where` clause) is equal under the map of the names.
    fn signature_node(&self, edit: usize, items: &[&str], result: &mut Checked) {
        let Some(item) = items.first() else { return };
        let edit_texts = &self.outcome.edits[edit];
        let texts = (edit_texts.text_before.as_deref(), edit_texts.text_after.as_deref());
        let text_follows = match texts {
            (Some(old), Some(new)) => self.map.text_follows(old, new),
            _ => false,
        };
        if let Some(found) = self.checks.get(*item)
            && found.iter().all(|(check, _)| check.signature)
            && text_follows
        {
            result.edits.push(edit);
            result.follows.push(edit);
        } else if self.checks.contains_key(*item) {
            result.more.push((edit, 0));
        }
    }

    /// [R103.3-1] True if each element of the node is equal under the map: each place of the
    /// node is an element of a table of one of its bodies, and in each table that has it the
    /// element is equal under the map. With the line of the table of the last new element that
    /// differs.
    fn elements_follow(&self, mir: &NodeMir, places: &Places) -> (bool, Option<usize>) {
        let mut follows = !mir.bodies.is_empty();
        let mut line: Option<usize> = None;
        if mir.bodies.iter().any(|body| {
            !self.checks.contains_key(body)
                && !self
                    .outcome
                    .bodies
                    .iter()
                    .any(|known| known.name == *body && matches!(known.status, BodyStatus::Equal { .. }))
        }) {
            follows = false;
        }
        for (side, place) in (0..2).flat_map(|side| places[side].iter().map(move |place| (side, place))) {
            self.place_follows(mir, (side, place), &mut follows, &mut line);
        }
        (follows, line)
    }

    /// The check of one place of a node in each table of its bodies.
    fn place_follows(&self, mir: &NodeMir, (side, place): (usize, &(String, usize, usize)), follows: &mut bool, line: &mut Option<usize>) {
        let mut seen = false;
        let hits = mir
            .bodies
            .iter()
            .filter_map(|body| self.checks.get(body))
            .flatten()
            .flat_map(|(check, table)| {
                (0..table.ranges[side].len())
                    .filter(move |index| table.ranges[side][*index].0.as_ref() == Some(place))
                    .map(move |index| (check, index))
            });
        for (check, index) in hits {
            seen = true;
            if !check.equal[side].contains(&index) {
                *follows = false;
                if side == 1
                    && let Some(found) = check.lines.get(&index)
                {
                    *line = Some(*found);
                }
            }
        }
        if !seen {
            *follows = false;
        }
    }

    /// The bodies of the entry: the equal bodies, the bodies of each node that follows, and the
    /// checked item of each node that follows.
    fn bodies(&self, result: &Checked) -> Vec<String> {
        let mut bodies: BTreeSet<String> = result.equal.iter().cloned().collect();
        for edit in &result.follows {
            if let Some(mir) = self.outcome.report.node_mir.get(edit) {
                bodies.extend(mir.bodies.iter().cloned());
            }
            if let Some(anchor) = self.outcome.edits[*edit].before.as_ref()
                && self.checks.contains_key(&anchor.item)
            {
                bodies.insert(anchor.item.clone());
            }
        }
        bodies.into_iter().collect()
    }
}
