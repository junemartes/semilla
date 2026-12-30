//! The group and subgroup rules (design sections 6.2 and 6.3), and the subgroup suggestions.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::ops::{self, OpLevel};
use semilla_core::{ChangeSet, ClaimResult, GroupKind, Report, Role, StepReport, Subgroup};

use crate::Options;

/// The suggested role of a claim, from the rule table. A fact gets its role from its category
/// (`Category::role`, design 35).
#[must_use]
pub fn suggested_role(set: &ChangeSet, claim_id: &str, _result: Option<&ClaimResult>, test_items: &BTreeSet<String>) -> Role {
    let Some((_, claim)) = set.claim(claim_id) else { return Role::Core };
    let info = ops::op(&claim.op);
    if claim.at.as_ref().is_some_and(|at| test_items.contains(&at.item)) {
        return Role::Tests;
    }
    if info.is_some_and(|info| info.level == OpLevel::File) {
        return Role::Config;
    }
    let role = info.map_or(Role::Core, |info| info.role);
    // In an api group, a new public item is the interface, and an expression change is a call site.
    let in_api = set
        .steps
        .iter()
        .find(|s| s.claims.iter().any(|c| c.id == claim_id))
        .is_some_and(|step| set.groups.iter().any(|g| g.kind == GroupKind::Api && g.steps.contains(&step.index)));
    if in_api && claim.op == "add-item" {
        return Role::Interface;
    }
    if in_api && info.is_some_and(|info| info.level == OpLevel::Expression) {
        return Role::Propagation;
    }
    role
}

fn role_title(role: Role) -> &'static str {
    match role {
        Role::Interface => "Interface",
        Role::Core => "Core logic",
        Role::Tests => "Tests",
        Role::Config => "Config",
        Role::Propagation => "Propagation",
        Role::Mechanical => "Mechanical",
        Role::Docs => "Docs",
        Role::Custom => "Custom",
    }
}

pub use semilla_core::report::{derived_kind, merge_kinds};

/// Suggests the subgroups of a group, by role.
#[must_use]
pub fn suggest(set: &ChangeSet, group_id: &str, steps: &[StepReport], test_items: &BTreeSet<String>) -> Vec<Subgroup> {
    let Some(group) = set.groups.iter().find(|group| group.id == group_id) else {
        return Vec::new();
    };
    let results: BTreeMap<&str, &ClaimResult> = steps
        .iter()
        .flat_map(|step| step.claims.iter())
        .map(|result| (result.claim.as_str(), result))
        .collect();
    let mut by_role: BTreeMap<Role, Vec<String>> = BTreeMap::new();
    for step in set.steps.iter().filter(|step| group.steps.contains(&step.index)) {
        for claim in &step.claims {
            let role = suggested_role(set, &claim.id, results.get(claim.id.as_str()).copied(), test_items);
            by_role.entry(role).or_default().push(claim.id.clone());
        }
    }
    let mut subgroups: Vec<Subgroup> = by_role
        .into_iter()
        .map(|(role, claims)| Subgroup {
            id: format!(
                "{group_id}:{}",
                serde_json::to_value(role)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default()
            ),
            group: group_id.to_string(),
            role,
            title: role_title(role).to_string(),
            why: String::new(),
            claims,
            edited: false,
            new_claims: Vec::new(),
        })
        .collect();
    subgroups.sort_by_key(|subgroup| subgroup.role.order());
    subgroups
}

/// The chain of the trees of a change set: each step starts at the tree where the step before it
/// ends (the first one at the base tree), and the last step ends at the head tree. A step that
/// breaks the chain is an error of the organization.
pub fn chain(set: &ChangeSet, report: &mut Report, options: Options) {
    let mut previous_tree = set.base_tree.clone();
    for step in &set.steps {
        if step.tree_before != previous_tree {
            report
                .organization
                .push(format!("step {} does not start at the tree where the previous step ends", step.index));
        }
        previous_tree.clone_from(&step.tree_after);
    }
    if !set.steps.is_empty() && previous_tree != set.head_tree && !set.head_tree.is_empty() {
        // [R146-1] A difference in formatting only is allowed.
        if options.head_formatting_only {
            report
                .warnings
                .push("the head tree differs from the last step only in formatting".to_string());
        } else {
            report.organization.push("the last step does not end at the head tree".to_string());
        }
    }
}

