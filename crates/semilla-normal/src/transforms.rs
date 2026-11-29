//! The checks of design 94 of each changed body pair: an extract, an inline, and a new order.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::{BodyComparison, BodyStatus, Side, called_paths, elements, one_body, one_text, resolve_target, transform};

/// The index of the skeletons of the callee paths of one side.
type Index = OnceCell<BTreeMap<String, Vec<String>>>;

/// [R94.1-1] [R94.2-1] [R94.4-2] The checks of design 94 of each changed body pair with element
/// data (the source bodies of one name, R61.14-1, get no check): an extract (a call of the new
/// body to a callee that the step adds or that does not change), an inline (the reverse), and a
/// new order of the same parts. [R95.3-1] [R95.4-1] A call of a generic callee or of a trait
/// method that rustc resolves to an impl method of the workspace is a candidate too.
pub(crate) fn transforms(before: &Side, after: &Side, results: &mut [BodyComparison]) {
    let equal: BTreeSet<String> = results
        .iter()
        .filter(|result| result.place.is_none() && matches!(result.status, BodyStatus::Equal { .. }))
        .map(|result| result.name.clone())
        .collect();
    let indexes = [OnceCell::new(), OnceCell::new()];
    for result in results.iter_mut() {
        if result.place.is_some() || !matches!(result.status, BodyStatus::Different { .. }) {
            continue;
        }
        let Some(diff) = result.elements.as_mut() else { continue };
        if diff.old.is_empty() && diff.new.is_empty() {
            continue;
        }
        let name = result.name.clone();
        let (Some(old), Some(new)) = (one_body(before, &name), one_body(after, &name)) else {
            continue;
        };
        // [R95.2-1] The effect summary of each call of the two versions.
        let facts = [
            old.2.and_then(|form| form.as_deref()).and_then(transform::call_facts),
            new.2.and_then(|form| form.as_deref()).and_then(transform::call_facts),
        ];
        let (old, new) = ((old.0, old.1), (new.0, new.1));
        let pair = Pair {
            trees: [before, after],
            indexes: &indexes,
            equal: &equal,
            name: &name,
            sides: [
                transform::Side {
                    name: &name,
                    text: old.0,
                    record: old.1,
                },
                transform::Side {
                    name: &name,
                    text: new.0,
                    record: new.1,
                },
            ],
            facts: &facts,
        };
        let mut found = pair.candidates([old.0, new.0], diff);
        transform::mark_ties(&mut found);
        found.truncate(transform::MOST_CANDIDATES);
        align_again(diff, old, new, &found);
        diff.transforms = found;
        diff.reorder = transform::permutation_with(old, new, [facts[0].as_ref(), facts[1].as_ref()], Some(diff));
    }
}

/// [R100.3-1] The elements that the check of a transformation explains leave the rest of their
/// region (design 100): the alignment pairs the rest of the region again without them, so the
/// code that the transformation leaves pairs only with code that no check explains. The other
/// side of a check has the region, the side of the call has the call.
fn align_again(
    diff: &mut elements::ElementDiff,
    old: (&str, &elements::RecordElements),
    new: (&str, &elements::RecordElements),
    found: &[transform::Transform],
) {
    let mut explained: [BTreeSet<elements::Place>; 2] = [BTreeSet::new(), BTreeSet::new()];
    // Only a check that holds: a candidate that does not hold can be a call of an other
    // callee that the step keeps.
    for candidate in found.iter().filter(|candidate| candidate.holds && !candidate.tie) {
        let (at, other) = if candidate.kind == transform::Kind::Extract { (1, 0) } else { (0, 1) };
        explained[other].extend(candidate.region.iter().cloned());
        explained[at].extend(candidate.call.iter().cloned());
    }
    let one_table = diff.graph_tables.len() <= 1
        && diff
            .table
            .as_ref()
            .is_some_and(|table| table.texts[0] == old.0 && table.texts[1] == new.0);
    if one_table
        && explained.iter().any(|set| !set.is_empty())
        && let Some(again) = elements::diff_explained(old, new, [&explained[0], &explained[1]])
    {
        diff.changed = again.changed;
        diff.table = again.table;
        diff.graph_tables = again.graph_tables;
    }
}

/// One changed body pair with the data of the candidate checks: the two trees, their indexes,
/// the names of the equal bodies, and the effect summary of each call of the two versions.
struct Pair<'a> {
    trees: [&'a Side; 2],
    indexes: &'a [Index; 2],
    equal: &'a BTreeSet<String>,
    name: &'a str,
    sides: [transform::Side<'a>; 2],
    facts: &'a [Option<transform::CallFacts>; 2],
}

impl Pair<'_> {
    /// The candidate checks: an extract from the calls of the new text, then an inline from the
    /// calls of the old text.
    fn candidates(&self, texts: [&str; 2], diff: &elements::ElementDiff) -> Vec<transform::Transform> {
        let mut found: Vec<transform::Transform> = Vec::new();
        for (text, kind) in [(texts[1], transform::Kind::Extract), (texts[0], transform::Kind::Inline)] {
            self.callee_checks(text, kind, diff, &mut found);
            self.closure_checks(text, kind, diff, &mut found);
        }
        found
    }

    /// The checks of the calls of a text to a callee of the workspace.
    fn callee_checks(&self, text: &str, kind: transform::Kind, diff: &elements::ElementDiff, found: &mut Vec<transform::Transform>) {
        let (at, other) = if kind == transform::Kind::Extract { (1, 0) } else { (0, 1) };
        for path in called_paths(text) {
            let Some(target) = resolve_target(self.trees[at], &self.indexes[at], path) else {
                continue;
            };
            // An extract: a callee that the step adds, or that does not change; an inline: a
            // callee that the step removes, or that does not change.
            let one_side = !self.trees[other].names.contains_key(&target.name);
            if target.name == self.name || !(one_side || self.equal.contains(&target.name)) {
                continue;
            }
            if let Some((text, record)) = one_text(self.trees[at], &target.name) {
                found.extend(transform::check_target(
                    [&self.sides[0], &self.sides[1]],
                    &transform::Side {
                        name: &target.name,
                        text,
                        record,
                    },
                    &target,
                    kind,
                    diff,
                    self.facts[at].as_ref(),
                ));
            }
        }
    }

    /// [R95.6-1] A closure that the body makes and calls: an extract into a closure that the
    /// step adds, or an inline of a closure that the step removes.
    fn closure_checks(&self, text: &str, kind: transform::Kind, diff: &elements::ElementDiff, found: &mut Vec<transform::Transform>) {
        let (at, other) = if kind == transform::Kind::Extract { (1, 0) } else { (0, 1) };
        for closure in transform::closure_bodies(text) {
            if self.trees[other].names.contains_key(&closure) && !self.equal.contains(&closure) {
                continue;
            }
            if let Some((text, record)) = one_text(self.trees[at], &closure) {
                let target = transform::Target {
                    path: closure.clone(),
                    name: closure.clone(),
                    args: Vec::new(),
                    closure: true,
                };
                found.extend(transform::check_target(
                    [&self.sides[0], &self.sides[1]],
                    &transform::Side {
                        name: &closure,
                        text,
                        record,
                    },
                    &target,
                    kind,
                    diff,
                    self.facts[at].as_ref(),
                ));
            }
        }
    }
}
