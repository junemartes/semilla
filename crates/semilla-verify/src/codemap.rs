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

use crate::StepOutcome;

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
