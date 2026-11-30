//! [R104.4-1] [R104.5-1] [R104.6-1] The maps of code of the statements of a step.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::EntryKind;
use semilla_syntax::Workspace;

use super::{Found, MapEntry, RULE_DERIVED, RULE_ENTRY, RULE_INSIDE, RULE_LIMIT, RULE_MAP, found, list, query, set_nodes, sets_text, with_first};
use crate::diffmap::NodeKind;
use crate::transforms::Applied;
use crate::{BodyOracle, MapAnswer, StepInput, StepOutcome};

/// The key of a statement: the inline mark, the body list, and the callee list.
type Key = (bool, String, String);

/// [R104.4-1] [R104.5-1] [R104.6-1] The statements of the step that the map check reads: each
/// statement with a list, and each statement whose check of design 94 does not hold.
pub(crate) fn plan(input: &StepInput, bodies: &impl BodyOracle, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    let statements = crate::transforms::statements(input);
    let open: Vec<Key> = statements
        .into_iter()
        .filter(|key| key.1.contains(',') || key.2.contains(',') || outcome.transforms.failed.contains_key(key))
        .collect();
    let renames = crate::checks::body_renames(&outcome.renames.items, input.before, input.after);
    if open.is_empty() {
        return;
    }
    let paths: Vec<Vec<String>> = open
        .iter()
        .map(|(_, body, callee)| list(body).into_iter().chain(list(callee)).collect())
        .collect();
    let queries: Vec<crate::MapQuery> = paths.iter().map(|all| query(trees, all)).collect();
    let answers = bodies.code_maps(input.step, &renames, &queries);
    let before: BTreeMap<Key, String> = outcome.transforms.failed.clone();
    let mut maps = StatementMaps { input, outcome, before };
    for (at, key) in open.iter().enumerate() {
        let answer = answers.as_ref().and_then(|list| list.get(at));
        maps.statement(key, answer, &paths[at]);
    }
}

/// The outcome that gets the map of each statement, with the failed statements before the
/// check.
struct StatementMaps<'a, 's, 'w> {
    input: &'a StepInput<'s, 'w>,
    outcome: &'a mut StepOutcome,
    before: BTreeMap<Key, String>,
}

