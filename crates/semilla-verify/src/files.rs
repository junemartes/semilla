//! The file facts and the manifest facts (design section 23).
//!
//! The diff of a file with no parsed Rust code determines its change. A TOML manifest (`Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`,
//! `rust-toolchain.toml`) gives one fact for each changed key. Any other file gives one fact:
//! added, removed, or changed.

use semilla_core::Fact;
use semilla_syntax::Workspace;

/// The descriptive package keys: they do not change the build.
const DESCRIPTIVE: &[&str] = &[
    "description",
    "authors",
    "license",
    "license-file",
    "repository",
    "readme",
    "keywords",
    "categories",
    "homepage",
    "documentation",
];

/// R65.3-5: the environment variable that cargo gives to the build for a package key
/// (`package.description` gives `CARGO_PKG_DESCRIPTION`), if a Rust file of the two trees names
/// it. Cargo gives the keys `name`, `version`, `authors`, `description`, `homepage`,
/// `repository`, `license`, `license-file`, `readme`, and `rust-version` so (a fact of the
/// tool); the rule makes the name of each key and needs no list: a key with no variable has no
/// text that names it. A proc macro can read a variable with no text in the workspace; the
/// compiled mode shows such a change as a changed expansion (R65.1-2).
pub fn package_key_reader(before: &Workspace, after: &Workspace, key: &str) -> Option<String> {
    let name = ["workspace.package.", "package."].iter().find_map(|table| key.strip_prefix(table))?;
    let name = name.split([':', '.']).next().unwrap_or(name);
    let variable = format!("CARGO_PKG_{}", name.to_ascii_uppercase().replace('-', "_"));
    [after, before]
        .iter()
        .flat_map(|ws| ws.rust_files.values())
        .any(|text| text.contains(&format!("\"{variable}\"")))
        .then_some(variable)
}

/// True if the manifest fact with this place (`FILE:key`) is a build input (brief 5f, B2): each
/// key change except a descriptive package key. `package.version` is a build input: it is a part
/// of the crate hash, so it can change the MIR of bodies with no edit.
#[must_use]
pub fn is_build_key(place: &str) -> bool {
    let key = place.split_once(':').map_or("", |(_, key)| key);
    for table in ["workspace.package", "package"] {
        if let Some(name) = key.strip_prefix(table).and_then(|rest| rest.strip_prefix('.')) {
            let name = name.split([':', '.']).next().unwrap_or(name);
            return !DESCRIPTIVE.contains(&name);
        }
    }
    true
}

/// The member crate whose build script has this file: the root file of the `custom-build`
/// target (cargo names it: `package.build`, else `build.rs`), a module file of the build script,
/// or a file that the build script includes with `include!`. The file name does not decide.
pub fn build_script_of(workspace: &Workspace, file: &str) -> Option<String> {
    workspace
        .code_files
        .get(file)
        .filter(|code| code.is_build_script() && !code.outside)
        .map(|code| code.package.clone())
}

/// True for the fact of a file mode change with no content change (batch 6a, B4; trial 9). A
/// file mode changes no body, so this fact is not the cause of a changed body.
pub(crate) fn is_mode_fact(before: &Workspace, after: &Workspace, fact: &Fact) -> bool {
    let Some(file) = fact.file.as_deref() else { return false };
    if fact.at.is_some() || fact.part != format!("{file}:") || !fact.description.starts_with(&format!("{file}: changed (mode ")) {
        return false;
    }
    let text = |ws: &Workspace| ws.other_files.get(file).or_else(|| ws.rust_files.get(file)).cloned();
    let (old, new) = (text(before), text(after));
    let entry = |ws: &Workspace| ws.files.get(file).map(|entry| entry.hash.clone());
    // A manifest with a key change has a fact for each key: its mode fact has only the mode.
    // A Rust file that the loader parses has a fact for each changed item.
    let parsed = before.parsed_files.contains(file) && after.parsed_files.contains(file);
    (entry(before) == entry(after) && old == new)
        || parsed
        || (semilla_syntax::datafiles::is_manifest(file) && semilla_syntax::datafiles::key_changes(file, old.as_deref(), new.as_deref()).is_some())
}
