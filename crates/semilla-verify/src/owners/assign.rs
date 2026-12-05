//! The owner assignment (`owners::assign`): a state struct with one method for each phase.
//!
//! The phases run in a fixed order: the owners by the edits of the text of each body, the
//! evidence of the bodies with no text edit, the macro calls, the build inputs, and the facts of
//! the bodies with no known cause (the module `causes`).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::StepReport;

use super::{Input, Owner, assoc_const, changed, is_harness, names_pair, record};
use crate::mirmap::MirMap;
use crate::{BodyComparison, BodyStatus};

mod causes;

/// The build input facts that own bodies: the fact, the count of its bodies, the count of its
/// bodies that have more than one possible cause, and the group of facts that can be the cause.
type CauseCount = BTreeMap<usize, (usize, usize, BTreeSet<usize>)>;

/// A changed body that has no owner yet, with the name of its item.
type Pending<'m> = Vec<(&'m BodyComparison, String)>;

/// The state of one owner assignment.
struct Assign<'m> {
    input: &'m Input<'m>,
    report: &'m mut StepReport,
    map: MirMap<'m>,
    /// The items whose MIR changed, with the owner, for the evidence of the named consts.
    owner_map: BTreeMap<String, Owner>,
    /// The changed bodies that are associated constants: the name, the parent item, and the text
    /// of the constant (batch 5n, A2).
    assoc: BTreeMap<String, (String, String)>,
    cause_count: CauseCount,
}

/// Runs the phases of the owner assignment in order.
pub(super) fn run(input: &Input, report: &mut StepReport) {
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
        cause_count: BTreeMap::new(),
    };
    let mut pending: Pending = Vec::new();
    for body in changed(input.bodies) {
        if let Some(name) = assign.text_owner(body) {
            pending.push((body, name));
        }
    }
    let pending = assign.evidence_owners(pending);
    // The bodies that a macro call makes (batch 6a, B2).
    let pending = super::macro_bodies(input, assign.report, pending, &mut assign.owner_map);
    let pending = assign.build_input_owners(pending);
    assign.cause_notes();
    let no_edit = assign.no_edit_bodies(pending);
    assign.crate_facts(no_edit);
    assign.finish();
}

impl Assign<'_> {
    /// The owner of a changed body by the identity claims and the facts that it uses. Gives the
    /// name of the item of a body with no owner yet.
    fn text_owner(&mut self, body: &BodyComparison) -> Option<String> {
        let input = self.input;
        let item = input.body_index.item_of(body);
        if is_harness(body) {
            return None;
        }
        let name = item.clone().unwrap_or_else(|| body.name.clone());
        // A derived body that shows the name of a renamed type (design 35): the identity owns
        // it. The identity fact lists it, so the fact has the result `code different`.
        if input.identity_owned.contains(&body.name) {
            if let Some(claim) = input.identity_claim {
                record(self.report, Owner::Claim(claim), &name);
            }
            return None;
        }
        // A body with no edit of its text keeps the rules of the evidence below (a changed macro
        // needs its reason). The cause counts of its elements go to the counts of the map.
        let symbols = matches!((&body.status, &body.elements), (BodyStatus::Different { .. }, Some(diff)) if !diff.no_symbols);
        if symbols && let Some(diff) = &body.elements {
            self.count_causes(diff);
        }
        self.claim_owner(body, name, symbols)
    }

    /// The cause counts of the elements of a body (design 45) go to the counts of the map.
    fn count_causes(&mut self, diff: &crate::MirDiff) {
        let own = self.map.own(diff);
        for (cause, count) in &own.causes {
            *self.map.counts.causes.entry(cause.clone()).or_default() += count;
        }
    }

    /// The owner of a body with no owner by its text: an identity claim, or a fact whose entity
    /// the body uses. Gives the name back if the body has no owner yet.
    fn claim_owner(&mut self, body: &BodyComparison, name: String, symbols: bool) -> Option<String> {
        let input = self.input;
        // A body of a renamed or moved item with no edit fact goes to its identity claim
        // (design 36.1). The identity fact then has `code different` and the mismatch mark.
        let target = input
            .identity_pairs
            .iter()
            .find(|(_, _, new)| name == *new || name.strip_prefix(new.as_str()).is_some_and(|rest| rest.starts_with("::")))
            .map(|(claim, _, _)| *claim);
        if (target.is_some() || input.rename_targets.contains(&name) || input.identity_derived.contains(&body.name))
            && let Some(claim) = target.or(input.identity_claim)
        {
            record(self.report, Owner::Claim(claim), &name);
            self.owner_map.insert(name, Owner::Claim(claim));
            return None;
        }
        // F5: a fact whose entity the body uses (computed in `facts::derive`). Since design 44,
        // only for a body with no symbol data: else the links decide.
        if let Some(index) = self
            .report
            .facts
            .iter()
            .position(|fact| fact.affected.contains(&name))
            .filter(|_| !symbols)
        {
            self.owner_map.insert(name, Owner::Fact(index));
            return None;
        }
        // A body with no text edit that has the old name or the new name of a pair in its text
        // (a string, a macro call): the identity claim owns it (design 36.1).
        if let Some(claim) = names_pair(input, &name) {
            record(self.report, Owner::Claim(claim), &name);
            self.owner_map.insert(name, Owner::Claim(claim));
            return None;
        }
        Some(name)
    }
}
