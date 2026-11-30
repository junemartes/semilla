//! The typed output of `cargo metadata --format-version 1` (design 115). Cargo gives each
//! package of a tree, its targets with their kinds and editions, its feature table (with the
//! implicit feature of each optional dependency), its dependencies, and, with the dependency
//! graph, the features of each package for one feature selection. Semilla reads no manifest
//! text for these facts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The output of one `cargo metadata` run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoMetadata {
    /// Each package that cargo knows: the members, and with the dependency graph each
    /// dependency.
    pub packages: Vec<Package>,
    /// The package ID of each member of the workspace.
    pub workspace_members: Vec<String>,
    /// The folder of the root manifest of the workspace.
    pub workspace_root: String,
    /// The dependency graph. `None` for a run with `--no-deps`.
    #[serde(default)]
    pub resolve: Option<Resolve>,
}

/// One package of the metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// The package name, as the manifest writes it (`-` stays).
    pub name: String,
    /// The version.
    pub version: String,
    /// The package ID.
    pub id: String,
    /// The path of the manifest.
    pub manifest_path: String,
    /// The edition of the package.
    pub edition: String,
    /// The targets.
    pub targets: Vec<TargetMeta>,
    /// The feature table: each feature with the entries that it turns on. Cargo adds the
    /// implicit feature of each optional dependency.
    #[serde(default)]
    pub features: BTreeMap<String, Vec<String>>,
    /// The dependencies, as the manifest declares them.
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

/// One target of a package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetMeta {
    /// The target name. Cargo gives the name of a library with `_` for `-`.
    pub name: String,
    /// The kinds: `lib`, `rlib`, `proc-macro`, `bin`, `test`, `example`, `bench`,
    /// `custom-build`, and the other library kinds.
    pub kind: Vec<String>,
    /// The root file.
    pub src_path: String,
    /// The edition of the target.
    pub edition: String,
    /// The features that the target needs.
    #[serde(rename = "required-features", default)]
    pub required_features: Vec<String>,
}

/// One dependency declaration of a package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    /// The name of the package of the dependency.
    pub name: String,
    /// The version requirement.
    pub req: String,
    /// `None` for a normal dependency, else `dev` or `build`.
    #[serde(default)]
    pub kind: Option<String>,
    /// The name in the manifest, when it is not the package name.
    #[serde(default)]
    pub rename: Option<String>,
    /// True for an optional dependency.
    #[serde(default)]
    pub optional: bool,
    /// True when the default features of the dependency are on.
    #[serde(default)]
    pub uses_default_features: bool,
    /// The features that the declaration turns on.
    #[serde(default)]
    pub features: Vec<String>,
    /// The platform condition of the declaration.
    #[serde(default)]
    pub target: Option<String>,
    /// The folder of a `path` dependency.
    #[serde(default)]
    pub path: Option<String>,
}

/// The dependency graph of one feature selection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolve {
    /// One node for each package of the graph.
    pub nodes: Vec<Node>,
}

/// One package of the dependency graph.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// The package ID.
    pub id: String,
    /// The features of the package that the selection turns on.
    #[serde(default)]
    pub features: Vec<String>,
}

/// The features of each package of the graph for one feature selection, by package ID.
pub type FeatureState = BTreeMap<String, BTreeSet<String>>;

impl CargoMetadata {
    /// Reads the JSON output of `cargo metadata`.
    ///
    /// # Errors
    /// Returns an error when the text is not the output of `cargo metadata --format-version 1`.
    pub fn from_json(bytes: &[u8]) -> serde_json::Result<CargoMetadata> {
        serde_json::from_slice(bytes)
    }

    /// The record of a crate that Semilla writes itself: one member package `name` with one
    /// library target at `lib`. The manifest that Semilla writes names each of these facts.
    #[must_use]
    pub fn one_library(dir: &Path, name: &str, edition: &str, lib: &Path) -> CargoMetadata {
        let id = format!("path+file://{}#{name}@0.0.0", dir.display());
        CargoMetadata {
            packages: vec![Package {
                name: name.to_string(),
                version: "0.0.0".to_string(),
                id: id.clone(),
                manifest_path: dir.join("Cargo.toml").to_string_lossy().into_owned(),
                edition: edition.to_string(),
                targets: vec![TargetMeta {
                    name: name.to_string(),
                    kind: vec!["lib".to_string()],
                    src_path: lib.to_string_lossy().into_owned(),
                    edition: edition.to_string(),
                    required_features: Vec::new(),
                }],
                features: BTreeMap::new(),
                dependencies: Vec::new(),
            }],
            workspace_members: vec![id],
            workspace_root: dir.to_string_lossy().into_owned(),
            resolve: None,
        }
    }

    /// The members of the workspace, in the order of the package list.
    pub fn members(&self) -> impl Iterator<Item = &Package> {
        self.packages.iter().filter(|package| self.workspace_members.contains(&package.id))
    }

