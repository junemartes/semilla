//! The predicted truth of a configuration that the list of a step does not check: its
//! candidates, the units with the feature atoms of the configuration, and the root files of the
//! targets that only this configuration builds.

use std::collections::BTreeSet;

use semilla_host::cargo::{Configuration, Features};
use semilla_syntax::metadata::CargoMetadata;

use semilla_repo::metadata::Selected;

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
    let names: Vec<String> = checked.iter().map(semilla_host::cargo::Configuration::name).collect();
    candidates.retain(|config| !names.contains(&config.name()));
    candidates.dedup();
    candidates
}

/// The units of `truth` with the feature atoms of `config` (the features of each member in the
/// dependency graph of cargo for the selection, design 115) and with `debug_assertions` on only
/// for `dev`. With no graph of cargo for the selection, the prediction has no units and is not
/// known.
pub(super) fn predicted_truth(config: &Configuration, selected: &Selected, truth: &semilla_verify::ConfigTruth) -> semilla_verify::ConfigTruth {
    if !matches!(selected, Selected::Graph(_)) {
        return semilla_verify::ConfigTruth {
            name: config.name(),
            known: false,
            units: Vec::new(),
        };
    }
    let state = selected.by_folder();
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
                cfg.extend(state.get(&unit.package).into_iter().flatten().map(|name| format!("feature=\"{name}\"")));
                if !config.release {
                    cfg.insert("debug_assertions".to_string());
                }
                semilla_verify::Unit { cfg, ..unit.clone() }
            })
            .collect(),
    }
}

/// The root file of each target of a member whose `required-features` the selection `selected`
/// turns on and no checked selection turns on, relative to the workspace root of `data`. The
/// features come from the dependency graph of cargo for each selection (design 115).
pub(super) fn new_target_roots(data: &CargoMetadata, selected: &Selected, checked: &[Selected]) -> BTreeSet<String> {
    let has = |selected: &Selected, package: &str, required: &[String]| {
        let Selected::Graph(graph) = selected else { return false };
        let on = graph.member_features(package);
        !required.is_empty() && required.iter().all(|feature| on.contains(feature))
    };
    let root = std::path::Path::new(&data.workspace_root);
    let mut roots = BTreeSet::new();
    for package in data.members() {
        for target in &package.targets {
            if has(selected, &package.name, &target.required_features)
                && !checked.iter().any(|known| has(known, &package.name, &target.required_features))
                && let Ok(path) = std::path::Path::new(&target.src_path).strip_prefix(root)
            {
                roots.insert(path.to_string_lossy().to_string());
            }
        }
    }
    roots
}
