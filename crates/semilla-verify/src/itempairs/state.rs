//! [R104.1-2] [R104.1-3] The state of each pair of items of a step.

use std::collections::BTreeSet;

use semilla_core::{Category, Fact};

use super::{RULE_GATE, RULE_MAPS, RULE_PASS_A, RULE_STATE, owners, under};
use crate::checks::BodyIndex;
use crate::typepair::Checked;
use crate::{BodyStatus, StepInput, StepOutcome};

/// [R104.1-2] [R104.1-3] The state of each pair of items of the step, in the check of its entry.
pub(crate) fn apply(input: &StepInput, outcome: &mut StepOutcome) {
    let body_index = BodyIndex::new(&outcome.bodies, input.after, input.before);
    let mut updates: Vec<(usize, String, semilla_core::PairBodies)> = Vec::new();
    // [R104.1-3] A pair whose bodies the compare did not pair has no compare word "code equal":
    // "equal code" is a guarantee only for compared code.
    let mut not_compared: Vec<usize> = Vec::new();
    for (index, fact) in outcome.report.facts.iter().enumerate().filter(|(_, fact)| fact.part == "identity") {
        let Some(pair) = Pair::new(outcome, &body_index, fact) else { continue };
        if !pair.alone.is_empty() {
            not_compared.push(index);
        }
        updates.push((index, pair.state_line(fact), pair.bodies()));
    }
    for index in not_compared {
        let fact = &mut outcome.report.facts[index];
        if fact.compare == semilla_core::Compare::CodeEqual {
            fact.compare = semilla_core::Compare::NoCompare;
        }
    }
    for (index, state, bodies) in updates {
        let fact = &mut outcome.report.facts[index];
        fact.pair_bodies = Some(bodies);
        write_state(fact, &state);
    }
}

/// Puts the state into the check of the fact of a pair, after "the pair check holds".
fn write_state(fact: &mut Fact, state: &str) {
    let before = fact.check.len();
    let at = fact.check.find("the pair check holds");
    fact.check = match fact.check.split_once("the pair check holds") {
        Some((head, tail)) => format!("{head}the pair check holds; {state}{tail}"),
        None => format!("{}; {state}", fact.check),
    };
    // [R106.21-2] The state inside the start of the check makes the start longer.
    if at.is_some_and(|at| at < fact.check_head) {
        fact.check_head += fact.check.len().saturating_sub(before);
    }
}

/// The bodies and the other entries of one pair of items.
struct Pair {
    /// The count of the compared bodies.
    compared: usize,
    /// The bodies whose compiled code differs under the name map and under the maps.
    differ: Vec<String>,
    /// The bodies on one side only.
    alone: Vec<String>,
    /// The bodies that are equal under the name map and a pair of types.
    under_types: Vec<String>,
    /// The labels of the pairs of types, as a text after the name map.
    maps_text: String,
    /// The ids of the other entries of the pair, in the order of their numbers.
    others: Vec<String>,
    /// [R104.1-2] The text of the new gate.
    gate: Option<String>,
    /// The text of the new gate in the state.
    gate_text: String,
}

impl Pair {
    /// The pair of the identity fact, or `None` if the fact is not a renamed item.
    fn new(outcome: &StepOutcome, body_index: &BodyIndex, fact: &Fact) -> Option<Self> {
        let old = fact.at.as_ref().map(|at| at.item.clone())?;
        let new = outcome.renames.items.get(&old).cloned()?;
        // The bodies of the pair: each compiled body of an item of the new path (the compare
        // gives it the new name), and each body of the old path that the compare did not pair.
        let mut compared = 0usize;
        let mut differ: Vec<String> = Vec::new();
        let mut alone: Vec<String> = Vec::new();
        for body in &outcome.bodies {
            let Some(item) = body_index.item_of(body) else { continue };
            if !(under(&item, &new) || under(&item, &old)) {
                continue;
            }
            match &body.status {
                BodyStatus::Equal { .. } => compared += 1,
                BodyStatus::Different { .. } => {
                    compared += 1;
                    differ.push(body.name.clone());
                }
                BodyStatus::BeforeOnly | BodyStatus::AfterOnly => alone.push(body.name.clone()),
            }
        }
        // [R106.3-1] All maps together: a body of the pair whose compiled code differs under the
        // name map and is equal under the name map and a pair of types that holds with only
        // "maps" lines is equal code under the maps (a guarantee: the bodies are compared).
        let typed: Vec<&Checked> = outcome.transforms.types.iter().filter(|pair| pair.guarantee()).collect();
        let under_types: Vec<String> = differ
            .iter()
            .filter(|body| typed.iter().any(|pair| pair.equal.contains(body)))
            .cloned()
            .collect();
        let by: Vec<String> = typed
            .iter()
            .filter(|pair| under_types.iter().any(|body| pair.equal.contains(body)))
            .map(|pair| pair.label())
            .collect();
        differ.retain(|body| !under_types.contains(body));
        let maps_text = if under_types.is_empty() {
            String::new()
        } else {
            format!(" and {}", by.join(", "))
        };
        let mut pair = Self {
            compared,
            differ,
            alone,
            under_types,
            maps_text,
            others: Vec::new(),
            gate: None,
            gate_text: String::new(),
        };
        pair.others = pair.other_entries(outcome, fact, (&old, &new), &typed);
        pair.gate_entries(outcome, (&old, &new));
        pair.others
            .sort_by_key(|id| id.trim_start_matches('f').parse::<usize>().unwrap_or(usize::MAX));
        Some(pair)
    }

