//! The map check of a step (R106.23-1): the compiled diff must match the map of pass A.
//!
//! The check reads the classes of the compiled differences, the entries, the compared bodies,
//! and the pairs of items. It has four parts:
//!
//! 1. outside the map the compiled code is equal: a difference that is not direct, not
//!    indirect, and has no cause in the source has no place in the map;
//! 2. inside the map the compiled diff agrees with the entry: an entry "syntax only" has no
//!    compiled difference;
//! 3. the pairing agrees: the old body of a pair does not fit an added body better than its
//!    partner;
//! 4. one answer for one place: no two entries give two compare results for one body.
//!
//! A mismatch is an alarm with its class. It rejects nothing, and the check changes no entry,
//! no owner, no compare result, and no line of the remaining diff.

use std::collections::BTreeMap;

use semilla_core::Fact;
use semilla_core::causes::{CauseClass, CompiledDifference, Mismatch, MismatchClass};

use crate::flow::{FlowGraph, FlowSide};
use crate::{BodyComparison, BodyStatus};

/// The name of the phase in the timing of a step.
pub(crate) const PHASE: &str = "the map check (design 106.23)";

/// The least count of points of a graph that the pairing part compares: a graph of an entry and
/// a return fits nearly each other body.
const PAIR_POINTS: usize = 3;

/// The control flow of one compiled body.
struct Flow<'a>(&'a FlowGraph);

impl Flow<'_> {
    /// True if the two graphs have the same points (kind, text, callees) and the same arrows.
    fn same(&self, other: &FlowGraph) -> bool {
        let graph = self.0;
        graph.points.len() >= PAIR_POINTS
            && graph.arrows == other.arrows
            && graph.points.len() == other.points.len()
            && graph
                .points
                .iter()
                .zip(&other.points)
                .all(|(one, two)| one.kind == two.kind && one.text == two.text && one.calls == two.calls)
    }

    /// True if a point of the graph calls the body: the text or a callee has its last name.
    fn calls(&self, body: &str) -> bool {
        let name = body.rsplit("::").next().unwrap_or(body);
        self.0
            .points
            .iter()
            .any(|point| point.text.contains(name) || point.calls.iter().any(|callee| callee.contains(name)))
    }
}

/// The data of the step that the check reads.
struct MapCheck<'a> {
    facts: &'a [Fact],
    bodies: &'a [BodyComparison],
    index: crate::checks::BodyIndex,
}

