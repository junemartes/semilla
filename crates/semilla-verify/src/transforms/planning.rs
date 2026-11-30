//! [R94.1-1] The plan of the extracts and the inlines of a step, one changed body at a time.

use std::collections::BTreeSet;

use semilla_syntax::Workspace;

use super::apply::Transform;
use super::{Plan, RULE_REFUSED, RULE_TIE, differ_text, statements, template, track_caller, word};
use crate::{BodyComparison, BodyStatus, MirTransform, StepInput, StepOutcome};

/// The state of the plan of the transformations of a step.
pub(super) struct Planner<'a> {
    trees: [&'a Workspace; 2],
    outcome: &'a StepOutcome,
    /// [R94.6-1] The statements of the agent: `(inline, body, callee)`.
    anchors: Vec<(bool, String, String)>,
    /// The edits of the nodes of the step.
    pub(super) nodes: Vec<usize>,
    pub(super) out: Plan,
}

impl<'a> Planner<'a> {
    pub(super) fn new(input: &StepInput<'_, 'a>, outcome: &'a StepOutcome) -> Self {
        let trees = [input.before, input.after];
        let out = Plan::default();
        let anchors = statements(input);
        let nodes: Vec<usize> = (0..outcome.edits.len())
            .filter(|index| crate::astmap::is_node(&outcome.edits[*index]))
            .collect();
        Planner {
            trees,
            outcome,
            anchors,
            nodes,
            out,
        }
    }

    /// The plan of each changed body with candidates of a transformation, then the statements
    /// with no such body.
    pub(super) fn run(&mut self) {
        let outcome = self.outcome;
        for body in &outcome.bodies {
            let (BodyStatus::Different { .. }, Some(diff)) = (&body.status, &body.elements) else {
                continue;
            };
            if diff.transforms.is_empty() {
                continue;
            }
            self.body(body, diff);
        }
        self.fail_unknown();
    }

    /// The transformations of one changed body.
    fn body(&mut self, body: &BodyComparison, diff: &crate::MirDiff) {
        // [R94.5-1] The rules that only the syntax tree knows.
        let mut candidates: Vec<MirTransform> = diff.transforms.clone();
        self.refuse_track_caller(body, &mut candidates);
        let anchored: Vec<&MirTransform> = candidates
            .iter()
            .filter(|found| self.anchors.contains(&(found.inline, body.name.clone(), found.callee.clone())))
            .collect();
        self.fail_anchors(body, &anchored);
        let mut chosen: Vec<&MirTransform> = if anchored.is_empty() {
            candidates.iter().filter(|found| found.holds && !found.tie).collect()
        } else {
            anchored.into_iter().filter(|found| found.holds).collect()
        };
        self.drop_twice(body, &mut chosen);
        self.note_tie(body, &candidates);
        self.apply_chosen(body, diff, chosen);
        self.note_refused(body, &candidates);
    }

    /// True if a statement of the agent names the body.
    fn stated_body(&self, body: &BodyComparison) -> bool {
        self.anchors.iter().any(|(_, name, _)| *name == body.name)
    }

    /// [R94.5-1] A candidate whose callee or body has `#[track_caller]` does not hold.
    fn refuse_track_caller(&self, body: &BodyComparison, candidates: &mut [MirTransform]) {
        let trees = self.trees;
        for found in candidates.iter_mut().filter(|found| found.refused.is_none()) {
            let side = usize::from(!found.inline);
            let cause = if track_caller(trees[side], &found.callee) {
                Some(format!(
                    "the callee `{}` has `#[track_caller]`: the caller location is a value that the call gives and the code in place does not",
                    found.callee
                ))
            } else if track_caller(trees[side], &body.name) || track_caller(trees[1 - side], &body.name) {
                Some(format!(
                    "the body `{}` has `#[track_caller]`: the caller location of the code in the callee is not the caller location of the code in place",
                    body.name
                ))
            } else {
                None
            };
            if let Some(cause) = cause {
                found.refused = Some(cause);
                found.holds = false;
            }
        }
    }

    /// [R94.6-1] A statement anchors its candidate: Semilla checks the pair that it names and
    /// looks for no other candidate of the body.
    fn fail_anchors(&mut self, body: &BodyComparison, anchored: &[&MirTransform]) {
        let trees = self.trees;
        for anchor in self.anchors.iter().filter(|(_, name, _)| *name == body.name) {
            let named: Vec<&&MirTransform> = anchored
                .iter()
                .filter(|found| (found.inline, &found.callee) == (anchor.0, &anchor.2))
                .collect();
            if !named.iter().any(|found| found.holds) {
                let cause = match named.first() {
                    Some(found) => match &found.refused {
                        Some(cause) => format!("the callee cannot go in at the call: {cause} ({RULE_REFUSED})"),
                        None => format!(
                            "the MIR of `{}` put in at the call explains {} element(s); {} of {} element place(s) of the callee are equal, and the check needs at least one explained element, half of the callee, and a partner of each element of the callee that differs{}",
                            found.callee,
                            found.explained,
                            found.callee_equal,
                            found.callee_places,
                            differ_text(trees, found)
                        ),
                    },
                    None => format!(
                        "no call of `{}` in the {} body of `{}` is new code of the step",
                        anchor.2,
                        if anchor.0 { "old" } else { "new" },
                        body.name
                    ),
                };
                self.out.failed.insert(anchor.clone(), cause);
            }
        }
    }

