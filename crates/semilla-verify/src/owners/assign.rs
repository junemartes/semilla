//! The owner assignment (`owners::assign`): a state struct with one method for each phase.
//!
//! The phases run in a fixed order: the evidence of each changed body, the build
//! inputs, and the facts of the bodies with no known cause (the module `causes`).

use std::collections::BTreeMap;

use semilla_core::StepFacts;

use super::{Input, assoc_const, changed, is_harness};
use crate::BodyComparison;
use crate::mirmap::MirMap;

mod causes;

/// A changed body that has no owner yet, with the name of its item.
type Pending<'m> = Vec<(&'m BodyComparison, String)>;

/// The state of one owner assignment.
struct Assign<'m> {
    input: &'m Input<'m>,
    report: &'m mut StepFacts,
    map: MirMap<'m>,
    /// The items whose MIR changed, with the owner, for the evidence of the named consts.
    owner_map: BTreeMap<String, usize>,
    /// The changed bodies that are associated constants: the name, the parent item, and the text
    /// of the constant (batch 5n, A2).
    assoc: BTreeMap<String, (String, String)>,
}

/// Runs the phases of the owner assignment in order.
pub(super) fn run(input: &Input, report: &mut StepFacts) {
    let assoc: BTreeMap<String, (String, String)> = changed(input.bodies)
        .filter(|body| input.body_index.item_of(body).is_none())
        .filter_map(|body| Some((body.name.clone(), assoc_const(input, body)?)))
        .collect();
    // The map from the MIR elements that differ to the nodes of the trees (design 40.3).
    let map = MirMap::new(input.before, input.after).with_moved(crate::moves::MovedCalls::new(input.expansions));
    let mut assign = Assign {
        input,
        report,
        map,
        owner_map: BTreeMap::new(),
        assoc,
    };
    let pending: Pending = changed(input.bodies)
        .filter(|body| !is_harness(body))
        .map(|body| (body, input.body_index.item_of(body).unwrap_or_else(|| body.name.clone())))
        .collect();
    let pending = assign.evidence_owners(pending);
    let pending = assign.build_input_owners(pending);
    let no_edit = assign.no_edit_bodies(pending);
    assign.crate_facts(no_edit);
}
