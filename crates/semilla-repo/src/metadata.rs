//! The cargo metadata of a tree, stored by tree: the run of `cargo metadata` for the packages and
//! the targets of a tree, and the run with the dependency graph for one feature selection.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

/// The format key of a stored output of `cargo metadata` (R88.5-1): the JSON text.
const METADATA_FORMAT: &str = "semilla-metadata-2";

/// The key of a stored output of `cargo metadata` for a tree (design 115): the digest of what
/// cargo reads (the path of each entry, and the content of each manifest, of the lock file, of
/// each cargo configuration file, and of each tool chain file), the arguments of the run, and
/// the settings of the folder of the snapshots (the cargo configuration outside the tree, the
/// tool chain, the cargo home). A step that changes only the content of a source file has the
/// key of its base.
fn metadata_key(repo: &crate::git::Repo, tree: &str, run: &str) -> Result<String> {
    let mut text = String::new();
    for (path, entry) in repo.tree_entries(tree)? {
        let name = path.rsplit('/').next().unwrap_or(&path);
        let read = matches!(name, "Cargo.toml" | "Cargo.lock") || name.starts_with("rust-toolchain") || path.split('/').any(|part| part == ".cargo");
        text.push_str(&path);
        if read {
            text.push(' ');
            text.push_str(&entry.hash);
        }
        text.push('\n');
    }
    Ok(format!(
        "metadata {} {run} {}",
        crate::store::digest_text(text.as_bytes()),
        semilla_host::cargo::settings_key(&repo.cache_dir().join("snapshots"), None)
    ))
}

/// One stored run of `cargo metadata`: the output, or the features that cargo does not find.
#[derive(serde::Serialize, serde::Deserialize)]
enum StoredRun {
    Output(semilla_syntax::metadata::CargoMetadata),
    Missing(Vec<String>),
}

/// The result of `cargo metadata` with the dependency graph for one feature selection.
#[derive(Clone, Debug)]
pub enum Selected {
    /// The output of cargo.
    Graph(std::sync::Arc<semilla_syntax::metadata::CargoMetadata>),
    /// The features of the selection that cargo does not find in the tree.
    Missing(Vec<String>),
    /// A different error of cargo (for example a lock file that does not agree with the
    /// manifests, or a dependency that is not in the cargo cache). The build gives the error.
    Failed,
}

impl Selected {
    /// [R85.4-4] The features of each member for the selection by the folder of the member
    /// (the form of `semilla_verify::Unit::package`), from the dependency graph of cargo.
    /// Empty when cargo has no graph for the selection.
    #[must_use]
    pub fn by_folder(&self) -> BTreeMap<String, std::collections::BTreeSet<String>> {
        let Selected::Graph(metadata) = self else {
            return BTreeMap::new();
        };
        metadata
            .member_folders()
            .into_iter()
            .map(|(folder, name)| {
                let on = metadata.member_features(&name);
                (folder, on)
            })
            .collect()
    }

    /// The features of each package of the graph for the selection, or `None` when cargo has no
    /// graph for it.
    #[must_use]
    pub fn state(&self) -> Option<semilla_syntax::metadata::FeatureState> {
        match self {
            Selected::Graph(metadata) => metadata.feature_state(),
            _ => None,
        }
    }

    /// The features of the selection that cargo does not find in the tree. `None` when cargo
    /// fails for a different cause.
    #[must_use]
    pub fn missing(&self) -> Option<&[String]> {
        match self {
            Selected::Graph(_) => Some(&[]),
            Selected::Missing(names) => Some(names),
            Selected::Failed => None,
        }
    }
}

/// [R88.5-1] A run of `cargo metadata` for a tree from the store, else from cargo in the
/// snapshot of the tree; a result goes to the store. `graph`: the dependency graph for the
/// selection `features`; else `--no-deps`.
fn metadata_run(repo: &crate::git::Repo, tree: &str, graph: Option<&semilla_host::cargo::Features>) -> Result<StoredRun> {
    use crate::db::ContentStore as _;
    let run = graph.map_or_else(
        || "--no-deps".to_string(),
        |features| format!("graph {}", features.cargo_args().join(" ")),
    );
    let key = metadata_key(repo, tree, &run)?;
    let cache = repo.cache_dir();
    let store = crate::db::Contents;
    if let Some(found) = store
        .content(&cache, crate::db::Kind::Metadata, &key, METADATA_FORMAT)
        .and_then(|bytes| serde_json::from_slice::<StoredRun>(&bytes).ok())
    {
        return Ok(found);
    }
    let dir = repo.materialize(tree)?;
    let started = std::time::Instant::now();
    let output = match graph {
        Some(features) => semilla_host::cargo::cargo_metadata_full(&dir, &repo.store.private_path("metadata"), features),
        None => semilla_host::cargo::cargo_metadata(&dir),
    };
    crate::timing::timing("cargo metadata", started);
    let found = match output {
        Ok(value) => StoredRun::Output(serde_json::from_value(value).context("the output of `cargo metadata` has a different form")?),
        // A different error of cargo is not stored.
        Err(error) => StoredRun::Missing(error.downcast::<semilla_host::cargo::MissingFeatures>()?.names),
    };
    let _ = store.put_content(&cache, crate::db::Kind::Metadata, &key, METADATA_FORMAT, serde_json::to_vec(&found)?);
    Ok(found)
}

/// [R88.5-1] The `cargo metadata` output of a tree with the dependency graph for a feature
/// selection (design 115).
#[must_use]
pub fn selection_metadata(repo: &crate::git::Repo, tree: &str, features: &semilla_host::cargo::Features) -> Selected {
    match metadata_run(repo, tree, Some(features)) {
        Ok(StoredRun::Output(metadata)) => Selected::Graph(std::sync::Arc::new(metadata)),
        Ok(StoredRun::Missing(names)) => Selected::Missing(names),
        Err(_) => Selected::Failed,
    }
}

/// [R88.5-1] The `cargo metadata` output of a tree for its packages and targets (design 115):
/// the run with the dependency graph for the default features, which also has each `path`
/// package of the tree that is not a member. When cargo cannot make the graph (a lock file that
/// does not agree with the manifests, a dependency that is not in the cargo cache), the run with
/// `--no-deps` gives the members: the build of the step then stops with the cause. A tree whose
/// manifests cargo cannot read gives the error of cargo. A tree with no manifest at its root (a
/// repository of Python or JavaScript) has no package.
///
/// # Errors
/// Returns an error when git cannot read the tree, when cargo cannot read the manifests of the
/// tree, or when the output of cargo has a different form.
pub fn tree_metadata(repo: &crate::git::Repo, tree: &str) -> Result<semilla_syntax::metadata::CargoMetadata> {
    if !repo.has_manifest(tree)? {
        return Ok(semilla_syntax::metadata::CargoMetadata::default());
    }
    if let Ok(StoredRun::Output(metadata)) = metadata_run(repo, tree, Some(&semilla_host::cargo::Features::Default)) {
        return Ok(metadata);
    }
    match metadata_run(repo, tree, None)? {
        StoredRun::Output(metadata) => Ok(metadata),
        StoredRun::Missing(names) => anyhow::bail!("cargo does not find the features {}", names.join(", ")),
    }
}
