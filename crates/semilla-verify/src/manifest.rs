//! [R130-3] The facts of the Cargo manifests of a step: each dependency and each feature that is
//! added, removed, or changed, from the two parsed manifests of each package.
//!
//! A manifest is no free text: a statement of the agent on a dependency or a feature is a form
//! (`s.dependency_added("serde", "…")`), and Semilla checks it on the two parsed manifests. The
//! lines of a fact are the lines of its values in the two texts (the spans of the parser), so a
//! form that holds states exactly them.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::report::Position;
use semilla_syntax::Workspace;
use serde::Deserialize;
use toml::Spanned;

/// The kind of thing of a manifest fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thing {
    Dependency,
    Feature,
}

/// The change of a manifest fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Added,
    Removed,
    Changed,
}

impl Thing {
    fn word(self) -> &'static str {
        match self {
            Thing::Dependency => "dependency",
            Thing::Feature => "feature",
        }
    }
}

impl Change {
    fn word(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
        }
    }
}

/// [R130-3] One fact of a manifest: a dependency or a feature of one manifest file that the step
/// adds, removes, or changes, with its lines in the two texts and the changed values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fact {
    pub thing: Thing,
    pub change: Change,
    pub file: String,
    pub name: String,
    pub lines: Vec<Position>,
    /// The values that differ: `version "1" → "2"`, `kind normal → dev`.
    pub detail: Vec<String>,
}

impl Fact {
    /// [R130-5] The form that states the fact, with an empty reason: the name of the key, with
    /// the file for a manifest that is not the root manifest.
    pub(crate) fn statement(&self) -> String {
        let thing = self.thing.word();
        let name = if self.file == "Cargo.toml" {
            self.name.clone()
        } else {
            format!("{}: {}", self.file, self.name)
        };
        format!("s.{thing}_{}({name:?}, \"\");", self.change.word())
    }

    /// The text of the fact in an output.
    pub(crate) fn text(&self) -> String {
        let thing = self.thing.word();
        let detail = if self.detail.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.detail.join(", "))
        };
        format!("the {thing} `{}` is {} in `{}`{detail}", self.name, self.change.word(), self.file)
    }
}

/// The dependency tables of one manifest.
type Deps = BTreeMap<String, Spanned<toml::Value>>;

/// The tables of a target (`[target.'cfg(unix)'.dependencies]`).
#[derive(Default, Deserialize)]
struct TargetTables {
    #[serde(default)]
    dependencies: Deps,
    #[serde(default, rename = "dev-dependencies")]
    dev: Deps,
    #[serde(default, rename = "build-dependencies")]
    build: Deps,
}

/// The parts of a manifest that the facts read; each other key stays out.
#[derive(Default, Deserialize)]
struct Manifest {
    #[serde(default)]
    dependencies: Deps,
    #[serde(default, rename = "dev-dependencies")]
    dev: Deps,
    #[serde(default, rename = "build-dependencies")]
    build: Deps,
    #[serde(default)]
    target: BTreeMap<String, TargetTables>,
    #[serde(default)]
    features: Deps,
}

/// One entry of a dependency or a feature: the place of its value (kind and target for a
/// dependency) and its value with the span of each part.
struct Entry<'a> {
    place: String,
    value: &'a Spanned<toml::Value>,
}

/// The parsed manifest of one side, with its text (for the lines of a span).
struct Side {
    text: String,
    manifest: Manifest,
}

impl Side {
    fn read(tree: &Workspace, file: &str) -> Option<Side> {
        let text = tree.other_files.get(file)?.clone();
        let manifest = toml::from_str::<Manifest>(&text).ok()?;
        Some(Side { text, manifest })
    }

    /// The entries of each name of one kind of thing.
    fn entries(&self, thing: Thing) -> BTreeMap<&str, Vec<Entry<'_>>> {
        let manifest = &self.manifest;
        let mut tables: Vec<(String, &Deps)> = match thing {
            Thing::Feature => vec![(String::new(), &manifest.features)],
            Thing::Dependency => vec![
                ("kind normal".to_string(), &manifest.dependencies),
                ("kind dev".to_string(), &manifest.dev),
                ("kind build".to_string(), &manifest.build),
            ],
        };
        if thing == Thing::Dependency {
            tables.extend(manifest.target.iter().flat_map(|(target, tables)| {
                [("normal", &tables.dependencies), ("dev", &tables.dev), ("build", &tables.build)]
                    .map(|(kind, deps)| (format!("kind {kind}, target `{target}`"), deps))
            }));
        }
        let mut out: BTreeMap<&str, Vec<Entry<'_>>> = BTreeMap::new();
        for (place, deps) in tables {
            for (name, value) in deps {
                out.entry(name.as_str()).or_default().push(Entry { place: place.clone(), value });
            }
        }
        out
    }

    /// The lines of the text of a byte span, as one position of the side.
    fn lines(&self, file: &str, old: bool, span: std::ops::Range<usize>) -> Position {
        let line = |at: usize| self.text.get(..at).map_or(1, |head| head.matches('\n').count() + 1);
        Position {
            file: file.to_string(),
            old,
            start: line(span.start),
            end: line(span.end.saturating_sub(1).max(span.start)),
        }
    }

    /// The lines of the entries of one name: the span of each value and of each part of a table.
    fn entry_lines(&self, file: &str, old: bool, entries: &[Entry<'_>]) -> Vec<Position> {
        entries.iter().map(|entry| self.lines(file, old, entry.value.span())).collect()
    }
}