impl MapCheck<'_> {
    fn body(&self, name: &str) -> Option<&BodyComparison> {
        self.bodies.iter().find(|body| body.name == name)
    }

    /// The entries "syntax only" at the item of a body.
    fn syntax_only(&self, body: &BodyComparison) -> Vec<String> {
        let item = self.index.item_of(body);
        self.facts
            .iter()
            .filter(|fact| fact.syntax_only)
            .filter(|fact| {
                fact.at.as_ref().is_some_and(|at| {
                    crate::causes::within(&body.name, &at.item) || item.as_deref().is_some_and(|item| crate::causes::within(item, &at.item))
                })
            })
            .map(|fact| fact.id.clone())
            .collect()
    }

    /// Parts 1 and 2 for one compiled difference: a difference with no class, or a direct
    /// difference whose entries are each "syntax only".
    fn placed(&self, difference: &CompiledDifference) -> Option<Mismatch> {
        let only_syntax = self
            .facts
            .iter()
            .filter(|fact| difference.causes.contains(&fact.id))
            .all(|fact| fact.syntax_only);
        let edit = match difference.class {
            CauseClass::Unknown => false,
            CauseClass::Direct if only_syntax => true,
            _ => return None,
        };
        let body = self.body(&difference.body)?;
        let at = format!("`{}` ({})", difference.body, difference.place);
        let entries = if difference.causes.is_empty() {
            self.syntax_only(body)
        } else {
            difference.causes.clone()
        };
        if !entries.is_empty() {
            return Some(Mismatch {
                part: 2,
                class: MismatchClass::WrongKind,
                text: format!(
                    "the compiled code of {at} changes, and the map gives it only the entry {} \"syntax only\" (a changed macro call, or a macro that reads the place of its call)",
                    entries.join(", ")
                ),
            });
        }
        let place = if edit {
            "an edit of the step is in the body, and no entry of the map lists the body"
        } else {
            "the map has no entry there"
        };
        Some(Mismatch {
            part: 1,
            class: MismatchClass::Defect,
            text: format!("the compiled code differs at {at}, and {place}"),
        })
    }

    /// Part 3: a pair of bodies (the same path, or a pair of items) whose old body has the
    /// control flow of an added body and not the one of its partner. Semilla keeps the pair.
    fn pairing(&self, body: &BodyComparison, old: &str) -> Option<Mismatch> {
        let graphs = body.graphs.first()?;
        let (FlowSide::Graph(before), FlowSide::Graph(partner)) = (&graphs.old, &graphs.new) else {
            return None;
        };
        let flow = Flow(before);
        if flow.same(partner) {
            return None;
        }
        // A partner that calls the added body is an extract or a delegation, not a wrong partner.
        let other = self
            .bodies
            .iter()
            .filter(|body| matches!(body.status, BodyStatus::AfterOnly))
            .filter(|other| !Flow(partner).calls(&other.name))
            .find(|body| {
                body.graphs
                    .first()
                    .is_some_and(|pair| matches!(&pair.new, FlowSide::Graph(graph) if flow.same(graph)))
            })?;
        let new = &body.name;
        Some(Mismatch {
            part: 3,
            class: MismatchClass::WrongPartner,
            text: format!(
                "the pair `{old}` → `{new}`: the control flow of the compiled code of the old body is equal to the one of the added body `{}`, not to the one of its partner (the two candidates: `{new}`, `{}`); Semilla keeps the pair",
                other.name, other.name
            ),
        })
    }

    /// Part 4: a body that one entry gives as equal compiled code and a second entry gives as a
    /// change, or an entry with the result "code equal" that lists a body whose code differs.
    fn answers(&self) -> Vec<Mismatch> {
        let changed = |name: &String| self.body(name).is_some_and(|body| !matches!(body.status, BodyStatus::Equal { .. }));
        let two = self.facts.iter().flat_map(|fact| {
            fact.equal_sites.iter().filter_map(move |name| {
                let other = self.facts.iter().find(|other| other.affected.contains(name))?;
                Some(format!(
                    "{} gives equal compiled code for `{name}`, and {} gives a change of its compiled code",
                    fact.id, other.id
                ))
            })
        });
        let equal = self
            .facts
            .iter()
            .filter(|fact| fact.compare == semilla_core::Compare::CodeEqual)
            .flat_map(|fact| {
                fact.affected
                    .iter()
                    .filter(|name| changed(name))
                    .map(move |name| format!("{} has the result \"code equal\", and the compiled code of `{name}` differs", fact.id))
            });
        two.chain(equal)
            .map(|text| Mismatch {
                part: 4,
                class: MismatchClass::Defect,
                text: format!("two answers for one place: {text}"),
            })
            .collect()
    }
}

/// The old path of a body: the old item of a pair whose new item is the body, else the path of
/// the body.
fn old_name<'a>(renames: &'a BTreeMap<String, String>, name: &'a str) -> &'a str {
    renames.iter().find(|(_, new)| new.as_str() == name).map_or(name, |(old, _)| old.as_str())
}

