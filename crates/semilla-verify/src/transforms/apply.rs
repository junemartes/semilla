//! [R94.1-1] [R94.1-2] [R94.2-1] The nodes of one transformation that holds, with their kind.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use semilla_syntax::{EditKind, Workspace};

use super::{
    Applied, Left, Plan, RULE_CLOSURE, RULE_EARLY_RETURN, RULE_EXTRACT, RULE_GENERIC, RULE_IMPL, RULE_INLINE, RULE_LEFT, RULE_RESULT_PLACE,
    RULE_WRITTEN_PARAMETER, body_of, inside, kind_of, places, word,
};
use crate::diffmap::NodeKind;
use crate::{BodyComparison, BodyStatus, MirPlace, MirTransform, StepOutcome};

/// The state of the application of one transformation to the plan.
pub(super) struct Transform<'a> {
    trees: [&'a Workspace; 2],
    outcome: &'a StepOutcome,
    /// The edits of the nodes of the step.
    nodes: &'a [usize],
    body: &'a BodyComparison,
    found: &'a MirTransform,
    /// The side of the call: old (0) for an extract, new (1) for an inline.
    side: usize,
    /// The place of the call.
    call: &'a MirPlace,
    /// The region: the nodes that own the call.
    region: Vec<usize>,
    /// The node of the callee: an added (an extract) or a removed (an inline) item.
    callee_node: Option<usize>,
}

impl<'a> Transform<'a> {
    /// The transformation of a body, or `None` if it has no call or no node owns its call.
    pub(super) fn new(
        trees: [&'a Workspace; 2],
        outcome: &'a StepOutcome,
        nodes: &'a [usize],
        body: &'a BodyComparison,
        found: &'a MirTransform,
    ) -> Option<Self> {
        let side = usize::from(!found.inline);
        let call = found.call.as_ref()?;
        let mut transform = Transform {
            trees,
            outcome,
            nodes,
            body,
            found,
            side,
            call,
            region: Vec::new(),
            callee_node: None,
        };
        transform.region = nodes
            .iter()
            .copied()
            .filter(|edit| transform.in_body(*edit) && outcome.report.node_mir.get(edit).is_some_and(|mir| mir.places[side].contains(call)))
            .collect();
        if transform.region.is_empty() {
            return None;
        }
        let wanted = if found.inline { EditKind::ItemRemoved } else { EditKind::ItemAdded };
        transform.callee_node = nodes.iter().copied().find(|edit| {
            let edit = &outcome.edits[*edit];
            let anchor = if found.inline { &edit.before } else { &edit.after };
            edit.kind == wanted && anchor.as_ref().is_some_and(|anchor| anchor.item == found.callee)
        });
        Some(transform)
    }

    /// True if a node owns an element of the body.
    fn in_body(&self, edit: usize) -> bool {
        self.outcome
            .report
            .node_mir
            .get(&edit)
            .is_some_and(|mir| mir.bodies.contains(&self.body.name))
    }

    /// The element places of a node on one side.
    fn owned(&self, edit: usize, at: usize) -> BTreeSet<MirPlace> {
        self.outcome.report.node_mir.get(&edit).map_or_default(|mir| mir.places[at].clone())
    }

    /// [R94.1-2] The code that the check does not explain: the elements of the callee that
    /// differ, and the elements of the nodes of the call that differ. `after` gives the places
    /// that differ after the check, on each side.
    fn left(&self, after: &[BTreeSet<MirPlace>; 2]) -> [Vec<MirPlace>; 2] {
        let (found, side) = (self.found, self.side);
        let callee_body = body_of(self.outcome, &found.callee);
        // Each element that differs after the check is code left of the transformation (an element
        // of the callee, or an element that no other node of the body owns), or the edit of an
        // other node of the body that owns it (that node keeps its kind and its entry). So no
        // element that differs is lost, and none is in two entries.
        let others: [BTreeSet<MirPlace>; 2] = [0, 1].map(|at| {
            self.nodes
                .iter()
                .filter(|edit| self.in_body(**edit) && !self.region.contains(edit) && Some(**edit) != self.callee_node)
                .flat_map(|edit| self.owned(*edit, at))
                .collect()
        });
        let mut left: [Vec<MirPlace>; 2] = [Vec::new(), Vec::new()];
        for at in [side, 1 - side] {
            for place in &after[at] {
                let of_callee = at == side && (found.callee_at.contains(place) || inside(place, callee_body));
                if (of_callee || !others[at].contains(place)) && !left[at].contains(place) {
                    left[at].push(place.clone());
                }
            }
        }
        left
    }

    /// [R95.3-1] [R95.4-1] [R95.5-1] [R95.5-2] [R95.6-1] The most specific rule of design 95 that
    /// the check used is the rule of the entry.
    fn rule(&self) -> &'static str {
        let found = self.found;
        found
            .via
            .first()
            .and_then(|(rule, _)| {
                [
                    RULE_GENERIC,
                    RULE_IMPL,
                    RULE_EARLY_RETURN,
                    RULE_WRITTEN_PARAMETER,
                    RULE_RESULT_PLACE,
                    RULE_CLOSURE,
                ]
                .into_iter()
                .find(|known| known == rule)
            })
            .unwrap_or(if found.inline { RULE_INLINE } else { RULE_EXTRACT })
    }

