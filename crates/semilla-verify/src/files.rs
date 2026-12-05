//! The file facts and the manifest facts (design section 23).
//!
//! The diff of a file with no parsed Rust code determines its change, so the agent writes no
//! claim. A TOML manifest (`Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`,
//! `rust-toolchain.toml`) gives one fact for each changed key. Any other file gives one fact:
//! added, removed, or changed.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::Fact;
use semilla_syntax::Workspace;

/// One changed key of a manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyChange {
    pub key: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// True for a file that Semilla reads as a TOML manifest. The legacy names `.cargo/config` and
/// `rust-toolchain` count as `.cargo/config.toml` and `rust-toolchain.toml`: cargo and rustup
/// still read them.
#[must_use]
pub fn is_manifest(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    matches!(name, "Cargo.toml" | "Cargo.lock") || is_tool_config(file)
}

/// True for a file that cargo or rustup reads as its configuration: each file under a `.cargo`
/// folder, and `rust-toolchain` or `rust-toolchain.toml` in each folder.
#[must_use]
pub fn is_tool_config(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    matches!(name, "rust-toolchain" | "rust-toolchain.toml") || file.starts_with(".cargo/") || file.contains("/.cargo/")
}

/// True for a file that no tool reads to build or to test (invariant I3: an allow list). Each
/// other file is in the spotlight. A `.gitignore` or a `.gitattributes` is not on the list: an
/// ignored file is not in the tree of the step, but cargo still reads it, and a git filter can
/// change the content of a checkout.
#[must_use]
pub fn is_inert_file(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    let lower = name.to_ascii_lowercase();
    let upper = name.to_ascii_uppercase();
    let extension = lower.rsplit_once('.').map_or("", |(_, e)| e);
    !is_tool_config(file)
        && (matches!(extension, "md" | "txt" | "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "bmp")
            || ["LICENSE", "COPYING", "NOTICE", "CHANGELOG", "AUTHORS"]
                .iter()
                .any(|prefix| upper.starts_with(prefix)))
}

/// The file text as a TOML table. A one-line `rust-toolchain` file that is not TOML is the
/// channel name (rustup reads it so).
fn parse_table(file: &str, text: &str) -> Option<toml::Table> {
    if let Ok(table) = text.parse::<toml::Table>() {
        return Some(table);
    }
    let name = file.rsplit('/').next().unwrap_or(file);
    let line = text.trim();
    (name == "rust-toolchain" && !line.is_empty() && !line.contains('\n')).then(|| {
        let mut toolchain = toml::Table::new();
        toolchain.insert("channel".into(), toml::Value::String(line.to_string()));
        let mut table = toml::Table::new();
        table.insert("toolchain".into(), toml::Value::Table(toolchain));
        table
    })
}

/// The change of a file content as text for the reviewer: a line diff with a size limit, or
/// "binary, N bytes".
#[must_use]
pub fn content_change(old: Option<&str>, new: Option<&str>, old_size: Option<u64>, new_size: Option<u64>) -> String {
    const MAX_LINES: usize = 40;
    let side = |text: Option<&str>, size: Option<u64>| match (text, size) {
        (None, Some(size)) => Some(format!("binary, {size} bytes")),
        (None, None) => None,
        (Some(text), _) => Some(format!("text, {} bytes", text.len())),
    };
    if (old.is_none() && old_size.is_some()) || (new.is_none() && new_size.is_some()) {
        return match (side(old, old_size), side(new, new_size)) {
            (Some(a), Some(b)) => format!("{a} → {b}"),
            (a, b) => a.or(b).unwrap_or_default(),
        };
    }
    let a: Vec<&str> = old.map_or_default(|t| t.lines().collect());
    let b: Vec<&str> = new.map_or_default(|t| t.lines().collect());
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut lines: Vec<String> = Vec::new();
    if prefix > 0 {
        lines.push(format!("@@ line {} @@", prefix + 1));
    }
    lines.extend(a[prefix..a.len() - suffix].iter().map(|l| format!("- {l}")));
    lines.extend(b[prefix..b.len() - suffix].iter().map(|l| format!("+ {l}")));
    if lines.len() > MAX_LINES {
        let more = lines.len() - MAX_LINES;
        lines.truncate(MAX_LINES);
        lines.push(format!("({more} more changed line(s) of the file: `git diff` shows them)"));
    }
    if lines.iter().all(|l| l.starts_with("@@")) {
        return "only the line ends or the final line break changed".into();
    }
    lines.join("\n")
}

/// The arrays whose order has no meaning: their elements are compared as a set.
fn is_set_array(key: &str) -> bool {
    matches!(key, "workspace.members" | "workspace.exclude" | "workspace.default-members")
        || key.starts_with("features.")
        || key.ends_with(".features")
}

fn flatten(prefix: &str, value: &toml::Value, out: &mut BTreeMap<String, String>) {
    match value {
        toml::Value::Table(table) => {
            if table.is_empty() && !prefix.is_empty() {
                out.insert(prefix.to_string(), "{}".into());
            }
            for (key, value) in table {
                let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(&path, value, out);
            }
        }
        toml::Value::Array(items) if is_set_array(prefix) => {
            if items.is_empty() {
                out.insert(prefix.to_string(), "[]".into());
            }
            for item in items {
                out.insert(format!("{prefix}: {item}"), "present".into());
            }
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

/// The changed keys of a TOML file, or `None` if a side does not parse. An empty list means that
/// only the format, the key order, or a comment changed.
#[must_use]
pub fn key_changes(file: &str, old: Option<&str>, new: Option<&str>) -> Option<Vec<KeyChange>> {
    let parse = |text: Option<&str>| -> Option<toml::Value> {
        match text {
            None => Some(toml::Value::Table(toml::map::Map::default())),
            Some(text) => parse_table(file, text).map(toml::Value::Table),
        }
    };
    let (old, new) = (parse(old)?, parse(new)?);
    if file.ends_with("Cargo.lock") {
        return Some(lock_changes(&old, &new));
    }
    let (mut a, mut b) = (BTreeMap::new(), BTreeMap::new());
    flatten("", &old, &mut a);
    flatten("", &new, &mut b);
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    Some(
        keys.into_iter()
            .filter(|key| a.get(*key) != b.get(*key))
            .map(|key| KeyChange {
                key: key.clone(),
                old: a.get(key).cloned(),
                new: b.get(key).cloned(),
            })
            .collect(),
    )
}

/// The package changes of a `Cargo.lock`: added, removed, a new version, or the same version with
/// a new source or checksum.
fn lock_changes(old: &toml::Value, new: &toml::Value) -> Vec<KeyChange> {
    let packages = |value: &toml::Value| -> BTreeMap<String, BTreeMap<String, String>> {
        let mut map: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for package in value.get("package").and_then(|p| p.as_array()).into_iter().flatten() {
            let field = |name: &str| package.get(name).and_then(|v| v.as_str()).unwrap_or("").to_string();
            map.entry(field("name"))
                .or_default()
                .insert(field("version"), format!("{} {}", field("source"), field("checksum")));
        }
        map
    };
    let (a, b) = (packages(old), packages(new));
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let mut changes = Vec::new();
    for name in names {
        let (old_versions, new_versions) = (a.get(name).cloned().unwrap_or_default(), b.get(name).cloned().unwrap_or_default());
        let gone: Vec<&String> = old_versions.keys().filter(|v| !new_versions.contains_key(*v)).collect();
        let added: Vec<&String> = new_versions.keys().filter(|v| !old_versions.contains_key(*v)).collect();
        if gone.len() == 1 && added.len() == 1 {
            changes.push(KeyChange {
                key: format!("package {name}"),
                old: Some(gone[0].clone()),
                new: Some(added[0].clone()),
            });
        } else {
            changes.extend(gone.iter().map(|v| KeyChange {
                key: format!("package {name}"),
                old: Some((*v).clone()),
                new: None,
            }));
            changes.extend(added.iter().map(|v| KeyChange {
                key: format!("package {name}"),
                old: None,
                new: Some((*v).clone()),
            }));
        }
        for (version, source) in &old_versions {
            if new_versions.get(version).is_some_and(|other| other != source) {
                changes.push(KeyChange {
                    key: format!("package {name} {version} source"),
                    old: Some(source.clone()),
                    new: new_versions.get(version).cloned(),
                });
            }
        }
    }
    changes
}

/// The dependency name of a key under a dependency table (`dependencies.serde.version` gives
/// `serde`), with the table path.
fn dependency(key: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = key.split('.').collect();
    let at = parts
        .iter()
        .position(|p| matches!(*p, "dependencies" | "dev-dependencies" | "build-dependencies"))?;
    Some((parts[..=at].join("."), parts.get(at + 1)?.to_string()))
}

/// True if the manifest fact with this place (`FILE:key`) is a change of the version of a
/// dependency (design 38.6): a package of `Cargo.lock` (a new version, an added or a removed
/// package), or the version of a dependency in a manifest. Semilla does not compare the code of
/// a dependency, so such a fact has the result `no compare`.
#[must_use]
pub fn is_dependency_version(place: &str) -> bool {
    let Some((file, key)) = place.split_once(':') else { return false };
    if file.ends_with("Cargo.lock") {
        return key.starts_with("package ") && !key.ends_with(" source");
    }
    file.ends_with("Cargo.toml")
        && dependency(key).is_some_and(|(table, name)| key == format!("{table}.{name}") || key == format!("{table}.{name}.version"))
}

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

/// The spotlight of a `.rs` file that the loader does not parse and that no target names.
pub(crate) const UNNAMED_RUST: &str =
    "Rust code that Semilla does not parse (a `.rs` file that no target of a member package names, or a file that `include!` reads)";

/// [R123-10] The reason why Semilla does not parse the Rust file of a file fact whose spotlight
/// says so, or `None` for each other fact. The package of a file is the package of the nearest
/// manifest above it (the layout of cargo); the members of the workspace come from cargo
/// metadata.
pub(crate) fn not_parsed(fact: &semilla_core::Fact, trees: [&Workspace; 2]) -> Option<String> {
    let file = fact.file.as_deref().filter(|_| fact.at.is_none())?;
    let why = fact.spotlight_why.as_deref()?;
    if !why.starts_with(NOT_PARSED_START) {
        return None;
    }
    if why != UNNAMED_RUST {
        return Some(why.trim_start_matches(NOT_PARSED_START).trim_start_matches(": ").to_string());
    }
    let folder = |path: &str| path.rsplit_once('/').map_or(".", |(folder, _)| folder).to_string();
    let inside = |dir: &str| dir == "." || file.starts_with(&format!("{dir}/"));
    let package = trees
        .iter()
        .flat_map(|tree| tree.files.keys())
        .filter(|path| path.as_str() == MANIFEST || path.ends_with(&format!("/{MANIFEST}")))
        .map(|path| folder(path))
        .filter(|dir| inside(dir))
        .max_by_key(String::len);
    let member = |dir: &str| trees.iter().any(|tree| tree.crates.iter().any(|krate| krate.dir == dir));
    Some(match package {
        None => "no package of the workspace holds the file (cargo metadata)".to_string(),
        Some(dir) if !member(&dir) => format!(
            "the file is in the package of `{}`, and that package is no member of the workspace (cargo metadata)",
            if dir == "." { MANIFEST.to_string() } else { format!("{dir}/{MANIFEST}") }
        ),
        Some(dir) => format!(
            "the file is in the member package at `{dir}` (cargo metadata), and no module of its targets that Semilla reads is the file (a file that `include!` reads, or a file that no module names)"
        ),
    })
}

/// The file name of a manifest.
const MANIFEST: &str = "Cargo.toml";

/// The start of each spotlight of Rust code that Semilla does not parse.
const NOT_PARSED_START: &str = "Rust code that Semilla does not parse";

/// [R107.2-1] The units that read a `.rs` file on each side where the file exists, if a compiled
/// unit reads it on each such side (the source files of the unit by the compiler: a module of a
/// test target, a module that a macro declares). A file that an `include!` names is not a module
/// of a unit: `None`. `units`: for each side, each unit with the files that it reads.
pub(crate) fn unit_readers(file: &str, before: &Workspace, after: &Workspace, units: &[Vec<(String, BTreeSet<String>)>; 2]) -> Option<Vec<String>> {
    if !file.as_bytes().ends_with(b".rs") || crate::owners::code_readers(before, after, file).is_some() {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    let mut sides = 0;
    for (ws, side) in [(before, &units[0]), (after, &units[1])] {
        if !(ws.files.contains_key(file) || ws.rust_files.contains_key(file)) {
            continue;
        }
        sides += 1;
        let readers: Vec<&String> = side.iter().filter(|(_, files)| files.contains(file)).map(|(name, _)| name).collect();
        if readers.is_empty() {
            return None;
        }
        for name in readers {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    (sides > 0).then_some(names)
}

/// [R107.2-1] The note of a fact of a file of a compiled unit. The note names each unit by its
/// target name and its kind, as the reader knows it: the hash of the unit name differs on each
/// machine.
fn unit_note(names: &[String]) -> String {
    let labels = unit_labels(names);
    let shown: Vec<&String> = labels.iter().take(3).collect();
    let more = if labels.len() > 3 {
        format!(" and {} more", labels.len() - 3)
    } else {
        String::new()
    };
    let shown: Vec<&str> = shown.iter().map(|label| label.as_str()).collect();
    format!(
        "a source file of {}{more} (the compiler reads it; the compare of the compiled bodies covers its code; R107.2-1)",
        shown.join(", ")
    )
}

/// [R107.2-1] The name and the kind of a unit name `NAME.KIND.HASH` (the record name of the
/// driver): `shop.lib.dee696a3a695bdf2` gives `("shop", "lib")`.
fn unit_parts(unit: &str) -> (String, String) {
    let mut parts: Vec<&str> = unit.split('.').collect();
    if parts.len() > 2
        && parts
            .last()
            .is_some_and(|last| last.len() == 16 && last.chars().all(|c| c.is_ascii_hexdigit()))
    {
        parts.pop();
    }
    match parts.split_last() {
        Some((kind, name)) if !name.is_empty() => (name.join("."), (*kind).to_string()),
        _ => (unit.to_string(), String::new()),
    }
}

/// [R107.2-1] The text of each unit for the reader, in the order of the units: "the library
/// `shop`", "the test target `suite`". The test build of a library with the name of a library
/// of the list is a part of its text: "the library `shop` (also its test build)".
fn unit_labels(names: &[String]) -> Vec<String> {
    let parts: Vec<(String, String)> = names.iter().map(|name| unit_parts(name)).collect();
    let library = |name: &str| {
        parts
            .iter()
            .any(|(other, kind)| other == name && kind.split('+').any(|part| part == "lib" || part == "rlib"))
    };
    let mut out: Vec<String> = Vec::new();
    for (name, kind) in &parts {
        let text = match kind.as_str() {
            "test" if library(name) => continue,
            "test" => format!("the test target `{name}`"),
            "bin" => format!("the binary `{name}`"),
            _ if kind.split('+').any(|part| part == "lib" || part == "rlib") => {
                let also = if parts.iter().any(|(other, kind)| other == name && kind == "test") {
                    " (also its test build)"
                } else {
                    ""
                };
                format!("the library `{name}`{also}")
            }
            _ if kind.is_empty() => format!("the unit `{name}`"),
            _ => format!("the target `{name}` ({kind})"),
        };
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// [R107.2-1] A `.rs` file that a compiled unit reads is a file of that unit: the fact of its
/// edit (the spotlight [`UNNAMED_RUST`]) and the fact of each changed body that the compiler
/// reads from it (invariant I4, "a file that Semilla does not parse") have no spotlight and need
/// no reason; the note names the units. The compare of the compiled bodies of the units covers
/// its code. A file that a side has and no compiled unit of that side reads keeps the spotlight.
pub(crate) fn compiled_files(facts: &mut [Fact], before: &Workspace, after: &Workspace, units: &[Vec<(String, BTreeSet<String>)>; 2]) {
    for fact in facts.iter_mut().filter(|fact| fact.spotlight) {
        let Some(file) = fact.file.clone() else { continue };
        let why = fact.spotlight_why.as_deref().unwrap_or("");
        let edit = why == UNNAMED_RUST && fact.part == format!("{file}:");
        let body = fact.part == "source file"
            && why.starts_with("the compiler reads `")
            && why.ends_with(&format!("` from `{file}`, a file that Semilla does not parse"));
        if !(edit || body) {
            continue;
        }
        let Some(names) = unit_readers(&file, before, after, units) else {
            continue;
        };
        fact.spotlight = false;
        fact.spotlight_why = None;
        fact.file_cause = false;
        fact.note = Some(unit_note(&names));
    }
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
    (entry(before) == entry(after) && old == new) || parsed || (is_manifest(file) && key_changes(file, old.as_deref(), new.as_deref()).is_some())
}

#[cfg(test)]
mod tests107 {
    use super::*;

    fn tree(files: &[&str]) -> Workspace {
        let mut ws = Workspace::default();
        for file in files {
            ws.rust_files.insert(file.to_string(), "#[test]\nfn t() {}\n".into());
        }
        ws
    }

    #[test]
    fn a_file_that_a_compiled_unit_reads_is_a_file_of_that_unit() {
        let (before, after) = (
            tree(&["tests/suite/main.rs", "tests/suite/beta.rs"]),
            tree(&["tests/suite/main.rs", "tests/suite/beta.rs", "tests/suite/gamma.rs"]),
        );
        let unit = |files: &[&str]| vec![("suite".to_string(), files.iter().map(ToString::to_string).collect::<BTreeSet<String>>())];
        let units = [
            unit(&["tests/suite/main.rs", "tests/suite/beta.rs"]),
            unit(&["tests/suite/main.rs", "tests/suite/beta.rs"]),
        ];
        assert_eq!(
            unit_readers("tests/suite/beta.rs", &before, &after, &units),
            Some(vec!["suite".to_string()])
        );
        // Negative: a file that no unit reads, and a file that is not Rust code.
        assert_eq!(unit_readers("tests/suite/gamma.rs", &before, &after, &units), None);
        assert_eq!(unit_readers("README.md", &before, &after, &units), None);
        let mut facts = vec![
            Fact {
                file: Some("tests/suite/beta.rs".into()),
                part: "tests/suite/beta.rs:".into(),
                spotlight: true,
                spotlight_why: Some(UNNAMED_RUST.into()),
                ..Default::default()
            },
            Fact {
                file: Some("tests/suite/gamma.rs".into()),
                part: "tests/suite/gamma.rs:".into(),
                spotlight: true,
                spotlight_why: Some(UNNAMED_RUST.into()),
                ..Default::default()
            },
        ];
        compiled_files(&mut facts, &before, &after, &units);
        assert!(!facts[0].spotlight && facts[0].note.as_deref().is_some_and(|note| note.contains("`suite`")));
        // The note names a unit by its target name and its kind, with no hash of the machine.
        assert_eq!(
            unit_labels(&[
                "shop.lib.dee696a3a695bdf2".into(),
                "shop.test.69f171933d81c648".into(),
                "suite.test.2bf211751272feb8".into()
            ]),
            ["the library `shop` (also its test build)", "the test target `suite`"]
        );
        assert!(facts[1].spotlight);
    }
}
