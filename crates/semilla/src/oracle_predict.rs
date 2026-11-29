//! The predicted truth of a configuration that the list of a step does not check: its
//! candidates, the units with the feature atoms of the configuration, and the root files of the
//! targets that only this configuration builds.

use std::collections::{BTreeMap, BTreeSet};

use semilla_normal::cargo::{Configuration, Features};

use super::package_folders;

/// The configurations of the search for an option, in its order: one feature with `dev`,
/// `release`, one feature with `release`, no default features, each set of `feature-sets`, all
/// features. A checked configuration is not a candidate.
pub(super) fn candidates(features: &[String], sets: Vec<Vec<String>>, checked: &[Configuration]) -> Vec<Configuration> {
    let mut candidates: Vec<Configuration> = Vec::new();
    candidates.extend(
        features
            .iter()
            .map(|name| Configuration::new(false, Features::Listed(vec![name.clone()]))),
    );
    candidates.push(Configuration::new(true, Features::Default));
    candidates.extend(features.iter().map(|name| Configuration::new(true, Features::Listed(vec![name.clone()]))));
    candidates.extend([false, true].map(|release| Configuration::new(release, Features::NoDefault)));
    for set in sets.into_iter().filter(|set| !set.is_empty()) {
        candidates.extend([false, true].map(|release| Configuration::new(release, Features::Listed(set.clone()))));
    }
    candidates.extend([false, true].map(|release| Configuration::new(release, Features::All)));
    let names: Vec<String> = checked.iter().map(semilla_normal::Configuration::name).collect();
    candidates.retain(|config| !names.contains(&config.name()));
    candidates.dedup();
    candidates
}

/// The units of `truth` with the feature atoms of `config` (by the feature tables of the
/// manifests in `data`) and with `debug_assertions` on only for `dev`.
pub(super) fn predicted_truth(config: &Configuration, data: &serde_json::Value, truth: &semilla_verify::ConfigTruth) -> semilla_verify::ConfigTruth {
    let state = semilla_normal::cargo::feature_state(data, &config.features);
    let folders = package_folders(data);
    semilla_verify::ConfigTruth {
        name: config.name(),
        known: truth.known,
        units: truth
            .units
            .iter()
            .map(|unit| {
                let mut cfg: BTreeSet<String> = unit
                    .cfg
                    .iter()
                    .filter(|atom| !atom.starts_with("feature=") && *atom != "debug_assertions")
                    .cloned()
                    .collect();
                let on = folders.get(&unit.package).and_then(|name| state.get(name));
                cfg.extend(
                    on.into_iter()
                        .flatten()
                        .filter(|name| !name.contains([':', '/', '?']))
                        .map(|name| format!("feature=\"{name}\"")),
                );
                if !config.release {
                    cfg.insert("debug_assertions".to_string());
                }
                semilla_verify::Unit { cfg, ..unit.clone() }
            })
            .collect(),
    }
}

/// The root file of each target whose `required-features` `config` has and no checked
/// configuration has, relative to the workspace root of `data`.
pub(super) fn new_target_roots(config: &Configuration, checked: &[Configuration], data: &serde_json::Value) -> BTreeSet<String> {
    let mut roots = BTreeSet::new();
    let state = semilla_normal::cargo::feature_state(data, &config.features);
    let checked_states: Vec<_> = checked
        .iter()
        .map(|known| semilla_normal::cargo::feature_state(data, &known.features))
        .collect();
    let root = std::path::Path::new(data["workspace_root"].as_str().unwrap_or(""));
    for package in data["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or("");
        let has = |state: &BTreeMap<String, BTreeSet<String>>, target: &serde_json::Value| {
            target["required-features"].as_array().is_some_and(|list| {
                !list.is_empty()
                    && list
                        .iter()
                        .filter_map(|f| f.as_str())
                        .all(|feature| state.get(name).is_some_and(|on| on.contains(feature)))
            })
        };
        for target in package["targets"].as_array().into_iter().flatten() {
            if has(&state, target)
                && !checked_states.iter().any(|known| has(known, target))
                && let Some(path) = target["src_path"].as_str().and_then(|path| {
                    std::path::Path::new(path)
                        .strip_prefix(root)
                        .ok()
                        .map(|path| path.to_string_lossy().to_string())
                })
            {
                roots.insert(path);
            }
        }
    }
    roots
}