impl StatementMaps<'_, '_, '_> {
    fn trees(&self) -> [&Workspace; 2] {
        [self.input.before, self.input.after]
    }

    /// Marks the statement as false with the cause, after the first cause of the check before.
    fn fail(&mut self, key: &Key, cause: String) {
        self.outcome.transforms.failed.insert(key.clone(), with_first(&self.before, key, cause));
    }

    /// The map of one statement with the answer of its check and the paths of its members.
    fn statement(&mut self, key: &Key, answer: Option<&MapAnswer>, members: &[String]) {
        let (inline, body, callee) = key;
        let Some(answer) = answer else {
            self.fail(
                key,
                format!("not checked ({RULE_LIMIT}): the step has no compiled code for the map check"),
            );
            return;
        };
        let map = found(answer, self.trees());
        if let Some(cause) = self.refusal(key, answer, &map) {
            self.fail(key, cause);
            return;
        }
        let nodes = set_nodes(self.input, self.outcome, members, &map);
        let edits = self.covered_edits(&nodes, members);
        if edits.is_empty() {
            self.fail(
                key,
                format!(
                    "the map check explains no changed node of {} ({RULE_MAP})",
                    sets_text(body, callee, *inline)
                ),
            );
            return;
        }
        let left = map.left[0].len() + map.left[1].len();
        self.mark_nodes(key, &map, left, &edits);
        let inside = self.inside_edits(&nodes, &map);
        self.record(key, &map, left, (edits, inside));
    }

    /// The cause of a statement that the answer cannot explain: a refused check, a member with
    /// `#[track_caller]`, or no moved code.
    fn refusal(&self, key: &Key, answer: &MapAnswer, map: &Found) -> Option<String> {
        let (inline, body, callee) = key;
        if let Some(cause) = &map.refused {
            return Some(cause.clone());
        }
        let trees = self.trees();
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
            return Some(format!(
                "not checked ({RULE_LIMIT}): the member `{}` has `#[track_caller]`: the caller location is a value that the call gives",
                member.1
            ));
        }
        (map.moved == 0).then(|| {
            format!(
                "the map check finds no moved code: no element of {} is equal under the maps ({RULE_MAP})",
                sets_text(body, callee, *inline)
            )
        })
    }

    /// The covered nodes of the map, in order. A node of an extract or an inline of design 94
    /// between two members is a part of the map (the map check reads the same code with each
    /// member in at its call): its transformation goes.
    fn covered_edits(&mut self, nodes: &[(usize, bool)], members: &[String]) -> Vec<usize> {
        let transforms = &mut self.outcome.transforms;
        let of_members = |text: &str| list(text).iter().all(|path| members.contains(path));
        let mut edits: Vec<usize> = nodes
            .iter()
            .filter(|(_, covered)| *covered)
            .map(|(edit, _)| *edit)
            .filter(|edit| {
                transforms.nodes.get(edit).is_none_or(|kind| {
                    matches!(kind.kind, EntryKind::Extract | EntryKind::Inline) && kind.rule != RULE_MAP && kind.rule != RULE_DERIVED
                })
            })
            .collect();
        if !edits.is_empty() {
            transforms.applied.retain(|applied| {
                !of_members(&applied.body) || !of_members(&applied.callee) || applied.body.contains(',') || applied.callee.contains(',')
            });
            transforms
                .left
                .retain(|left| !(members.contains(&left.body) && members.contains(&left.callee)));
            transforms.joins.retain(|(a, b)| !edits.contains(a) && !edits.contains(b));
        }
        edits.sort_unstable();
        edits
    }

    /// Gives the covered nodes the kind of the statement and the check of its entry.
    fn mark_nodes(&mut self, key: &Key, map: &Found, left: usize, edits: &[usize]) {
        let (inline, body, callee) = key;
        let transforms = &mut self.outcome.transforms;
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
        for edit in edits {
            transforms.nodes.insert(
                *edit,
                NodeKind {
                    kind,
                    syntax_only: false,
                    rule: RULE_MAP,
                    check: check.clone(),
                    order: None,
                },
            );
            transforms.stated.insert(*edit);
        }
        transforms.joins.extend(edits.iter().skip(1).map(|edit| (*edit, edits[0])));
        transforms.failed.remove(key);
    }

    /// [R104.4-2] The nodes inside the map that it does not cover. A real edit inside the map
    /// stays a real edit: its code differs in the alignment of a root, so Semilla does not
    /// derive it as an added or a removed part.
    fn inside_edits(&mut self, nodes: &[(usize, bool)], map: &Found) -> Vec<usize> {
        let inside: Vec<usize> = nodes.iter().filter(|(_, covered)| !covered).map(|(edit, _)| *edit).collect();
        for edit in &inside {
            self.inside_note(*edit, map);
        }
        inside
    }

    /// The note of one real edit inside the map: the roots whose alignment has its code.
    fn inside_note(&mut self, edit: usize, map: &Found) {
        let Some(mir) = self.outcome.report.node_mir.get(&edit) else { return };
        let roots_of = &map.roots_of;
        let roots: BTreeSet<String> = (0..2)
            .flat_map(|side| mir.places[side].iter().filter_map(move |place| roots_of.get(&(side, place.clone()))))
            .flatten()
            .cloned()
            .collect();
        if roots.is_empty() {
            return;
        }
        let names: Vec<String> = roots.iter().map(|name| format!("`{name}`")).collect();
        self.outcome.transforms.possible.insert(
            edit,
            format!(
                "a real edit inside the map of code ({RULE_INSIDE}): after the check, this code differs in {}",
                names.join(", ")
            ),
        );
    }

    /// Records the transformation and the map entry of the statement.
    fn record(&mut self, key: &Key, map: &Found, left: usize, (edits, inside): (Vec<usize>, Vec<usize>)) {
        let (inline, body, callee) = key;
        let transforms = &mut self.outcome.transforms;
        transforms
            .applied
            .retain(|applied| (applied.inline, &applied.body, &applied.callee) != (*inline, body, callee));
        transforms.applied.push(Applied {
            inline: *inline,
            body: body.clone(),
            callee: callee.clone(),
            edits: edits.clone(),
            explained: map.moved,
            left,
        });
        transforms.maps.push(MapEntry {
            inline: *inline,
            body: body.clone(),
            callee: callee.clone(),
            first: edits[0],
            inside,
            source: String::new(),
        });
    }
}
