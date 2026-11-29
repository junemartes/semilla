//! The host packages of a tree from `cargo metadata`: the checksums of the lock file, the
//! packages with their keys and targets, and the edges that a build of the host side follows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::HostInfo;

/// The text of the member `key` of a JSON object, or an empty text.
pub(super) fn text_of(value: &serde_json::Value, key: &str) -> String {
    value.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

/// The path relative to the workspace root, with `/` between the parts. A path outside the root
/// gives `None`.
pub(super) fn relative_to(root: &str, path: &str) -> Option<String> {
    Path::new(path)
        .strip_prefix(root)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
}

/// The checksum of each registry package, from the lock file.
pub(super) fn lock_checksums(lock: Option<&str>) -> BTreeMap<String, String> {
    let mut checksums: BTreeMap<String, String> = BTreeMap::new();
    if let Some(lock) = lock.and_then(|text| text.parse::<toml::Table>().ok()) {
        for package in lock.get("package").and_then(|p| p.as_array()).into_iter().flatten() {
            let field = |key: &str| package.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
            if package.get("checksum").is_some() {
                checksums.insert(format!("{} {} {}", field("name"), field("version"), field("source")), field("checksum"));
            }
        }
    }
    checksums
}

/// The key, the folder in the tree, and the target lists of each package of `cargo metadata`,
/// by its id.
#[derive(Default)]
pub(super) struct PackageScan {
    pub(super) keys: BTreeMap<String, String>,
    pub(super) folders: BTreeMap<String, String>,
    /// The packages that start the host set: each proc-macro package (and later each build
    /// dependency of a package with a build script).
    pub(super) seeds: Vec<String>,
    pub(super) with_script: BTreeSet<String>,
    pub(super) roots: BTreeMap<String, Vec<String>>,
}

impl PackageScan {
    /// Reads the packages; a package outside the tree goes to `info.outside`, and each build
    /// script to `info.scripts`.
    pub(super) fn of(packages: &[serde_json::Value], root: &str, info: &mut HostInfo) -> PackageScan {
        let mut scan = PackageScan::default();
        for package in packages {
            let id = text_of(package, "id");
            let manifest = text_of(package, "manifest_path");
            let source = package.get("source").and_then(|s| s.as_str());
            let folder = Path::new(&manifest).parent().map_or_default(|dir| dir.to_string_lossy().into_owned());
            let key = match source {
                Some(source) => format!("{} {} {source}", text_of(package, "name"), text_of(package, "version")),
                None => {
                    if let Some(dir) = relative_to(root, &folder) {
                        scan.folders.insert(id.clone(), dir.clone());
                        format!("{} {} path:{dir}", text_of(package, "name"), text_of(package, "version"))
                    } else {
                        info.outside.push(format!("{} ({folder})", text_of(package, "name")));
                        format!("{} {} outside:{folder}", text_of(package, "name"), text_of(package, "version"))
                    }
                }
            };
            for target in package.get("targets").and_then(|t| t.as_array()).into_iter().flatten() {
                let kinds: Vec<&str> = target
                    .get("kind")
                    .and_then(|k| k.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|k| k.as_str())
                    .collect();
                let file = text_of(target, "src_path");
                if kinds.contains(&"proc-macro") {
                    scan.seeds.push(id.clone());
                }
                if kinds.contains(&"custom-build") {
                    scan.with_script.insert(id.clone());
                    let path = Path::new(&file)
                        .strip_prefix(&folder)
                        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                        .unwrap_or(file.clone());
                    info.scripts.insert(key.clone(), path);
                }
                if let Some(file) = relative_to(root, &file).filter(|_| source.is_none()) {
                    scan.roots.entry(id.clone()).or_default().push(file);
                }
            }
            scan.keys.insert(id, key);
        }
        scan
    }
}

/// The edges of the graph that a build of the host side follows, and the features of each node.
/// A build dependency of a package with a build script goes to `seeds`.
pub(super) fn host_edges(
    nodes: &[serde_json::Value],
    with_script: &BTreeSet<String>,
    seeds: &mut Vec<String>,
) -> (BTreeMap<String, Vec<String>>, BTreeMap<String, Vec<String>>) {
    // The edges of the graph that a build of the host side follows: the normal dependencies
    // and the build dependencies. A graph with no dependency kinds gives each edge.
    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut features: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in nodes {
        let id = text_of(node, "id");
        let mut list: Vec<String> = node
            .get("features")
            .and_then(|f| f.as_array())
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect();
        list.sort();
        features.insert(id.clone(), list);
        for dep in node.get("deps").and_then(|d| d.as_array()).into_iter().flatten() {
            let kinds: Option<Vec<Option<&str>>> = dep
                .get("dep_kinds")
                .and_then(|k| k.as_array())
                .map(|kinds| kinds.iter().map(|kind| kind.get("kind").and_then(|k| k.as_str())).collect());
            let package = text_of(dep, "pkg");
            let (build, normal) = match &kinds {
                Some(kinds) => (kinds.contains(&Some("build")), kinds.contains(&None)),
                None => (true, true),
            };
            // The build dependency of a package with a build script is a host package.
            if build && with_script.contains(&id) {
                seeds.push(package.clone());
            }
            if build || normal {
                edges.entry(id.clone()).or_default().push(package);
            }
        }
    }
    (edges, features)
}
