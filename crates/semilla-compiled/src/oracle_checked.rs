//! The checked configurations of a step: the memo of the step, the results of the builds of
//! the list, and the error when no configuration builds.

use semilla_core::Step;
use semilla_host::cargo::Configuration;

use super::{NormalOracle, StepConfigs};

impl NormalOracle {
    /// The checked configurations of a step that the memo has. The data of the step goes to the
    /// log of the oracle.
    pub(super) fn known_checked(&self, key: &(String, String)) -> Option<Vec<Configuration>> {
        let (checked, log) = self
            .memos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .checked
            .get(key)
            .cloned()?;
        if let Ok(mut all) = self.log.lock() {
            all.insert(key.clone(), log);
        }
        Some(checked)
    }

    /// The checked configurations of the builds: a configuration that does not build with each
    /// target, but whose smaller build is good, is checked narrowed. Each result goes to `log`.
    pub(super) fn record_checked(
        &self,
        step: &Step,
        listed: Vec<Configuration>,
        built: Vec<Option<String>>,
        smaller: &mut impl Iterator<Item = Option<String>>,
        log: &mut StepConfigs,
    ) -> Vec<Configuration> {
        let mut checked = Vec::new();
        for (config, error) in listed.into_iter().zip(built) {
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
            let names: Vec<String> = self.full_configurations(&step.tree_before, &step.tree_after).map_or_default(|(list, _)| {
                list.iter()
                    .map(|config| format!("`{}`", config.name()))
                    .filter(|name| !log.not_checked.iter().any(|(gap, _)| format!("`{gap}`") == *name))
                    .collect()
            });
            return anyhow::anyhow!(
                "no configuration of the list of the step builds before the step ({}). To check another configuration, give `--configuration NAME`{} or `--configuration full`",
                causes.join("; "),
                if names.is_empty() {
                    String::new()
                } else {
                    format!(" (the other configurations: {})", names.join(", "))
                }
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
    /// units of the folders of each configuration of the list, with their
    /// name record. `None`: a folder of the tree is not complete, so the tree waits for
    /// its records. The configurations are the configurations of the list of the step (a build
    /// can still remove one that does not build: the folder of such a configuration is not
    /// complete, so the tree waits).
    ///
    /// [R112.2-9] A folder that a build of the background check makes now gives the units of
    /// the build when each unit has its name record (`crate::live`).
    pub(crate) fn stored_units(&self, step: &Step) -> [Option<Vec<semilla_verify::expand::ExpansionUnit>>; 2] {
        use crate::recstore::RecordStore as _;
        let configs: Vec<Configuration> = match self.list_of(step) {
            Ok(Some(list)) => self.configurations_of(&step.tree_before, &step.tree_after, &list).0,
            Ok(None) => self
                .full_configurations(&step.tree_before, &step.tree_after)
                .map_or_default(|(list, _)| list),
            Err(_) => Vec::new(),
        };
        let store = crate::recstore::store();
        [&step.tree_before, &step.tree_after].map(|tree| {
            let units: Option<Vec<Vec<_>>> = configs
                .iter()
                .map(|config| {
                    let (root, cache, _, name) = self.cache_folder(tree, "n0", config).ok()?;
                    if store.is_complete(&cache) {
                        return store.expansions(&cache).map(|units| units.to_vec());
                    }
                    crate::live::units(&root.join("build"), &name, tree)
                })
                .collect();
            units.filter(|units| !units.is_empty()).map(|units| units.concat())
        })
    }
}