    /// The text of the check of the entry: each rule of design 95 adds its text.
    fn check(&self, left: &[Vec<MirPlace>; 2], api: &str) -> String {
        let found = self.found;
        let via: String = found.via.iter().fold(String::new(), |mut out, (rule, text)| {
            let _ = write!(out, "; {text} ({rule})");
            out
        });
        if left[0].is_empty() && left[1].is_empty() {
            format!(
                "the MIR of `{}` put in at the call is the MIR of the {} code ({} element place(s) explained){via}{api}",
                found.callee,
                if found.inline { "new" } else { "old" },
                found.explained
            )
        } else {
            format!(
                "the MIR of `{}` put in at the call explains {} element place(s); {} element place(s) differ: a real edit of its own ({RULE_LEFT}){via}{api}",
                found.callee,
                found.explained,
                left[0].len() + left[1].len()
            )
        }
    }

    /// The node kind of the entry with a check text.
    fn node(&self, rule: &'static str, check: String) -> NodeKind {
        NodeKind {
            kind: kind_of(self.found.inline),
            syntax_only: false,
            rule,
            check,
            order: None,
        }
    }

    /// The other nodes of the body whose elements the check explains are a part of the region.
    fn open_nodes(&self, out: &mut Plan, explained: &[BTreeSet<MirPlace>; 2], rule: &'static str, edits: &mut Vec<usize>) {
        let found = self.found;
        let open: Vec<usize> = self
            .nodes
            .iter()
            .copied()
            .filter(|edit| self.in_body(*edit) && !self.region.contains(edit) && !out.nodes.contains_key(edit))
            .collect();
        for edit in open {
            let sides = [self.owned(edit, 0), self.owned(edit, 1)];
            if sides.iter().all(BTreeSet::is_empty) {
                continue;
            }
            let covered = (0..2).all(|at| sides[at].iter().all(|place| explained[at].contains(place)));
            if covered {
                out.nodes.insert(
                    edit,
                    self.node(rule, format!("a part of the {} of `{}` ({rule})", word(found.inline), found.callee)),
                );
                out.joins.push((edit, self.region[0]));
                edits.push(edit);
            }
        }
    }

