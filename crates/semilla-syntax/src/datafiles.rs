//! What Semilla knows about a file that is not source code: if a tool reads the file as a
//! manifest or as its configuration, if no tool reads it to build or to test, the change of its
//! content as text for the reviewer, and the changed keys of a TOML manifest.

use std::collections::{BTreeMap, BTreeSet};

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