/// [R106.23-1] The map check of the step, after the classes of the compiled differences. A step
/// with no compiled code has no check.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(compiled) = outcome.report.compiled.as_ref() else { return };
    let renames: &BTreeMap<String, String> = &outcome.renames.items;
    let mismatches: Vec<Mismatch> = {
        let check = MapCheck {
            facts: &outcome.report.facts,
            bodies: &outcome.bodies,
            index: crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before),
        };
        compiled
            .differences
            .iter()
            .filter_map(|difference| check.placed(difference))
            .chain(
                outcome
                    .bodies
                    .iter()
                    .filter(|body| matches!(body.status, BodyStatus::Different { .. }))
                    .filter_map(|body| check.pairing(body, old_name(renames, &body.name))),
            )
            .chain(check.answers())
            .collect()
    };
    if let Some(compiled) = outcome.report.compiled.as_mut() {
        compiled.mismatches = mismatches;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::FlowPoint;

    fn graph(texts: &[&str]) -> FlowGraph {
        FlowGraph {
            points: texts
                .iter()
                .map(|text| FlowPoint {
                    kind: "call".into(),
                    text: (*text).into(),
                    mark: None,
                    tokens: None,
                    call: None,
                    calls: Vec::new(),
                    value: None,
                })
                .collect(),
            arrows: vec![(0, 1, String::new()), (1, 2, String::new())],
            ..FlowGraph::default()
        }
    }

    fn body(name: &str, status: BodyStatus) -> BodyComparison {
        BodyComparison {
            calls: Vec::new(),
            name: name.into(),
            span: Some(("src/lib.rs".into(), 1)),
            status,
            config: Vec::new(),
            differs_in: Vec::new(),
            equal_in: Vec::new(),
            stopped: Vec::new(),
            range: None,
            places: Vec::new(),
            names: Vec::new(),
            elements: None,
            graphs: Vec::new(),
        }
    }

    fn fact(id: &str, compare: semilla_core::Compare, affected: &[&str], equal: &[&str]) -> Fact {
        Fact {
            id: id.into(),
            compare,
            affected: affected.iter().map(|name| (*name).to_string()).collect(),
            equal_sites: equal.iter().map(|name| (*name).to_string()).collect(),
            ..Fact::default()
        }
    }

    #[test]
    fn one_place_has_one_answer_and_a_difference_with_no_class_has_no_entry() {
        let bodies = vec![
            body("shop::f", BodyStatus::Different { cfg_changed: false }),
            body(
                "shop::g",
                BodyStatus::Equal {
                    level: "n0".into(),
                    proof: Vec::new(),
                },
            ),
        ];
        let workspace = semilla_syntax::Workspace::default();
        let facts = vec![
            fact("f1", semilla_core::Compare::CodeEqual, &["shop::f"], &[]),
            fact("f2", semilla_core::Compare::CodeDifferent, &["shop::h"], &["shop::h"]),
        ];
        let check = MapCheck {
            facts: &facts,
            bodies: &bodies,
            index: crate::checks::BodyIndex::new(&bodies, &workspace, &workspace),
        };
        let texts: Vec<String> = check.answers().into_iter().map(|mismatch| mismatch.text).collect();
        assert_eq!(
            texts,
            [
                "two answers for one place: f2 gives equal compiled code for `shop::h`, and f2 gives a change of its compiled code",
                "two answers for one place: f1 has the result \"code equal\", and the compiled code of `shop::f` differs",
            ]
        );
        let unknown = CompiledDifference {
            body: "shop::f".into(),
            place: "src/lib.rs:1".into(),
            class: CauseClass::Unknown,
            ..CompiledDifference::default()
        };
        let found = check.placed(&unknown).map(|mismatch| (mismatch.part, mismatch.class));
        assert_eq!(found, Some((1, MismatchClass::Defect)));
        // Negative: an equal body has one answer, and an indirect difference is no mismatch.
        let equal = [fact("f3", semilla_core::Compare::CodeEqual, &[], &["shop::g"])];
        let one = MapCheck {
            facts: &equal,
            bodies: &bodies,
            index: crate::checks::BodyIndex::new(&bodies, &workspace, &workspace),
        };
        assert_eq!(one.answers(), Vec::new());
        let indirect = CompiledDifference {
            class: CauseClass::Indirect,
            ..unknown
        };
        assert_eq!(one.placed(&indirect), None);
    }

    #[test]
    fn two_graphs_are_the_same_flow_only_with_the_same_points_and_enough_points() {
        let one = graph(&["entry", "shop::a", "return"]);
        assert!(Flow(&one).same(&graph(&["entry", "shop::a", "return"])));
        // Negative: a different callee, and a graph with too few points.
        assert!(!Flow(&one).same(&graph(&["entry", "shop::b", "return"])));
        let short = FlowGraph {
            points: one.points[..2].to_vec(),
            arrows: vec![(0, 1, String::new())],
            ..FlowGraph::default()
        };
        assert!(!Flow(&short).same(&short));
        assert!(Flow(&one).calls("shop::a"));
        assert!(!Flow(&one).calls("shop::c"));
    }
}
