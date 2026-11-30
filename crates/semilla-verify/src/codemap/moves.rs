//! [R104.7-1] [R104.7-2] The possible moves of code across methods that Semilla derives.

use std::collections::BTreeMap;

use semilla_core::EntryKind;
use semilla_syntax::{EditKind, Workspace};

use super::{Found, MOST_QUERIES, MOVE_ELEMENTS, MapEntry, RULE_DERIVED, RULE_HINT, found, query};
use crate::diffmap::NodeKind;
use crate::{BodyOracle, MapAnswer, MirPlace, StepInput, StepOutcome};

/// [R104.7-1] [R104.7-2] The possible moves of code across methods: a body with a removed
/// statement and another body with an added statement. The map check of the two bodies on the
/// two sides decides: a region of each that is equal under one map of the locals, and that
/// explains each place of the two statements, is a map that Semilla derives when it is the only
/// one; else the two entries stay with the hint of the statement of the map.
pub(super) fn derive_moves(input: &StepInput, bodies: &impl BodyOracle, renames: &BTreeMap<String, String>, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    let moves = Moves::new(input, outcome);
    if moves.pairs.is_empty() {
        return;
    }
    let queries: Vec<crate::MapQuery> = moves.pairs.iter().map(|(from, to)| query(trees, &[from.clone(), to.clone()])).collect();
    let Some(answers) = bodies.code_maps(input.step, renames, &queries) else {
        return;
    };
    // Each removed node and each added node: the maps that explain it.
    let mut fits: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let results: Vec<Option<(Found, Vec<usize>)>> = moves
        .pairs
        .iter()
        .zip(&answers)
        .enumerate()
        .map(|(at, (pair, answer))| moves.cover(outcome, trees, (at, pair, answer), &mut fits))
        .collect();
    for (at, result) in results.into_iter().enumerate() {
        let Some((map, covered)) = result else { continue };
        Moves::apply(outcome, &fits, &moves.pairs[at], (map, covered));
    }
}

/// The nodes of the removed statements and of the added statements of each body, and the pairs
/// of bodies that the map check reads.
struct Moves {
    removed: BTreeMap<String, Vec<usize>>,
    added: BTreeMap<String, Vec<usize>>,
    pairs: Vec<(String, String)>,
}

impl Moves {
    fn new(input: &StepInput, outcome: &StepOutcome) -> Self {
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
        let mut pairs: Vec<(String, String)> = removed
            .keys()
            .flat_map(|from| added.keys().map(move |to| (from, to)))
            .filter(|(from, to)| {
                let same = outcome.renames.items.get(*from).unwrap_or(from) == *to;
                !same
                    && trees[0].items.contains_key(*from)
                    && trees[1].items.contains_key(*to)
                    && trees[1].items.contains_key(*from)
                    && trees[0].items.contains_key(*to)
            })
            .map(|(from, to)| (from.clone(), to.clone()))
            .collect();
        // [R104.3-4] A pair of bodies that the agent refused is no map that Semilla derives.
        pairs.retain(|(from, to)| !input.step.agent.refusals.iter().any(|refusal| refusal.old == *from && refusal.new == *to));
        pairs.truncate(MOST_QUERIES);
        Self { removed, added, pairs }
    }

    /// The map of one answer and the nodes of the pair that it covers, or `None` if the answer
    /// has no region of a move. Each covered node gets the index of the pair in `fits`.
    fn cover(
        &self,
        outcome: &StepOutcome,
        trees: [&Workspace; 2],
        (at, (from, to), answer): (usize, &(String, String), &MapAnswer),
        fits: &mut BTreeMap<usize, Vec<usize>>,
    ) -> Option<(Found, Vec<usize>)> {
        let crossed: Vec<&(String, String, Vec<MirPlace>, Vec<MirPlace>)> =
            answer.crossed.iter().filter(|(_, _, old, _)| old.len() >= MOVE_ELEMENTS).collect();
        if crossed.is_empty() || answer.roots.iter().any(|root| root.refused.is_some()) {
            return None;
        }
        let map = found(answer, trees);
        let mut covered = Vec::new();
        for edit in self.removed[from].iter().chain(&self.added[to]) {
            let Some(mir) = outcome.report.node_mir.get(edit) else { continue };
            let old_side = outcome.edits[*edit].kind == EditKind::Deleted;
            let places = &mir.places[usize::from(!old_side)];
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
        Some((map, covered))
    }

    /// Gives the covered nodes of one pair the kind of a derived map, or the hint of the
    /// statement of the map when Semilla is not sure.
    fn apply(outcome: &mut StepOutcome, fits: &BTreeMap<usize, Vec<usize>>, (from, to): &(String, String), (map, covered): (Found, Vec<usize>)) {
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
            edits.sort_unstable();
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