    /// The member with the package name `name`.
    #[must_use]
    pub fn member(&self, name: &str) -> Option<&Package> {
        self.members().find(|package| package.name == name)
    }

    /// The features of each package of the graph, by the package ID with no workspace root.
    /// `None` for a run with `--no-deps`.
    #[must_use]
    pub fn feature_state(&self) -> Option<FeatureState> {
        let resolve = self.resolve.as_ref()?;
        // The ID of a `path` package has the folder of the tree: the key has the folder below
        // the workspace root, so that two snapshots of one tree give one state.
        Some(
            resolve
                .nodes
                .iter()
                .map(|node| (node.id.replace(&self.workspace_root, ""), node.features.iter().cloned().collect()))
                .collect(),
        )
    }

    /// The features that the selection turns on for the member `name`. Empty with no graph.
    #[must_use]
    pub fn member_features(&self, name: &str) -> BTreeSet<String> {
        let Some(id) = self.member(name).map(|package| package.id.as_str()) else {
            return BTreeSet::new();
        };
        self.resolve
            .iter()
            .flat_map(|resolve| &resolve.nodes)
            .filter(|node| node.id == id)
            .flat_map(|node| node.features.iter().cloned())
            .collect()
    }

    /// The folder of each member below the workspace root (`""` for the root), with its name.
    #[must_use]
    pub fn member_folders(&self) -> BTreeMap<String, String> {
        let root = Path::new(&self.workspace_root);
        self.members()
            .map(|package| {
                let folder = package
                    .dir()
                    .strip_prefix(root)
                    .map_or_default(|folder| folder.to_string_lossy().replace('\\', "/"));
                (folder, package.name.clone())
            })
            .collect()
    }
}

impl TargetMeta {
    /// The kind of the target in an item path (design 56.1): `bin`, `test`, `example`, `bench`,
    /// or `custom-build`, and `lib` for each library kind (`lib`, `rlib`, `dylib`, `cdylib`,
    /// `staticlib`, `proc-macro`).
    #[must_use]
    pub fn path_kind(&self) -> &str {
        self.kind
            .first()
            .map(String::as_str)
            .filter(|kind| matches!(*kind, "bin" | "test" | "example" | "bench" | "custom-build"))
            .unwrap_or("lib")
    }
}

impl Package {
    /// The folder of the manifest.
    #[must_use]
    pub fn dir(&self) -> PathBuf {
        Path::new(&self.manifest_path).parent().map_or_default(Path::to_path_buf)
    }

    /// The crate name of the package: the name with `_` for `-` (the form of the item paths).
    #[must_use]
    pub fn crate_name(&self) -> String {
        self.name.replace('-', "_")
    }
}

#[cfg(test)]
mod tests {
    use super::CargoMetadata;

    /// [R115.1-1] The state of a selection is the feature list of each node of the graph of cargo,
    /// by the package ID with no workspace root.
    #[test]
    fn the_feature_state_is_the_graph_of_cargo() {
        let text = br#"{"packages":[{"name":"top-pkg","version":"0.1.0","id":"path+file:///w#top-pkg@0.1.0","manifest_path":"/w/Cargo.toml","edition":"2021","targets":[{"name":"top_pkg","kind":["proc-macro"],"src_path":"/w/src/lib.rs","edition":"2021"}],"features":{"default":["fast"],"fast":[],"m":["dep:m"]},"dependencies":[{"name":"m","req":"*","optional":true,"path":"/w/m"}]}],"workspace_members":["path+file:///w#top-pkg@0.1.0"],"workspace_root":"/w","resolve":{"nodes":[{"id":"path+file:///w#top-pkg@0.1.0","features":["default","fast"]}]}}"#;
        let metadata = CargoMetadata::from_json(text).unwrap();
        let state = metadata.feature_state().unwrap();
        assert_eq!(state.keys().collect::<Vec<_>>(), ["path+file://#top-pkg@0.1.0"]);
        // The graph turns on `default` and `fast`, not each entry of the table.
        assert_eq!(state["path+file://#top-pkg@0.1.0"].iter().collect::<Vec<_>>(), ["default", "fast"]);
        assert_eq!(metadata.member_features("top-pkg").into_iter().collect::<Vec<_>>(), ["default", "fast"]);
        assert_eq!(
            metadata.member_folders().into_iter().collect::<Vec<_>>(),
            [(String::new(), "top-pkg".to_string())]
        );
        // A `proc-macro` library is a library in an item path.
        assert_eq!(metadata.packages[0].targets[0].path_kind(), "lib");
        // With `--no-deps` cargo gives no graph.
        let no_graph = CargoMetadata { resolve: None, ..metadata };
        assert_eq!(no_graph.feature_state(), None);
    }
}
