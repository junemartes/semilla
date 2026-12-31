//! The group rules (design section 6.2) and the chain of the trees of a change set.

use semilla_core::{ChangeSet, Report};

use crate::Options;

pub use semilla_core::report::merge_kinds;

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

/// Checks the groups. Errors go to `report.organization`.
pub fn check(set: &ChangeSet, report: &mut Report, options: Options) {
    let mut check = Organization { set, report };
    check.groups_present(options);
    check.one_group_for_each_step();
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
}