/// The flat values of an entry for a compare: `version "1"`, `features ["a"]`, `optional true`.
fn values(thing: Thing, entries: &[Entry<'_>]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for entry in entries {
        let prefix = if entry.place.is_empty() {
            String::new()
        } else {
            format!("{}: ", entry.place)
        };
        match (thing, entry.value.get_ref()) {
            (Thing::Dependency, toml::Value::String(version)) => {
                out.insert(format!("{prefix}version"), format!("{version:?}"));
            }
            (Thing::Dependency, toml::Value::Table(table)) => {
                out.extend(table.iter().map(|(key, value)| (format!("{prefix}{key}"), value.to_string())));
            }
            (_, value) => {
                out.insert(format!("{prefix}value"), value.to_string());
            }
        }
    }
    out
}

/// The changed values of two lists of values, one text for each.
fn differences(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    keys.into_iter()
        .filter(|key| old.get(*key) != new.get(*key))
        .map(|key| {
            let show = |value: Option<&String>| value.map_or_else(|| "none".to_string(), Clone::clone);
            format!("{key} {} → {}", show(old.get(key)), show(new.get(key)))
        })
        .collect()
}

/// The manifest files of a step: each `Cargo.toml` of the two trees whose text changes.
fn changed_manifests(trees: [&Workspace; 2]) -> Vec<String> {
    let names: BTreeSet<&String> = trees
        .iter()
        .flat_map(|tree| tree.other_files.keys())
        .filter(|file| file.as_str() == "Cargo.toml" || file.ends_with("/Cargo.toml"))
        .collect();
    names
        .into_iter()
        .filter(|file| trees[0].other_files.get(*file) != trees[1].other_files.get(*file))
        .cloned()
        .collect()
}

/// [R130-3] Each fact of the manifests of a step: the dependencies and the features that the
/// step adds, removes, or changes. A manifest that does not parse on a side gives no fact.
pub(crate) fn facts(trees: [&Workspace; 2]) -> Vec<Fact> {
    changed_manifests(trees)
        .into_iter()
        .flat_map(|file| {
            // A manifest of one side only: the other side has no dependency and no feature.
            let read = |side: usize| {
                if trees[side].other_files.contains_key(&file) {
                    Side::read(trees[side], &file)
                } else {
                    Some(Side {
                        text: String::new(),
                        manifest: Manifest::default(),
                    })
                }
            };
            let sides = read(0).zip(read(1));
            let found: Vec<Fact> = match &sides {
                Some((old, new)) => [Thing::Dependency, Thing::Feature]
                    .into_iter()
                    .flat_map(|thing| file_facts(&file, thing, [old, new]))
                    .collect(),
                None => Vec::new(),
            };
            found
        })
        .collect()
}

/// The facts of one kind of thing of one manifest file.
fn file_facts(file: &str, thing: Thing, sides: [&Side; 2]) -> Vec<Fact> {
    let entries = sides.map(|side| side.entries(thing));
    let names: BTreeSet<&str> = entries.iter().flat_map(|map| map.keys().copied()).collect();
    names
        .into_iter()
        .filter_map(|name| {
            let [old, new] = [0, 1].map(|side| entries[side].get(name).map_or(&[][..], Vec::as_slice));
            let detail = differences(&values(thing, old), &values(thing, new));
            let change = match (old.is_empty(), new.is_empty()) {
                (true, false) => Change::Added,
                (false, true) => Change::Removed,
                _ if detail.is_empty() => return None,
                _ => Change::Changed,
            };
            let mut lines = sides[0].entry_lines(file, true, old);
            lines.extend(sides[1].entry_lines(file, false, new));
            Some(Fact {
                thing,
                change,
                file: file.to_string(),
                name: name.to_string(),
                lines: Position::normal(lines),
                detail: if change == Change::Changed { detail } else { Vec::new() },
            })
        })
        .collect()
}

/// [R130-3] The statement of a manifest fact: the method of the intent file and its name
/// argument (`serde`, or `crates/shop/Cargo.toml: serde` for one manifest).
pub(crate) struct Statement<'a> {
    pub method: &'a str,
    pub name: &'a str,
}

impl Statement<'_> {
    /// The thing and the change of a method name, or `None` for another method.
    pub(crate) fn kind(method: &str) -> Option<(Thing, Change)> {
        let (thing, change) = method.trim_start_matches("s.").split_once('_')?;
        let thing = match thing {
            "dependency" => Thing::Dependency,
            "feature" => Thing::Feature,
            _ => return None,
        };
        let change = match change {
            "added" => Change::Added,
            "removed" => Change::Removed,
            "changed" => Change::Changed,
            _ => return None,
        };
        Some((thing, change))
    }

    /// [R130-3] The check of the statement: the facts that it states, or the cause of `false`
    /// with the facts of the same name.
    pub(crate) fn check<'f>(&self, facts: &'f [Fact]) -> Result<Vec<&'f Fact>, String> {
        let Some((thing, change)) = Statement::kind(self.method) else {
            return Err(format!("`{}` is no method of a manifest fact", self.method));
        };
        let (file, name) = match self.name.split_once(": ") {
            Some((file, name)) => (Some(file), name),
            None => (None, self.name),
        };
        let same_name: Vec<&Fact> = facts
            .iter()
            .filter(|fact| fact.thing == thing && fact.name == name && file.is_none_or(|file| fact.file == file))
            .collect();
        let found: Vec<&Fact> = same_name.iter().copied().filter(|fact| fact.change == change).collect();
        if !found.is_empty() {
            return Ok(found);
        }
        let thing_word = thing.word();
        Err(match same_name.first() {
            Some(other) => format!("{} (not {}) (R130-3)", other.text(), change.word()),
            None => format!(
                "no manifest of the step has a {} {thing_word} `{name}`: the two parsed manifests give no such fact (R130-3)",
                change.word()
            ),
        })
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
