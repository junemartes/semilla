//! The tests of [`super::changed_build_code`], one method for each test: the configuration
//! files, the build scripts, the host packages, the files of the host packages, and the allow
//! list of the other files.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use super::{
    CONFIG_FILE, CONFIG_NAME, GraphFailure, HOST_FILE, HostInfo, Part, Side, feature_change, first_line, is_manifest_or_lock, is_plain_manifest_key,
    short_key,
};

/// The changed paths between two sides, and the parts of build code found so far.
pub(super) struct BuildScan<'s, 'a> {
    pub(super) base: &'s Side<'a>,
    pub(super) tree: &'s Side<'a>,
    pub(super) changed: Vec<&'s str>,
    pub(super) parts: Vec<Part>,
}

/// The host packages of the two sides.
pub(super) struct Hosts {
    pub(super) base: HostInfo,
    pub(super) tree: HostInfo,
}

impl<'s, 'a> BuildScan<'s, 'a> {
    /// The scan of the paths that differ between `base` and `tree`, with no part.
    pub(super) fn new(base: &'s Side<'a>, tree: &'s Side<'a>) -> Self {
        let paths: BTreeSet<&String> = base.ws.files.keys().chain(tree.ws.files.keys()).collect();
        let changed: Vec<&str> = paths
            .into_iter()
            .filter(|path| base.ws.files.get(*path) != tree.ws.files.get(*path))
            .map(std::string::String::as_str)
            .collect();
        BuildScan {
            base,
            tree,
            changed,
            parts: Vec::new(),
        }
    }

    fn read(side: &Side, path: &str) -> String {
        std::fs::read_to_string(side.dir.join(path)).unwrap_or_default()
    }