/// Checks the groups and the subgroups. Errors go to `report.organization`.
pub fn check(set: &ChangeSet, steps: &[StepReport], report: &mut Report, options: Options) {
    let _ = steps;
    let mut check = Organization { set, report };
    check.groups_present(options);
    check.one_group_for_each_step();
    check.kind_rules();
    check.subgroup_rules();
    check.one_subgroup_for_each_claim();
}

/// The change set that [`check`] reads and the report that gets its errors.
struct Organization<'a> {
    set: &'a ChangeSet,
    report: &'a mut Report,
}

impl Organization<'_> {
    /// A change set with steps has groups.
    fn groups_present(&mut self, options: Options) {
        let (set, report) = (self.set, &mut *self.report);
        if set.groups.is_empty() {
            if options.require_groups && !set.steps.is_empty() {
                report.organization.push("the change set has no groups".into());
            } else if !set.steps.is_empty() {
                report.warnings.push("the change set has no groups yet".into());
            }
        }
    }

    /// Each step is in exactly one group.
    fn one_group_for_each_step(&mut self) {
        let (set, report) = (self.set, &mut *self.report);
        if !set.groups.is_empty() {
            for step in &set.steps {
                let count = set.groups.iter().filter(|group| group.steps.contains(&step.index)).count();
                if count != 1 {
                    report
                        .organization
                        .push(format!("step {} is in {count} groups; it must be in exactly one", step.index));
                }
            }
        }
    }

    /// The kind rules.
    fn kind_rules(&mut self) {
        let (set, report) = (self.set, &mut *self.report);
        for group in &set.groups {
            let claims: Vec<(&str, &str)> = set
                .steps
                .iter()
                .filter(|step| group.steps.contains(&step.index))
                .flat_map(|step| step.claims.iter().map(|claim| (claim.id.as_str(), claim.op.as_str())))
                .collect();
            for (id, op) in &claims {
                if let Some(problem) = kind_problem(group.kind, op) {
                    report.organization.push(format!("group {}: claim {id} (`{op}`): {problem}", group.id));
                }
            }
        }
    }

    /// The subgroup rules.
    fn subgroup_rules(&mut self) {
        let (set, report) = (self.set, &mut *self.report);
        for subgroup in &set.subgroups {
            let Some(group) = set.groups.iter().find(|group| group.id == subgroup.group) else {
                report
                    .organization
                    .push(format!("subgroup `{}` names the missing group `{}`", subgroup.title, subgroup.group));
                continue;
            };
            for claim in &subgroup.claims {
                let Some((step, found)) = set.claim(claim) else {
                    report
                        .organization
                        .push(format!("subgroup `{}` names the missing claim {claim}", subgroup.title));
                    continue;
                };
                if !group.steps.contains(&step.index) {
                    report.organization.push(format!(
                        "subgroup `{}`: claim {claim} is not in a step of group {}",
                        subgroup.title, group.id
                    ));
                }
                if let Some(problem) = role_problem(subgroup.role, &found.op) {
                    report
                        .organization
                        .push(format!("subgroup `{}`: claim {claim} (`{}`): {problem}", subgroup.title, found.op));
                }
            }
        }
    }

    /// Each claim is in exactly one subgroup of its group (when the agent set subgroups).
    fn one_subgroup_for_each_claim(&mut self) {
        let (set, report) = (self.set, &mut *self.report);
        for group in &set.groups {
            let subgroups: Vec<&Subgroup> = set.subgroups.iter().filter(|s| s.group == group.id).collect();
            if subgroups.is_empty() {
                continue;
            }
            for step in set.steps.iter().filter(|step| group.steps.contains(&step.index)) {
                for claim in &step.claims {
                    let count = subgroups.iter().filter(|s| s.claims.contains(&claim.id)).count();
                    if count != 1 {
                        report.organization.push(format!(
                            "claim {} is in {count} subgroups of group {}; it must be in exactly one",
                            claim.id, group.id
                        ));
                    }
                }
            }
        }
    }
}

