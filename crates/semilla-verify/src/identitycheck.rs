use super::{
    BTreeSet, BodyComparison, BodyStatus, ClaimStatus, OTHER_CHANGE, Step, Workspace, checks, derived_body, is_identity, names_in_text,
    path_conditions,
};

/// The inputs of the identity check of a step.
pub(crate) struct IdentityInputs<'a> {
    pub(crate) step: &'a Step,
    pub(crate) results: &'a [(&'a semilla_core::Claim, checks::Outcome)],
    pub(crate) bodies: &'a [BodyComparison],
    pub(crate) body_index: &'a checks::BodyIndex,
    pub(crate) renames: &'a semilla_syntax::Renames,
    pub(crate) before: &'a Workspace,
    pub(crate) after: &'a Workspace,
}

impl IdentityInputs<'_> {
    /// The check of an identity step. Returns the status (and the hint) of its identity
    /// claims, or `None` when the step has no verified identity claim.
    ///
    /// 1. The identity claims make one name map (the renames).
    /// 2. Each MIR body must be equal at N0 or N1.
    /// 3. The MIR proof covers each edit inside a body with a MIR record (also a const initializer).
    ///    So a second type with the same member name gives no false report.
    /// 4. An edit in a body without a MIR record stays uncovered (the name map did not remove it).
    /// 5. Outside the bodies, only the forced edits of the claims are allowed: the private `use`
    ///    lines and the paths (from the claim checks), and a wider visibility of a moved item.
    /// 6. Any other claim (except `edit-doc`) or edit gives "split the step".
    ///
    /// For a derived identity, `reason_out` is set: a derived body of another trait than `Debug` does
    /// not make the identity unproved. It gives the text for the spotlight of the identity fact, so the
    /// fact needs a reason, as a claimed identity does.
    pub(crate) fn identity_step(
        &self,
        derived_out: &mut BTreeSet<String>,
        reason_out: Option<&mut Option<String>>,
    ) -> Option<(ClaimStatus, Option<String>)> {
        let Self {
            step,
            results,
            bodies,
            body_index,
            before,
            after,
            ..
        } = *self;
        let first = results
            .iter()
            .enumerate()
            .filter(|(_, (claim, outcome))| is_identity(claim) && outcome.status.is_verified())
            .map(|(index, _)| index)
            .next()?;
        // A derived rename or move does not stop for a second change. Each other
        // change of the step stays an edit with its own fact, and each changed body gets its owner
        // from the usual rules (`owners::assign`). An explicit claim rejects a second change.
        let with_changes = reason_out.is_some();
        let split = |what: String| {
            Some((
                ClaimStatus::Refuted {
                    reason: format!("{OTHER_CHANGE}{what}"),
                },
                None,
            ))
        };
        if let Some(result) = results
            .iter()
            .filter(|(claim, outcome)| claim.op == "move-item" && outcome.status.is_verified() && !with_changes)
            .find_map(|(claim, _)| self.moved_conditions(claim))
        {
            return Some(result);
        }
        let claimed_types = self.claimed_types();
        let mut derived: Vec<(String, String)> = Vec::new();
        // The rules for each body:
        // 1. a body can be equal at each level (N0 through N3);
        // 2. a derived body of a type that a claim names (or owns a renamed member of) can differ;
        // 3. every other body that differs rejects the step.
        let bad: Vec<&str> = bodies
            .iter()
            .filter(|body| match &body.status {
                BodyStatus::Equal { .. } => false,
                _ => match derived_body(&body.name, &claimed_types, before, after) {
                    Some((trait_name, ty)) => {
                        derived_out.insert(body.name.clone());
                        derived.push((trait_name, ty));
                        false
                    }
                    None => true,
                },
            })
            .map(|body| body.name.as_str())
            .collect();
        // A syntax-only check: the syntax tree is the proof of a derived rename or move.
        // The check of the claim made the name map, and each edit that the map does not give keeps
        // its own fact (`with_changes`).
        if !body_index.available && with_changes && step.syntax_only {
            return Some((ClaimStatus::Verified { proof: "syntax tree".into() }, None));
        }
        if !body_index.available {
            return Some((
                ClaimStatus::Pending {
                    reason: "the compare of the rename or the move runs in the background check (phase 2)".into(),
                },
                None,
            ));
        }
        let other_claim = results
            .iter()
            .find(|(claim, _)| !is_identity(claim) && claim.op != "edit-doc")
            .map(|(claim, _)| format!("the step also has the claim {} (`{}`)", claim.id, claim.op));
        if let Some(name) = bad.first().filter(|_| !with_changes) {
            // "Split the step" is a route only when the step has a second change.
            if other_claim.is_some() {
                return split(format!("the MIR of `{name}` changed"));
            }
            return Some(self.changed_body(name));
        }
        if let Some(what) = other_claim.filter(|_| !with_changes) {
            return split(what);
        }
        // Rule 3: the derived bodies. `Debug` shows the name, which is expected. Any other trait (serde
        // and others) can change an output format, so the claim needs a reason.
        derived.sort();
        derived.dedup();
        let others: Vec<&(String, String)> = derived.iter().filter(|(trait_name, _)| trait_name != "Debug").collect();
        if !others.is_empty() {
            let anchor = results[first].0.at.as_ref().map_or_default(std::string::ToString::to_string);
            let list = others.iter().map(|(t, ty)| format!("{t} for {ty}")).collect::<Vec<_>>().join(", ");
            if let Some(out) = reason_out {
                *out = Some(format!("the derived output of {list} changes with the rename"));
            } else if !step.reasons.contains_key(&anchor) {
                return Some((
                    ClaimStatus::Refuted {
                        reason: format!("the derived output of {list} changes with the rename; give a reason with `--reason '{anchor}=<why>'`"),
                    },
                    Some("A derived trait other than `Debug` (for example serde) can change a data format. Say why the change is correct.".into()),
                ));
            }
        }
        // The derivation holds. The text names the derived bodies that show the name.
        let mut proof = "compare".to_string();
        if !derived.is_empty() {
            let list = derived.iter().map(|(t, ty)| format!("{t} for {ty}")).collect::<Vec<_>>().join(", ");
            let count = derived.len();
            proof = format!(
                "{proof}; {count} derived {} the name ({list})",
                if count == 1 { "body shows" } else { "bodies show" }
            );
        }
        let _ = step;
        Some((ClaimStatus::Verified { proof }, None))
    }
    fn moved_conditions(&self, claim: &semilla_core::Claim) -> Option<(ClaimStatus, Option<String>)> {
        let Self { before, after, renames, .. } = *self;
        let (old, new) = claim.at.as_ref().and_then(|at| renames.items.get(&at.item).map(|new| (&at.item, new)))?;
        let (old_conditions, new_conditions) = (path_conditions(before, old), path_conditions(after, new));
        if old_conditions != new_conditions {
            let list = |conditions: &BTreeSet<String>| {
                if conditions.is_empty() {
                    "none".to_string()
                } else {
                    conditions.iter().map(|text| format!("`{text}`")).collect::<Vec<_>>().join(", ")
                }
            };
            return Some((
                ClaimStatus::Refuted { reason: format!("the move of `{old}` changes the `cfg` conditions on its path (before: {}; after: {}): the item is not in the same builds", list(&old_conditions), list(&new_conditions)) },
                Some("Move the item to a module with the same `cfg` conditions. Or remove the identity claim: the items show as removed and added, with the changes as facts.".to_string()),
            ));
        }
        None
    }

    fn claimed_types(&self) -> Vec<String> {
        let Self {
            results, before, renames, ..
        } = *self;
        results
            .iter()
            .filter(|(claim, _)| is_identity(claim))
            .filter_map(|(claim, _)| claim.at.as_ref().map(|at| at.item.clone()))
            .flat_map(|item| {
                let owner = item.rsplit_once('.').map_or_else(|| item.clone(), |(owner, _)| owner.to_string());
                // The type of a variant, or of a field of a variant, is the enum.
                let is_variant = before
                    .items
                    .get(&owner)
                    .is_some_and(|found| found.kind == semilla_syntax::ItemKind::Variant);
                let owner = if is_variant {
                    owner.rsplit_once("::").map(|(parent, _)| parent.to_string()).unwrap_or(owner)
                } else {
                    owner
                };
                let new = renames.items.get(&owner).cloned().unwrap_or_else(|| owner.clone());
                [owner, new]
            })
            .collect()
    }

    fn changed_body(&self, name: &str) -> (ClaimStatus, Option<String>) {
        let Self {
            before, renames, body_index, ..
        } = *self;
        let remove = "Remove the identity claim: the items show as removed and added, with the changes as facts.";
        // The old name in a string or in a macro call: only then the hint can be true.
        let olds: BTreeSet<String> = renames
            .items
            .iter()
            .filter(|&(old, new)| checks::last_segment(old) != checks::last_segment(new))
            .map(|(old, _new)| checks::last_segment(old).to_string())
            .collect();
        let item = body_index.item_of_name(name).unwrap_or_else(|| name.to_string());
        let old_item = renames
            .items
            .iter()
            .find(|(_, new)| **new == item)
            .map_or_else(|| item.clone(), |(old, _)| old.clone());
        let look = before.items.get(&old_item).is_some_and(|found| names_in_text(&found.text, &olds));
        let hint = if look {
            format!(
                "Look at `{name}`: it has the old name in a string or in a macro call. If the output of this code changes, the change is real. Then remove the identity claim: the items show as removed and added, with the changes as facts."
            )
        } else {
            remove.to_string()
        };
        (
            ClaimStatus::Refuted {
                reason: format!("the MIR of `{name}` changes with the rename or the move, and `{name}` has no text edit and is not a derived body"),
            },
            Some(hint),
        )
    }
}