    /// [R95.6-1] The nodes of a closure body (a closure has no item): each node whose elements
    /// are elements of the closure body, with no element that the check does not explain.
    fn closure_nodes(&self, out: &Plan, explained: &[BTreeSet<MirPlace>; 2], left: &[Vec<MirPlace>; 2]) -> Vec<usize> {
        let (outcome, found, body, side) = (self.outcome, self.found, self.body, self.side);
        // A node of the item with no element (its body, the closure, is on one side only) is a
        // node of the closure when the item has one such closure.
        let prefix = format!("{}::{{closure#", body.name);
        let lone = outcome
            .bodies
            .iter()
            .filter(|other| other.name.starts_with(&prefix) && matches!(other.status, BodyStatus::BeforeOnly | BodyStatus::AfterOnly))
            .count()
            == 1;
        let item_of = |edit: &usize| {
            outcome.edits[*edit]
                .after
                .as_ref()
                .or(outcome.edits[*edit].before.as_ref())
                .map(|anchor| anchor.item.clone())
        };
        self.nodes
            .iter()
            .copied()
            .filter(|edit| !out.nodes.contains_key(edit) && !self.region.contains(edit))
            .filter(|edit| {
                outcome.report.node_mir.get(edit).is_some_and(|mir| {
                    let elements = mir.bodies.contains(&found.callee)
                        && mir.bodies.iter().all(|name| *name == found.callee || *name == body.name)
                        && (0..2).all(|at| {
                            mir.places[at]
                                .iter()
                                .all(|place| explained[at].contains(place) || (at == side && found.callee_at.contains(place)))
                        })
                        && !left.iter().flatten().any(|place| mir.places.iter().any(|list| list.contains(place)));
                    let empty =
                        lone && mir.one_side && mir.places.iter().all(BTreeSet::is_empty) && item_of(edit).as_deref() == Some(body.name.as_str());
                    elements || empty
                })
            })
            .collect()
    }

    /// Gives the nodes of the transformation their kind, and records the entry of the code left
    /// and the applied transformation.
    pub(super) fn run(&self, diff: &crate::MirDiff, out: &mut Plan) {
        let (found, side, body) = (self.found, self.side, self.body);
        let region = &self.region;
        // The places that the check explains, on each side.
        let before = [places(&diff.old), places(&diff.new)];
        let after = [places(&found.left[0]), places(&found.left[1])];
        let mut explained: [BTreeSet<MirPlace>; 2] = [
            before[0].difference(&after[0]).cloned().collect(),
            before[1].difference(&after[1]).cloned().collect(),
        ];
        explained[side].insert(self.call.clone());
        let left = self.left(&after);
        let rule = self.rule();
        let public = self.callee_node.is_some() && self.trees[side].items.get(&found.callee).is_some_and(|item| item.vis.starts_with("pub"));
        let api = if public {
            "; the callee is public: a different crate can call it"
        } else {
            ""
        };
        let check = self.check(&left, api);
        let mut edits = Vec::new();
        for edit in region {
            out.nodes.insert(*edit, self.node(rule, check.clone()));
            edits.push(*edit);
        }
        self.open_nodes(out, &explained, rule, &mut edits);
        if self.callee_node.is_none() && found.callee.contains("{closure#") {
            for edit in self.closure_nodes(out, &explained, &left) {
                out.nodes.insert(edit, self.node(rule, check.clone()));
                out.joins.push((edit, region[0]));
                edits.push(edit);
            }
        }
        if let Some(edit) = self.callee_node {
            let what = if found.inline { "the removed callee" } else { "the new callee" };
            out.nodes.insert(
                edit,
                self.node(rule, format!("{what} of the {} in `{}`{api}", word(found.inline), body.name)),
            );
            out.joins.push((edit, region[0]));
            edits.push(edit);
        }
        for edit in region.iter().skip(1) {
            out.joins.push((*edit, region[0]));
        }
        if !left[0].is_empty() || !left[1].is_empty() {
            out.left.push(Left {
                inline: found.inline,
                body: body.name.clone(),
                callee: found.callee.clone(),
                places: left.clone(),
                node: region[0],
                fact: String::new(),
            });
        }
        out.applied.push(Applied {
            inline: found.inline,
            body: body.name.clone(),
            callee: found.callee.clone(),
            edits,
            explained: found.explained,
            left: left[0].len() + left[1].len(),
        });
    }
}