    /// The text of each file of a list, on each side where the file exists.
    fn texts(&self, files: &BTreeSet<String>) -> Vec<String> {
        files
            .iter()
            .flat_map(|file| {
                [self.base, self.tree]
                    .into_iter()
                    .filter(|side| side.ws.files.contains_key(file))
                    .map(|side| Self::read(side, file))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// True if a text has the file name of `path`.
    fn names(texts: &[String], path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        texts.iter().any(|text| text.contains(&name))
    }

    /// Part 1: The configuration files, and each file whose name is in a configuration file.
    pub(super) fn config_parts(&mut self) {
        let is_config = semilla_syntax::datafiles::is_tool_config;
        let configs: BTreeSet<String> = self
            .base
            .ws
            .files
            .keys()
            .chain(self.tree.ws.files.keys())
            .filter(|path| is_config(path))
            .cloned()
            .collect();
        let config_texts = self.texts(&configs);
        for path in &self.changed {
            if is_config(path) {
                self.parts.push(Part::file(path, CONFIG_FILE));
            } else if Self::names(&config_texts, path) {
                self.parts.push(Part::other(path, CONFIG_NAME));
            }
        }
    }

    /// Part 2: The files of the build scripts, by the module trees of the two sides. Returns each
    /// file of a build script.
    pub(super) fn script_parts(&mut self) -> BTreeSet<String> {
        let (base, tree) = (self.base, self.tree);
        let script_of = |path: &str| {
            [tree, base]
                .into_iter()
                .find_map(|side| side.ws.code_files.get(path).filter(|code| code.is_build_script()))
        };
        let scripts: BTreeSet<String> = [base, tree]
            .into_iter()
            .flat_map(|side| {
                side.ws
                    .code_files
                    .iter()
                    .filter(|(_, code)| code.is_build_script())
                    .map(|(file, _)| file.clone())
            })
            .collect();
        for path in &self.changed {
            if let Some(code) = script_of(path) {
                self.parts.push(Part::file(path, format!("a file of {}", code.role())));
            }
        }
        scripts
    }

    /// Part 3: The host packages. The base tree is trusted, so its graph comes first. The tree gets
    /// a graph of its own only if a manifest or a lock file changed.
    pub(super) fn hosts(&self, mut full: impl FnMut(&Path) -> Result<HostInfo>) -> Result<Hosts, GraphFailure> {
        let host_base = match full(self.base.dir) {
            Ok(host) => host,
            Err(error) => {
                return Err(GraphFailure {
                    base: true,
                    line: first_line(&error),
                });
            }
        };
        let host_tree = if self.manifest_changed() {
            match full(self.tree.dir) {
                Ok(host) => host,
                Err(error) => {
                    return Err(GraphFailure {
                        base: false,
                        line: first_line(&error),
                    });
                }
            }
        } else {
            // Each manifest, each lock file, and each configuration file is equal, so the packages
            // and the explicit targets are equal too. A new default target is in a package folder.
            host_base.clone()
        };
        Ok(Hosts {
            base: host_base,
            tree: host_tree,
        })
    }

    pub(super) fn manifest_changed(&self) -> bool {
        self.changed.iter().any(|path| is_manifest_or_lock(path))
    }

    /// The differences of the host packages, of the build scripts, and of the manifest keys.
    pub(super) fn manifest_parts(&mut self, hosts: &Hosts) {
        let changed = &self.changed;
        let manifest = changed
            .iter()
            .find(|path| path.ends_with("Cargo.toml"))
            .or_else(|| changed.iter().find(|path| is_manifest_or_lock(path)))
            .copied()
            .unwrap_or(changed[0]);
        self.package_parts(manifest, hosts);
        self.manifest_key_parts();
    }

    /// The host packages and the build scripts that are new, removed, or other on the tree.
    fn package_parts(&mut self, manifest: &str, hosts: &Hosts) {
        let (host_base, host_tree, parts) = (&hosts.base, &hosts.tree, &mut self.parts);
        for (key, new) in &host_tree.packages {
            match host_base.packages.get(key) {
                None => parts.push(Part::other(manifest, format!("a new host package: {}", short_key(key)))),
                Some(old) if old.0 != new.0 => parts.push(Part::other(manifest, format!("another checksum of the host package {}", short_key(key)))),
                Some(old) if old.1 != new.1 => parts.push(Part::other(
                    manifest,
                    format!(
                        "other features of the host package {}: {}",
                        short_key(key),
                        feature_change(&old.1, &new.1)
                    ),
                )),
                Some(_) => {}
            }
        }
        for key in host_base.packages.keys().filter(|key| !host_tree.packages.contains_key(*key)) {
            parts.push(Part::other(manifest, format!("a removed host package: {}", short_key(key))));
        }
        let keys: BTreeSet<&String> = host_base.scripts.keys().chain(host_tree.scripts.keys()).collect();
        for key in keys {
            match (host_base.scripts.get(key), host_tree.scripts.get(key)) {
                (old, new) if old == new => {}
                (None, Some(new)) => parts.push(Part::other(manifest, format!("a new build script: `{new}` of {}", short_key(key)))),
                (Some(old), None) => parts.push(Part::other(manifest, format!("a removed build script: `{old}` of {}", short_key(key)))),
                (Some(old), Some(new)) => parts.push(Part::other(
                    manifest,
                    format!("another build script of {}: `{old}` → `{new}`", short_key(key)),
                )),
                _ => {}
            }
        }
        for package in &host_tree.outside {
            parts.push(Part::other(
                manifest,
                format!("Semilla cannot decide: the package {package} is outside the tree"),
            ));
        }
    }

    /// The keys of each changed manifest.
    fn manifest_key_parts(&mut self) {
        let (base, tree) = (self.base, self.tree);
        for path in self.changed.iter().filter(|path| path.ends_with("Cargo.toml")) {
            let old = base.ws.files.contains_key(*path).then(|| Self::read(base, path));
            let new = tree.ws.files.contains_key(*path).then(|| Self::read(tree, path));
            match semilla_syntax::datafiles::key_changes(path, old.as_deref(), new.as_deref()) {
                None => self.parts.push(Part::other(path, "Semilla cannot decide: the manifest does not parse")),
                Some(found_parts) => {
                    for change in found_parts.iter().filter(|change| !is_plain_manifest_key(&change.key)) {
                        self.parts.push(Part::other(
                            path,
                            format!("the manifest key `{}` is not on the list of keys that name no program", change.key),
                        ));
                    }
                }
            }
        }
    }

    /// The paths of the parts found so far.
    fn known(&self) -> BTreeSet<String> {
        self.parts.iter().map(|part| part.path.clone()).collect()
    }

    /// Part 4: The files of the host packages of the tree: each file in the folder of a host package,
    /// and each file of the module tree of a host target, on the two sides. Returns each file of
    /// the module tree of a host target.
    pub(super) fn host_file_parts(&mut self, hosts: &Hosts) -> BTreeSet<String> {
        let (base, tree) = (self.base, self.tree);
        let mut host_files: BTreeSet<String> = BTreeSet::new();
        for (side, roots) in [(base, &hosts.base.roots), (tree, &hosts.base.roots), (tree, &hosts.tree.roots)] {
            for root in roots {
                host_files.extend(semilla_syntax::load::module_files(side.dir, &side.dir.join(root)));
            }
        }
        let in_host_folder = |path: &str| {
            [&hosts.base, &hosts.tree]
                .into_iter()
                .any(|host| host.package_of(path).is_some_and(|(_, is_host)| is_host))
        };
        let known = self.known();
        for path in self.changed.iter().filter(|path| !known.contains(**path)) {
            if in_host_folder(path) || host_files.contains(*path) {
                self.parts.push(Part::file(path, HOST_FILE));
            }
        }
        host_files
    }

    /// The kinds of build code on one side.
    fn build_code_kinds(side: &Side, host: &HostInfo) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        if side.ws.code_files.values().any(semilla_syntax::CodeFile::is_build_script) {
            kinds.push("a build script");
        }
        if host.dirs.values().any(|is_host| *is_host) {
            kinds.push("a host package");
        }
        if side.ws.files.keys().any(|path| semilla_syntax::datafiles::is_tool_config(path)) {
            kinds.push("a cargo or rustup configuration file");
        }
        kinds
    }

    /// The files of build code: the build scripts, the files of the host targets, and each Rust
    /// file and manifest in the folder of a host package.
    fn code_files(&self, hosts: &Hosts, scripts: BTreeSet<String>, host_files: &BTreeSet<String>) -> BTreeSet<String> {
        let mut code_files = scripts;
        code_files.extend(host_files.iter().cloned());
        for dir in [&hosts.base, &hosts.tree]
            .into_iter()
            .flat_map(|host| host.dirs.iter().filter(|(_, is_host)| **is_host).map(|(dir, _)| dir.clone()))
        {
            let inside = |path: &&String| dir.is_empty() || path.strip_prefix(dir.as_str()).is_some_and(|rest| rest.starts_with('/'));
            code_files.extend(
                self.base
                    .ws
                    .files
                    .keys()
                    .chain(self.tree.ws.files.keys())
                    .filter(inside)
                    .filter(|path| path.as_bytes().ends_with(b".rs") || path.ends_with("Cargo.toml"))
                    .cloned(),
            );
        }
        code_files
    }

    /// Part 5: Each other changed path must be on the allow list.
    pub(super) fn other_parts(&mut self, hosts: &Hosts, scripts: BTreeSet<String>, host_files: &BTreeSet<String>) {
        let (base, tree) = (self.base, self.tree);
        let mut in_tree = Self::build_code_kinds(base, &hosts.base);
        for kind in Self::build_code_kinds(tree, &hosts.tree) {
            if !in_tree.contains(&kind) {
                in_tree.push(kind);
            }
        }
        let code_texts = self.texts(&self.code_files(hosts, scripts, host_files));
        let known = self.known();
        for path in self.changed.iter().filter(|path| !known.contains(**path)) {
            let link = [base, tree].into_iter().any(|side| {
                side.ws
                    .files
                    .get(*path)
                    .is_some_and(|entry| entry.mode != "100644" && entry.mode != "100755")
            });
            let owned = |side: &Side| side.ws.parsed_files.contains(*path) || side.ws.code_files.contains_key(*path);
            let exists = |side: &Side| side.ws.files.contains_key(*path);
            // (a) Rust code of a target on each side where the file exists.
            if !link && [base, tree].into_iter().all(|side| !exists(side) || owned(side)) {
                continue;
            }
            // (c) The comparison above found no difference for this manifest or lock file.
            if !link && is_manifest_or_lock(path) {
                continue;
            }
            // (b) A neutral file, if no build code has its name.
            if !link && semilla_syntax::datafiles::is_inert_file(path) {
                if Self::names(&code_texts, path) {
                    self.parts.push(Part::other(path, "build code of the tree has this file name"));
                }
                continue;
            }
            // (d) Each other file, if the trees have no build code.
            if !in_tree.is_empty() {
                self.parts.push(Part::other(
                    path,
                    format!("the tree has {}, and build code can read or run this file", in_tree.join(" and ")),
                ));
            }
        }
    }
}
