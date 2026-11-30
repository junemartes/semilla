//! The checked configurations of a step: the memo of the step, the builds of the list and of
//! the hint, and the error when no configuration builds.

use std::ops::ControlFlow;

use semilla_core::Step;
use semilla_normal::cargo::{Configuration, Features};

use super::{HINT_FILE, NormalOracle, StepConfigs, parse_hint};

/// The configurations of the list, then the configurations of the hint that the list does not
/// have (each in `dev` and in `release`).
pub(super) fn with_hint(configs: &[Configuration], hint: Vec<Features>) -> Vec<Configuration> {
    let mut all = configs.to_vec();
    for features in hint {
        all.extend(
            [false, true]
                .map(|release| Configuration::new(release, features.clone()))
                .into_iter()
                .filter(|config| !configs.contains(config)),
        );
    }
    all
}

impl NormalOracle {
    /// The feature selections that the verifier added for a proof in this step (batch 5u, part
    /// C), and the hint: only with the first builds of a step, and only with the full list. A
    /// step that the memo has breaks with its checked configurations, and its log goes to the
    /// log of the oracle.
    pub(super) fn added_and_hint(&self, key: &(String, String), full_list: bool) -> ControlFlow<Vec<Configuration>, (Vec<Features>, Vec<Features>)> {
        let key = key.clone();
        let mut state = self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let extra = state.selections.get(&key).cloned().unwrap_or_default();
        if let Some((_, _, checked, log)) = state.memo.iter().find(|(step, list, _, _)| *step == key && *list == extra) {
            if let Ok(mut all) = self.log.lock() {
                all.insert(key, log.clone());
            }
            return ControlFlow::Break(checked.clone());
        }
        // The hint: only with the first builds of a step, and only with the full list.
        let hint = if full_list && state.hinted.insert(key.clone()) {
            std::fs::read_to_string(self.repo.cache_dir().join(HINT_FILE)).map_or_default(|text| parse_hint(&text))
        } else {
            Vec::new()
        };
        ControlFlow::Continue((extra, hint))
    }

    /// The checked configurations of the builds: a configuration that does not build with each
    /// target, but whose smaller build is good, is checked narrowed. Each result goes to `log`.
    pub(super) fn record_checked(
        &self,
        step: &Step,
        listed: Vec<(Configuration, bool)>,
        built: Vec<Option<String>>,
        smaller: &mut impl Iterator<Item = Option<String>>,
        log: &mut StepConfigs,
    ) -> Vec<Configuration> {
        let mut checked = Vec::new();
        for ((config, added), error) in listed.into_iter().zip(built) {
            // The error of the smaller build is not in the output: the error of the build of
            // each target is the cause that the reader can repair.
            let (config, error) = match error {
                Some(error) => match smaller.next() {
                    Some(None) => (config.narrowed(), None),
                    _ => (config, Some(error)),
                },
                None => (config, None),
            };
            match error {
                None => {
                    log.checked.push(config.name());
                    if added {
                        log.added.push(config.name());
                    }
                    log.truth[0].push(self.truth(&step.tree_before, &config));
                    log.truth[1].push(self.truth(&step.tree_after, &config));
                    if log.target.is_empty() {
                        log.target = self.target(&step.tree_after, &config);
                    }
                    checked.push(config);
                }
                Some(cause) => log.not_checked.push((config.name(), cause)),
            }
        }
        checked
    }

    /// The error of a step in which no configuration builds.
    pub(super) fn none_checked(&self, step: &Step, partial: bool, log: &StepConfigs) -> anyhow::Error {
        if partial {
            // [R85.8-1] No configuration of the list of the step builds: the error names each
            // one with its cause, and gives the option that selects another one.
            let causes: Vec<String> = log.not_checked.iter().map(|(name, cause)| format!("`{name}`: {cause}")).collect();
            let names: Vec<String> = self
                .configurations_with(&step.tree_before, &step.tree_after, &[])
                .map_or_default(|(list, _)| {
                    list.into_iter()
                        .map(|(config, _)| format!("`{}`", config.name()))
                        .filter(|name| !log.not_checked.iter().any(|(gap, _)| format!("`{gap}`") == *name))
                        .collect()
                });
            let side = if self.after_commit {
                "before the step and after it"
            } else {
                "before the step"
            };
            return anyhow::anyhow!(
                "no configuration of the list of the step builds {side} ({}). To check another configuration, give `--configuration NAME`{} or `--configuration full`",
                causes.join("; "),
                if names.is_empty() {
                    String::new()
                } else {
                    format!(" (the other configurations: {})", names.join(", "))
                }
            );
        }
        if self.after_commit {
            // Design 62: no configuration builds on the two sides of the step. Each cause is in
            // the error of the step.
            let causes: Vec<String> = log.not_checked.iter().map(|(name, cause)| format!("`{name}`: {cause}")).collect();
            return anyhow::anyhow!(
                "no configuration of the default list builds before the step and after it ({})",
                causes.join("; ")
            );
        }
        // No configuration builds before the step: the error of the first one is the result.
        let config = Configuration::DEV;
        if let Err(error) = self.records_with(&step.tree_before, "n0", &config) {
            return error;
        }
        anyhow::anyhow!("no configuration of the default list builds before the step")
    }
}

impl NormalOracle {
    /// [R112.2-6] The unit records of the two trees of a step from the store, with no build: the
    /// units of the folders of each configuration of the list, with their front end record and
    /// their name record. `None`: a folder of the tree is not complete, so the tree waits for
    /// its records. The configurations are the configurations of the list of the step (a build
    /// can still remove one that does not build: the folder of such a configuration is not
    /// complete, so the tree waits).
    ///
    /// [R112.2-9] A folder that a build of the background check makes now gives the units of
    /// the build when each unit has its front end record (`crate::live`); the units of the tree
    /// have their name records only when each unit of each configuration has its name record.
    pub(crate) fn stored_units(&self, step: &Step) -> [Option<Vec<semilla_verify::expand::ExpansionUnit>>; 2] {
        use crate::recstore::RecordStore as _;
        let configs: Vec<Configuration> = match self.list_of(step) {
            Ok(Some(list)) => self.configurations_of(&step.tree_before, &step.tree_after, &list).0,
            Ok(None) => self
                .configurations_with(&step.tree_before, &step.tree_after, &[])
                .map_or_default(|(list, _)| list),
            Err(_) => Vec::new(),
        }
        .into_iter()
        .map(|(config, _)| config)
        .collect();
        let store = crate::recstore::store();
        [&step.tree_before, &step.tree_after].map(|tree| {
            crate::live::join(configs.iter().map(|config| {
                let (root, cache, _, name) = self.cache_folder(tree, "n0", config).ok()?;
                if store.is_complete(&cache) {
                    return store.expansions(&cache).map(|units| (units.to_vec(), true));
                }
                crate::live::units(&root.join("build"), &name, tree)
            }))
        })
    }
}
