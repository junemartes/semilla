//! The note of the build configurations of the body checks of a change set.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::report::ConfigNote;
use semilla_core::{ChangeSet, Step};
use semilla_syntax::Workspace;

use crate::oracle::StepConfigs;

/// The build configurations of the body checks, keyed by the two trees of a step.
type StepLog = BTreeMap<(String, String), StepConfigs>;

/// The parts of the note that the steps of a change set add, one step after the other.
struct NoteParts<'a> {
    trees: &'a BTreeMap<String, std::sync::Arc<Workspace>>,
    others: &'a BTreeMap<usize, Vec<semilla_verify::OtherConfig>>,
    note: ConfigNote,
    found: bool,
    conditions: BTreeSet<String>,
    features_off: BTreeSet<String>,
    /// A configuration is in the checked list only if each compared step has it.
    order: Vec<String>,
    count: BTreeMap<String, usize>,
    compared: usize,
}

/// The short text of `status` (brief 5f, D2): one line for each step, then the result line.
/// A line that makes the result not accepted stays, because the agent must correct it.
/// `status --verbose` prints the facts.
/// The build configurations of the body checks of a change set (design 8.12; batch 5s, B1),
/// from the log of the oracle. `None` if no step has a body check.
pub(super) fn config_note(
    set: &ChangeSet,
    log: &crate::oracle::ConfigLog,
    trees: &BTreeMap<String, std::sync::Arc<Workspace>>,
    others: &BTreeMap<usize, Vec<semilla_verify::OtherConfig>>,
) -> Option<ConfigNote> {
    let log = log.lock().ok()?;
    let mut parts = NoteParts {
        trees,
        others,
        note: ConfigNote::default(),
        found: false,
        conditions: BTreeSet::new(),
        features_off: BTreeSet::new(),
        order: Vec::new(),
        count: BTreeMap::new(),
        compared: 0,
    };
    for step in &set.steps {
        let Some(configs) = log.get(&(step.tree_before.clone(), step.tree_after.clone())) else {
            continue;
        };
        parts.add_step(step, configs);
    }
    parts.finish(set, &log)
}

