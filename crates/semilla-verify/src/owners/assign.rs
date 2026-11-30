//! The owner assignment (`owners::assign`): a state struct with one method for each phase.
//!
//! The phases run in a fixed order: the owners by the edits of the text of each body, the
//! evidence of the bodies with no text edit, the macro calls, the build inputs, and the facts of
//! the bodies with no known cause (the module `causes`).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Category, StepReport};
use semilla_syntax::{EditKind, ItemKind, Workspace};

use super::{
    Input, Owner, Unowned, assoc_const, assoc_text_owners, binding_form, call_fact, changed, is_harness, names_pair, note_through, owner_of_edit,
    record, remote_form, site_call, text_edits,
};
use crate::mirmap::{MirMap, Ownership};
use crate::{BodyComparison, BodyStatus, MirDiff};

mod causes;

/// The symbols of the links of each fact, with the bodies (design 44).
type Through = BTreeMap<usize, BTreeMap<String, BTreeSet<String>>>;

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
    /// The edits of the refactoring facts (design 41.7): a move, a variable, a rename of a local.
    refactoring: BTreeSet<usize>,
    through_of: Through,
    /// The elements that each fact owns, for the branch mark (design 40.4).
    branch_of: BTreeMap<usize, [Vec<crate::MirElement>; 2]>,
    /// The nodes of the elements with no owner of each body with an edit, and the edits of the body.
    unowned_of: Unowned,
    cause_count: CauseCount,
}

/// The owners of the edits, each owner one time, in the order of the edits.
fn unique_owners(input: &Input, edits: impl Iterator<Item = usize>) -> Vec<Owner> {
    edits.map(|edit| owner_of_edit(input, edit)).fold(Vec::new(), |mut list, owner| {
        if !list.contains(&owner) {
            list.push(owner);
        }
        list
    })
}

/// The edits of the refactoring facts (design 41.7): a move, a variable, a rename of a local.
fn refactoring_edits(input: &Input, report: &StepReport) -> BTreeSet<usize> {
    (0..input.edits.len())
        .filter(|&edit| {
            input.fact_of[edit]
                .and_then(|fact| report.facts.get(fact))
                .is_some_and(|fact| matches!(fact.category, Category::Move | Category::Rename) && fact.part != "indirect change")
        })
        .collect()
}

/// The edits with the same meaning change no definition (design 44): the refactorings, a new
/// order of the members of an `impl` or a trait, a new order of bounds, source text with no
/// other fact.
fn no_change_edits(input: &Input, report: &StepReport, refactoring: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut no_change = refactoring.clone();
    for (index, edit) in input.edits.iter().enumerate() {
        let fact = input.fact_of[index].and_then(|fact| report.facts.get(fact));
        let same_bounds = fact.is_some_and(|fact| {
            [
                ": order only",
                ": moved to the `where` clause",
                ": moved out of the `where` clause",
                ": moved between the parameter list and the `where` clause",
                ": a duplicate bound only",
            ]
            .iter()
            .any(|end| fact.description.ends_with(end) || fact.description.contains(&format!("{end} (")))
        });
        let text_only = fact.is_some_and(|fact| fact.category == Category::Text);
        let member_order = edit.kind == EditKind::Members
            && [(&edit.before, input.before), (&edit.after, input.after)].iter().all(|(anchor, ws)| {
                anchor
                    .as_ref()
                    .and_then(|anchor| ws.items.get(&anchor.item))
                    .is_some_and(|item| matches!(item.kind, ItemKind::Impl | ItemKind::Trait))
            })
            && {
                let sorted = |anchor: &Option<semilla_core::Anchor>, ws: &Workspace| -> Option<Vec<String>> {
                    let mut list = ws.items.get(&anchor.as_ref()?.item)?.members.clone();
                    list.sort();
                    Some(list)
                };
                sorted(&edit.before, input.before).is_some() && sorted(&edit.before, input.before) == sorted(&edit.after, input.after)
            };
        if same_bounds || text_only || member_order {
            no_change.insert(index);
        }
    }
    no_change
}