    /// Each other entry of an item of the pair: an edit under the name map. A line of the public
    /// API of the pair (R92.4-1) is a part of the pair, not a difference.
    fn other_entries(&self, outcome: &StepOutcome, fact: &Fact, (old, new): (&str, &str), typed: &[&Checked]) -> Vec<String> {
        let inside = |other: &Fact| {
            other.id != fact.id
                && other.part != "identity"
                && !matches!(other.category, Category::Move | Category::Rename)
                && other.at.as_ref().is_some_and(|at| under(&at.item, new) || under(&at.item, old))
        };
        // [R106.3-1] When each body of the pair is equal code under the maps, a change of the
        // compiled code with no edit at its place (R92.4-1) is the change that the maps explain.
        // [R106.15-2] An entry of the nodes of such a pair of types is a part of its map too:
        // the pair of types joins no entries, so its nodes in the bodies of the pair are
        // entries of their own.
        let typed_facts: BTreeSet<usize> = typed
            .iter()
            .filter(|pair| self.under_types.iter().any(|body| pair.equal.contains(body)))
            .flat_map(|pair| &pair.edits)
            .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
            .collect();
        let explained =
            |at: usize, other: &Fact| self.differ.is_empty() && !self.under_types.is_empty() && (other.no_edit() || typed_facts.contains(&at));
        outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(at, other)| inside(other) && !explained(*at, other))
            .map(|(_, other)| other.id.clone())
            .collect()
    }

    /// [R104.1-2] The new gate: the attribute edits of an owner of the new or the old path join
    /// the other entries.
    fn gate_entries(&mut self, outcome: &StepOutcome, (old, new): (&str, &str)) {
        self.gate = outcome
            .pair_gates
            .iter()
            .find(|(from, to, _)| *from == old && *to == new)
            .map(|(_, _, text)| text.clone());
        let Some(text) = &self.gate else { return };
        let roots: Vec<&str> = owners(new).into_iter().chain(owners(old)).collect();
        let gates: Vec<String> = outcome
            .report
            .facts
            .iter()
            .filter(|other| other.category == Category::Attribute || other.category == Category::Added || other.category == Category::Removed)
            .filter(|other| other.at.as_ref().is_some_and(|at| roots.contains(&at.item.as_str())) && other.description.contains("cfg"))
            .map(|other| other.id.clone())
            .collect();
        let links = if gates.is_empty() {
            "the gate is an edit of a parent module".to_string()
        } else {
            format!("the entries of the gate: {}", gates.join(", "))
        };
        self.gate_text = format!("; a new gate ({RULE_GATE}): {text}; {links}");
        for id in gates {
            if !self.others.contains(&id) {
                self.others.push(id);
            }
        }
    }

    /// The state of the pair, with the text of its gate.
    /// [R120.3-1] The count of the bodies of the pair that differ under the name map, and the
    /// count of the compared bodies.
    fn bodies(&self) -> semilla_core::PairBodies {
        semilla_core::PairBodies {
            differ: self.differ.len(),
            compared: self.compared,
        }
    }

    fn state_line(&self, fact: &Fact) -> String {
        let (compared, differ, others, maps_text) = (self.compared, &self.differ, &self.others, &self.maps_text);
        let state = if fact.compare == semilla_core::Compare::Pending {
            // [R106.14-1] A pair of the syntax with no compiled code: pass A gives no guarantee.
            format!("waits for the compiled check ({RULE_PASS_A}): the pair comes from the syntax, and no compiled code is compared")
        } else if !self.alone.is_empty() {
            let list: Vec<String> = self.alone.iter().take(3).map(|name| format!("`{name}`")).collect();
            format!(
                "not compared ({RULE_STATE}): the compare has {} body(ies) of the pair on one side only ({}), so the pair gives no guarantee of the compiled code",
                self.alone.len(),
                list.join(", ")
            )
        } else if differ.is_empty() && others.is_empty() && self.gate.is_none() {
            if compared == 0 {
                format!("equal code ({RULE_STATE}): no other difference, and the pair has no compiled body")
            } else if self.under_types.is_empty() {
                format!("equal code ({RULE_STATE}): the compiled code of {compared} body(ies) is equal under the name map")
            } else {
                format!(
                    "equal code under the maps ({RULE_STATE}, {RULE_MAPS}): the compiled code of {compared} body(ies) is equal under the name map{maps_text}"
                )
            }
        } else {
            self.difference_state()
        };
        format!("{state}{}", self.gate_text)
    }

    /// The state of a pair with a difference: the compiled code and the other entries.
    fn difference_state(&self) -> String {
        let (compared, differ, others, maps_text) = (self.compared, &self.differ, &self.others, &self.maps_text);
        let code = if differ.is_empty() {
            format!("the compiled code of {compared} body(ies) is equal under the name map{maps_text}")
        } else if self.under_types.is_empty() {
            format!("the compiled code of {} of {compared} body(ies) differs under the name map", differ.len())
        } else {
            format!(
                "the compiled code of {} of {compared} body(ies) differs under the name map{maps_text}",
                differ.len()
            )
        };
        if others.is_empty() && self.gate.is_some() {
            format!("a pair with a new gate and no other entry ({RULE_STATE}); {code}")
        } else if others.is_empty() {
            format!("a pair with no other entry ({RULE_STATE}); {code}")
        } else {
            format!("a pair with {} other entries ({RULE_STATE}): {}; {code}", others.len(), others.join(", "))
        }
    }
}