/// The problem of a claim with the op `op` in a group of the kind `kind`. A property claim
/// changes no code, so it fits in every group.
fn kind_problem(kind: GroupKind, op: &str) -> Option<&'static str> {
    let info = ops::op(op);
    if info.is_some_and(|i| i.kind == semilla_core::OpKind::Property) {
        return None;
    }
    // A group kind is a label (design 35): no rule compares it with a category or with
    // a compare result.
    match kind {
        // A call site update can be any expression op; statement ops add new control flow.
        GroupKind::Api => (!info.is_some_and(|i| matches!(i.level, OpLevel::Item | OpLevel::Expression) || i.role == Role::Propagation))
            .then_some("an api group can contain only claims of item-level ops and of expression-level ops"),
        GroupKind::Deps => (!info.is_some_and(|i| i.level == OpLevel::File || i.role == Role::Propagation))
            .then_some("a deps group can contain only call site claims (the manifest changes are facts)"),
        // Checked below with the test items.
        GroupKind::Refactor
        | GroupKind::Rename
        | GroupKind::Move
        | GroupKind::Tests
        | GroupKind::Fix
        | GroupKind::Feature
        | GroupKind::Behavior
        | GroupKind::Change => None,
    }
}

/// The problem of a claim with the op `op` in a subgroup of the role `role`. A property claim
/// fits in every subgroup.
fn role_problem(role: Role, op: &str) -> Option<&'static str> {
    let info = ops::op(op);
    if info.is_some_and(|i| i.kind == semilla_core::OpKind::Property) {
        return None;
    }
    match role {
        Role::Docs => (op != "edit-doc").then_some("a Docs subgroup can contain only `edit-doc` claims"),
        Role::Propagation => (!info.is_some_and(|i| i.role == Role::Propagation || i.level == OpLevel::Expression))
            .then_some("a Propagation subgroup can contain only call site claims: expression claims and rewrites"),
        Role::Interface => (!info.is_some_and(|i| i.level == OpLevel::Item)).then_some("an Interface subgroup can contain only item claims"),
        Role::Config => (!info.is_some_and(|i| i.level == OpLevel::File)).then_some("a Config subgroup can contain only file claims"),
        Role::Mechanical | Role::Tests | Role::Core | Role::Custom => None,
    }
}

/// The open or folded state of a subgroup: its contents decide, not its label.
#[must_use]
pub fn is_open(subgroup: &Subgroup, steps: &[StepReport]) -> bool {
    // No result folds a subgroup (design 35): a subgroup with a claim is open.
    let _ = steps;
    !subgroup.claims.is_empty()
}

/// Checks the test rule of `tests` groups: all claims are on test items.
pub fn check_test_groups(set: &ChangeSet, test_items: &BTreeSet<String>, report: &mut Report) {
    for group in set.groups.iter().filter(|g| g.kind == GroupKind::Tests) {
        for step in set.steps.iter().filter(|s| group.steps.contains(&s.index)) {
            for claim in &step.claims {
                let on_test = claim.at.as_ref().is_some_and(|at| test_items.contains(&at.item));
                if !on_test {
                    report.organization.push(format!(
                        "group {}: claim {} is not on test code; a tests group can contain only test code",
                        group.id, claim.id
                    ));
                }
            }
        }
    }
}

/// Keeps the agent's subgroups of a group, and puts each claim that no subgroup has into the
/// subgroup of its suggested role. The engine marks these claims as new (design 6.3, rule 5).
///
/// # Panics
/// Does not panic: the subgroup list is not empty after the push.
pub fn place_new_claims(set: &mut ChangeSet, group_id: &str, test_items: &BTreeSet<String>) {
    if !set.subgroups.iter().any(|s| s.group == group_id) {
        return;
    }
    let Some(group) = set.groups.iter().find(|g| g.id == group_id).cloned() else {
        return;
    };
    let loose: Vec<String> = set
        .steps
        .iter()
        .filter(|step| group.steps.contains(&step.index))
        .flat_map(|step| step.claims.iter().map(|claim| claim.id.clone()))
        .filter(|id| !set.subgroups.iter().any(|s| s.group == group_id && s.claims.contains(id)))
        .collect();
    for id in loose {
        let role = suggested_role(set, &id, None, test_items);
        let position = set.subgroups.iter().position(|s| s.group == group_id && s.role == role);
        let subgroup = if let Some(position) = position {
            &mut set.subgroups[position]
        } else {
            set.subgroups.push(Subgroup {
                id: format!(
                    "{group_id}:{}",
                    serde_json::to_value(role)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default()
                ),
                group: group_id.to_string(),
                role,
                title: role_title(role).to_string(),
                why: String::new(),
                claims: Vec::new(),
                edited: false,
                new_claims: Vec::new(),
            });
            set.subgroups.last_mut().unwrap()
        };
        subgroup.claims.push(id.clone());
        subgroup.new_claims.push(id);
    }
}