/// Runs the phases of the owner assignment in order.
pub(super) fn run(input: &Input, report: &mut StepReport) {
    let assoc: BTreeMap<String, (String, String)> = changed(input.bodies)
        .filter(|body| input.body_index.item_of(body).is_none())
        .filter_map(|body| Some((body.name.clone(), assoc_const(input, body)?)))
        .collect();
    // The map from the MIR elements that differ to the edits (design 40.3).
    let refactoring = refactoring_edits(input, report);
    // The changed definitions of the step and the symbol links (design 44).
    let no_change = no_change_edits(input, report, &refactoring);
    // One key for each definition: the renames of N1 and the derived moves and renames.
    let mut renames = input.renames.clone();
    for (_, old, new) in input.identity_pairs {
        renames.entry(old.clone()).or_insert_with(|| new.clone());
    }
    let links = crate::links::Links::new(
        input.before,
        input.after,
        input.edits,
        &no_change,
        renames,
        [&input.defs[0], &input.defs[1]],
    );
    let map = MirMap::with_refactoring(input.before, input.after, input.edits, &refactoring)
        .with_links(&links)
        .with_moved(crate::moves::MovedCalls::new(input.expansions));
    let mut assign = Assign {
        input,
        report,
        map,
        owner_map: BTreeMap::new(),
        assoc,
        refactoring,
        through_of: BTreeMap::new(),
        branch_of: BTreeMap::new(),
        unowned_of: BTreeMap::new(),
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
    // R73.2-1: a changed input outside the text of a body: a build input.
    let outside = !super::build_inputs(input, assign.report).is_empty();
    assign.unowned_notes(outside);
    let no_edit = assign.no_edit_bodies(pending);
    assign.crate_facts(no_edit, outside);
    assign.finish();
}

impl Assign<'_> {
    /// The owner of a changed body by the edits of its text, its symbol links, and the identity
    /// claims. Gives the name of the item of a body with no owner yet.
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
        // A body that a changed macro call makes belongs to the fact of the call (batch 6b,
        // part 2), also if the step changes the macro definition that has the text of the body.
        if let Some(index) = site_call(input, body, &name)
            .flatten()
            .and_then(|call| call_fact(self.report, call))
            .filter(|index| input.made_listed.contains(index))
        {
            record(self.report, Owner::Fact(index), &name);
            self.owner_map.insert(name, Owner::Fact(index));
            return None;
        }
        let text_edits = text_edits(input, body, &name);
        let mut found: Vec<Owner> = Vec::new();
        for edit in &text_edits {
            let owner = owner_of_edit(input, *edit);
            if !found.contains(&owner) {
                found.push(owner);
            }
        }
        // An associated constant has no item of its own: an edit of its text is an edit of the
        // impl or of the trait that has it.
        if let Some((parent, _)) = self.assoc.get(&name).filter(|_| found.is_empty()) {
            found = assoc_text_owners(input, &name, parent);
        }
        // Design 40.3: each edit gets its own compare result. An edit that owns a MIR element
        // that differs owns the body. If each element that differs has an owner, an edit that
        // owns none does not own the body (`code equal`). Else each edit keeps the rule of
        // design 38 (the doubt rule): a doubt never gives `code equal`.
        // A body with no edit of its text keeps the rules of the evidence below (a changed macro
        // needs its reason); its elements with no owner name their nodes.
        if let (BodyStatus::Different { .. }, Some(diff), false) = (&body.status, &body.elements, text_edits.is_empty()) {
            self.element_owners(body, &name, diff, &text_edits, &mut found);
        }
        // A body with no edit of its text (design 44): the symbol links own its elements. If each
        // element that differs has a link, the body needs no other owner.
        let symbols = matches!((&body.status, &body.elements), (BodyStatus::Different { .. }, Some(diff)) if !diff.no_symbols);
        if text_edits.is_empty() && symbols && found.is_empty() && self.link_owners(body, &name) {
            return None;
        }
        self.drop_local_renames(&name, &text_edits, &mut found);
        if !found.is_empty() {
            for owner in &found {
                record(self.report, *owner, &name);
            }
            self.owner_map.insert(name, found[0]);
            return None;
        }
        self.claim_owner(body, name, symbols)
    }

    /// The owners of the MIR elements of a body with edits of its text (design 40.3). Adds the
    /// owners to `found`, and notes the evidence of each node.
    fn element_owners(&mut self, body: &BodyComparison, name: &str, diff: &MirDiff, text_edits: &[usize], found: &mut Vec<Owner>) {
        let input = self.input;
        self.map.check_maps(name, input.maps, diff);
        let own = self.map.own(diff);
        let complete = own.complete(diff);
        let owning = unique_owners(input, own.owns.keys().copied());
        self.note_owned(body, diff, &own);
        note_through(input, &own, name, &mut self.through_of);
        self.map.counts.linked += own.linked;
        for (cause, count) in &own.causes {
            *self.map.counts.causes.entry(cause.clone()).or_default() += count;
        }
        let idle: Vec<usize> = text_edits.iter().copied().filter(|edit| !own.owns.contains_key(edit)).collect();
        // An element that a refactoring took by its region (design 41.7) can be the effect
        // of a different edit: such an edit keeps the doubt rule.
        let complete = complete && !(own.by_region && idle.iter().any(|edit| !self.refactoring.contains(edit)));
        if complete {
            // Safety (design 44): a link can take an element that an edit of a different
            // place changes (a type, a path, a pattern, a signature, a bound, a `use` line).
            // With a link in the body, such an edit keeps the doubt rule.
            // Safety (fix round 1 of design 46): rule 3c of the normal form moves the value
            // of a binding that copies a place into its uses, so the binding has no element,
            // and a use can have the cause of a different edit (rule 1 at the use, or a
            // dependence). So an idle edit of a binding keeps the doubt rule. A rename and a
            // move keep their rules.
            let (risky, safe): (Vec<usize>, Vec<usize>) = idle.into_iter().partition(|edit| {
                (own.linked > 0 && remote_form(&input.edits[*edit])) || (binding_form(&input.edits[*edit]) && !self.refactoring.contains(edit))
            });
            for edit in &safe {
                self.report.node_mir.entry(*edit).or_default().equal = true;
            }
            for edit in &risky {
                self.report.node_mir.entry(*edit).or_default().doubt = true;
            }
            self.map.idle_equal.extend(safe);
            self.map.idle_doubt.extend(risky.iter().copied());
            let mut kept = owning;
            for edit in risky {
                let owner = owner_of_edit(input, edit);
                if !kept.contains(&owner) {
                    kept.push(owner);
                }
            }
            *found = kept;
        } else {
            for edit in &idle {
                self.report.node_mir.entry(*edit).or_default().doubt = true;
            }
            let idle = idle.into_iter();
            self.map.idle_doubt.extend(idle);
            for owner in owning {
                if !found.contains(&owner) {
                    found.push(owner);
                }
            }
        }
        if !own.unowned.is_empty() {
            let entry = self.unowned_of.entry(name.to_string()).or_default();
            entry.0.extend(own.unowned);
            entry.1.extend(text_edits.iter().copied());
        }
    }

    /// Notes the elements of each edit that owns elements: the branch elements of its fact, the
    /// owning edits of the map, and the MIR evidence of its node.
    fn note_owned(&mut self, body: &BodyComparison, diff: &MirDiff, own: &Ownership) {
        self.note_branches(own);
        // [R90.2-1] The MIR evidence of each node that owns an element: the elements with a
        // partner in their region (R90.1-1) and the elements alone.
        let changed: [BTreeSet<&crate::MirPlace>; 2] = [
            diff.changed.iter().map(|(old, _)| old).collect(),
            diff.changed.iter().map(|(_, new)| new).collect(),
        ];
        for (edit, elements) in &own.owns {
            let entry = self.report.node_mir.entry(*edit).or_default();
            // [R94.1-1] The places and the body of each element that the node owns.
            entry.bodies.insert(body.name.clone());
            for side in 0..2 {
                for element in &elements[side] {
                    if let Some(place) = &element.tokens {
                        entry.places[side].insert(place.clone());
                    }
                    if element.tokens.as_ref().is_some_and(|place| changed[side].contains(place)) {
                        entry.paired[side] += 1;
                    } else {
                        entry.alone[side] += 1;
                    }
                }
            }
        }
        // [R92.6-1] The nodes that own one element by its place (rules 1 and 1b of design
        // 40.3) come from one change: they project the same changed MIR element. A node of a
        // refactoring (a move, a variable, a rename of a local, design 41.7) changes no
        // element: it is not a part of the change of the element.
        let mut by_element: BTreeMap<(usize, &crate::MirPlace), BTreeSet<usize>> = BTreeMap::new();
        for (edit, elements) in own
            .owns
            .iter()
            .filter(|(edit, _)| own.positional.contains(*edit) && !self.refactoring.contains(*edit))
        {
            for (side, list) in elements.iter().enumerate() {
                for place in list.iter().filter_map(|element| element.tokens.as_ref()) {
                    by_element.entry((side, place)).or_default().insert(*edit);
                }
            }
        }
        for edits in by_element.values().filter(|edits| edits.len() > 1) {
            for edit in edits {
                self.report
                    .node_mir
                    .entry(*edit)
                    .or_default()
                    .shared
                    .extend(edits.iter().filter(|other| *other != edit));
            }
        }
    }

    /// The branch elements of the fact of each owning edit with no claim, and the owning edits
    /// of the map.
    fn note_branches(&mut self, own: &Ownership) {
        for (edit, elements) in &own.owns {
            if let Some(fact) = self.input.fact_of[*edit].filter(|_| self.input.owners[*edit].is_none()) {
                let entry = self.branch_of.entry(fact).or_default();
                entry[0].extend(elements[0].iter().cloned());
                entry[1].extend(elements[1].iter().cloned());
            }
        }
        self.map.owning.extend(own.owns.keys().copied());
    }

    /// The owners by the symbol links of a body with no edit of its text (design 44). Gives
    /// `true` if the links own each element, so the body needs no other owner.
    fn link_owners(&mut self, body: &BodyComparison, name: &str) -> bool {
        let input = self.input;
        // An element at the place of the edit of a macro (a `macro_rules` body) keeps the macro
        // rules. An element at the place of a different edit (a field that a derive reads) belongs
        // to that edit.
        let is_macro = |edit: &usize| {
            [(&input.edits[*edit].before, input.before), (&input.edits[*edit].after, input.after)]
                .iter()
                .any(|(anchor, ws)| {
                    anchor
                        .as_ref()
                        .and_then(|anchor| ws.items.get(&anchor.item))
                        .is_some_and(|item| item.kind == ItemKind::Macro)
                })
        };
        let diff_own = body
            .elements
            .as_ref()
            .map(|diff| (diff, self.map.own(diff)))
            .filter(|(_, own)| !own.positional.iter().any(is_macro));
        let Some((diff, mut own)) = diff_own else { return false };
        self.map.counts.linked += own.linked;
        for (cause, count) in &own.causes {
            *self.map.counts.causes.entry(cause.clone()).or_default() += count;
        }
        // The signature line (`other`) with a changed symbol of the function.
        let other_owned = !(diff.other || (diff.old.is_empty() && diff.new.is_empty())) || !own.other_links.is_empty();
        for (edit, symbols) in std::mem::take(&mut own.other_links) {
            own.owns.entry(edit).or_default();
            own.through.entry(edit).or_default().extend(symbols);
        }
        note_through(input, &own, name, &mut self.through_of);
        let owning = unique_owners(input, own.owns.keys().copied());
        self.note_branches(&own);
        for owner in &owning {
            record(self.report, *owner, name);
        }
        if !owning.is_empty() && own.unowned.is_empty() && own.lost == 0 && other_owned {
            self.owner_map.insert(name.to_string(), owning[0]);
            return true;
        }
        false
    }

    /// A new name of a local or a parameter does not change the code. When the body has a
    /// different edit fact, the body goes to that fact (design 36.1, rule 7). With no such
    /// fact, the rename fact keeps the body and gets the mismatch mark.
    /// Since design 44, only a fact of an edit of the text of the body counts: a link is not
    /// such a fact. A type change that the mapper sees as a new name (`u32` → `u16`) must not
    /// get `code equal` from a link in the same body.
    fn drop_local_renames(&mut self, name: &str, text_edits: &[usize], found: &mut Vec<Owner>) {
        let input = self.input;
        let report = &mut *self.report;
        let local_renames: Vec<Owner> = found.iter().copied().filter(|owner| matches!(owner, Owner::Fact(index) if report.facts.get(*index).is_some_and(|fact| fact.category == semilla_core::Category::Rename && matches!(fact.part.as_str(), "body" | "parameter rename")))).collect();
        let text_owners: Vec<Owner> = text_edits.iter().map(|edit| owner_of_edit(input, *edit)).collect();
        let other_text = found.iter().any(|owner| text_owners.contains(owner) && !local_renames.contains(owner));
        if !local_renames.is_empty() && other_text {
            for owner in &local_renames {
                if let Owner::Fact(index) = owner {
                    report.facts[*index].affected.retain(|body| *body != name);
                }
            }
            found.retain(|owner| !local_renames.contains(owner));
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