impl NoteParts<'_> {
    /// Adds the configurations of one compared step.
    fn add_step(&mut self, step: &Step, configs: &StepConfigs) {
        self.found = true;
        self.compared += 1;
        self.note.partial |= configs.partial;
        if self.note.target.is_empty() {
            self.note.target.clone_from(&configs.target);
        }
        self.add_checked(step, configs);
        self.add_same(step, configs);
        self.add_gaps(step, configs);
        if let (Some(before), Some(after)) = (self.trees.get(&step.tree_before), self.trees.get(&step.tree_after)) {
            let cover = semilla_verify::cfgcond::Cover::new(&[(before, &configs.truth[0]), (after, &configs.truth[1])]);
            self.conditions
                .extend(cover.not_covered.iter().map(|text| semilla_verify::cfgcond::show(text)));
            if let Some(others) = self.others.get(&step.index) {
                for (text, check) in semilla_verify::cfgcond::other_state_options(&cover.not_covered, &configs.truth, others) {
                    self.note.condition_checks.entry(text).or_insert(check);
                }
            }
            // [R77.3-8] The features of each built package that no checked configuration of the
            // tree after the step enables (the true `feature` atoms of the compiler, by unit).
            if configs.truth[1].iter().all(|truth| truth.known) {
                self.add_features_off(step, after, configs);
            }
        }
    }

    /// Counts the checked configurations of the step, and adds the ones that Semilla added.
    fn add_checked(&mut self, step: &Step, configs: &StepConfigs) {
        for name in &configs.checked {
            if !self.order.contains(name) {
                self.order.push(name.clone());
            }
            *self.count.entry(name.clone()).or_default() += 1;
            // A configuration that Semilla added for a proof of this step (batch 5u, part C).
            if configs.added.contains(name) {
                match self.note.added.iter_mut().find(|added| added.name == *name) {
                    Some(added) => added.steps.push(step.index),
                    None => self.note.added.push(semilla_core::report::ConfigAdded {
                        name: name.clone(),
                        steps: vec![step.index],
                    }),
                }
            }
        }
    }

    /// Adds the configurations of the step that are the same as an other configuration.
    fn add_same(&mut self, step: &Step, configs: &StepConfigs) {
        for (name, same_as) in &configs.same {
            match self.note.same.iter_mut().find(|same| same.name == *name && same.same_as == *same_as) {
                Some(same) => same.steps.push(step.index),
                None => self.note.same.push(semilla_core::report::ConfigSame {
                    name: name.clone(),
                    same_as: same_as.clone(),
                    steps: vec![step.index],
                }),
            }
        }
    }

    /// Adds the configurations of the step that the check could not use.
    fn add_gaps(&mut self, step: &Step, configs: &StepConfigs) {
        for (name, cause) in &configs.not_checked {
            // One entry for a name and a kind of cause: it keeps the error text of the first step.
            let new = semilla_core::report::ConfigGap {
                name: name.clone(),
                cause: cause.clone(),
                steps: vec![step.index],
            };
            match self
                .note
                .not_checked
                .iter_mut()
                .find(|gap| gap.name == new.name && gap.kind() == new.kind())
            {
                Some(gap) => gap.steps.push(step.index),
                None => self.note.not_checked.push(new),
            }
        }
    }

    /// Adds the features of each built package of the tree after the step that no checked
    /// configuration enables.
    fn add_features_off(&mut self, step: &Step, after: &Workspace, configs: &StepConfigs) {
        let mut enabled: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for unit in configs.truth[1].iter().flat_map(|truth| &truth.units) {
            let on = enabled.entry(unit.package.as_str()).or_default();
            on.extend(
                unit.cfg
                    .iter()
                    .filter_map(|atom| atom.strip_prefix("feature=").map(|name| name.trim_matches('"').to_string())),
            );
        }
        for (package, on) in &enabled {
            let manifest = if package.is_empty() {
                "Cargo.toml".to_string()
            } else {
                format!("{package}/Cargo.toml")
            };
            let Some(table) = after.other_files.get(&manifest).and_then(|text| text.parse::<toml::Table>().ok()) else {
                continue;
            };
            let name = table
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(|name| name.as_str())
                .unwrap_or(package)
                .to_string();
            let features = table
                .get("features")
                .and_then(|features| features.as_table())
                .map_or_default(|features| features.keys().cloned().collect::<Vec<_>>());
            for feature in features.into_iter().filter(|feature| feature != "default" && !on.contains(feature)) {
                self.add_feature_off(step, package, &name, &feature);
            }
        }
    }

    /// Adds one feature that no checked configuration enables, with the option of a
    /// configuration outside the list that turns it on.
    fn add_feature_off(&mut self, step: &Step, package: &str, name: &str, feature: &str) {
        // [R85.4-4] The option of a configuration outside the list that turns the feature on.
        let first = format!("--features {feature}");
        let found = self.others.get(&step.index).and_then(|list| {
            list.iter()
                .filter(|other| other.option == first)
                .chain(list.iter())
                .find(|other| other.states[1].get(package).is_some_and(|state| state.contains(feature)))
        });
        if let Some(other) = found {
            self.note
                .feature_checks
                .entry(format!("{name}/{feature}"))
                .or_insert_with(|| other.option.clone());
        }
        self.features_off.insert(format!("{name}/{feature}"));
    }

    /// The note, after the last step. `None` if no step has a body check.
    fn finish(mut self, set: &ChangeSet, log: &StepLog) -> Option<ConfigNote> {
        let compared = self.compared;
        // Batch 5y, C4.4. A configuration of the default list that only some steps have: the
        // output names it with its steps. Before, no output of the reviewer had it.
        for name in self
            .order
            .iter()
            .filter(|name| self.count.get(*name) != Some(&compared) && !self.note.added.iter().any(|added| added.name == **name))
        {
            let steps = set
                .steps
                .iter()
                .filter(|step| {
                    log.get(&(step.tree_before.clone(), step.tree_after.clone()))
                        .is_some_and(|configs| configs.checked.contains(name))
                })
                .map(|step| step.index)
                .collect();
            self.note.in_steps.push(semilla_core::report::ConfigAdded { name: name.clone(), steps });
        }
        let count = &self.count;
        self.note.checked = self.order.into_iter().filter(|name| count.get(name) == Some(&compared)).collect();
        // An added configuration of each compared step needs no step list.
        for added in self.note.added.iter_mut().filter(|added| added.steps.len() == compared) {
            added.steps.clear();
        }
        self.note.not_covered = self.conditions.into_iter().collect();
        self.note.features_not_checked = self.features_off.into_iter().collect();
        self.found.then_some(self.note)
    }
}