    /// Two calls of the callee of a statement that tie for one region: the statement does not
    /// decide which call it is.
    fn drop_twice(&mut self, body: &BodyComparison, chosen: &mut Vec<&MirTransform>) {
        let twice: Vec<(bool, String)> = chosen
            .iter()
            .filter(|found| {
                found.tie
                    && chosen
                        .iter()
                        .filter(|other| other.tie && (other.inline, &other.callee) == (found.inline, &found.callee))
                        .count()
                        > 1
            })
            .map(|found| (found.inline, found.callee.clone()))
            .collect();
        for (inline, callee) in &twice {
            self.out.failed.insert(
                (*inline, body.name.clone(), callee.clone()),
                format!("two calls of `{callee}` fit one region ({RULE_TIE}): the statement does not decide which call it names"),
            );
        }
        chosen.retain(|found| !twice.contains(&(found.inline, found.callee.clone())));
    }

    /// [R94.1-3] A tie of the candidates of one region: no pair, and a template of each.
    fn note_tie(&mut self, body: &BodyComparison, candidates: &[MirTransform]) {
        let stated = self.stated_body(body);
        let tied: Vec<&MirTransform> = candidates.iter().filter(|found| found.holds && found.tie && !stated).collect();
        if tied.len() > 1 {
            let pairs: Vec<String> = tied.iter().map(|found| format!("`{}` → `{}`", body.name, found.callee)).collect();
            self.out.notes.push(format!("{} show(s) as real edits: a tie of {} candidates of an {} for one region of `{}` ({RULE_TIE}); no statement decides it, and Semilla does not use the order", pairs.join(", "), tied.len(), word(tied[0].inline), body.name));
            for found in &tied {
                self.out.templates.push(template(found.inline, &body.name, &found.callee));
            }
        }
    }

    /// Applies each chosen transformation.
    fn apply_chosen(&mut self, body: &BodyComparison, diff: &crate::MirDiff, chosen: Vec<&MirTransform>) {
        for found in chosen {
            // [R106.1-1] The nodes of a transformation that a statement names are nodes of the
            // statement (phase 1 of design 106).
            let stated = self.anchors.contains(&(found.inline, body.name.clone(), found.callee.clone()));
            let known: BTreeSet<usize> = self.out.nodes.keys().copied().collect();
            if let Some(transform) = Transform::new(self.trees, self.outcome, &self.nodes, body, found) {
                transform.run(diff, &mut self.out);
            }
            if stated {
                let new: Vec<usize> = self.out.nodes.keys().copied().filter(|edit| !known.contains(edit)).collect();
                self.out.stated.extend(new);
            }
        }
    }

    /// [R94.5-1] A candidate of an added or a removed callee that the check cannot put in at
    /// its call: the note gives the cause.
    fn note_refused(&mut self, body: &BodyComparison, candidates: &[MirTransform]) {
        let trees = self.trees;
        for found in candidates.iter().filter(|found| found.refused.is_some()) {
            let side = usize::from(!found.inline);
            let one_side = !trees[1 - side].items.contains_key(&found.callee) && trees[side].items.contains_key(&found.callee);
            if one_side && !self.stated_body(body) {
                let note = format!(
                    "`{}` → `{}` is no {}: the callee cannot go in at the call: {} ({RULE_REFUSED})",
                    body.name,
                    found.callee,
                    word(found.inline),
                    found.refused.clone().unwrap_or_default()
                );
                if !self.out.notes.contains(&note) {
                    self.out.notes.push(note);
                }
            }
        }
    }

    /// [R94.6-1] A statement with no applied transformation and no cause yet: the step has no
    /// body that the check can read for it.
    fn fail_unknown(&mut self) {
        for anchor in &self.anchors {
            let known = self
                .out
                .applied
                .iter()
                .any(|applied| (applied.inline, &applied.body, &applied.callee) == (anchor.0, &anchor.1, &anchor.2));
            if !known && !self.out.failed.contains_key(anchor) {
                self.out.failed.insert(
                    anchor.clone(),
                    format!(
                        "the step has no changed body `{}` with a call of `{}` that the check can read",
                        anchor.1, anchor.2
                    ),
                );
            }
        }
    }
}
