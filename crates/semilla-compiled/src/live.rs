//! [R112.2-9] The name records of a build while it runs (design 112.2): a statement that waits for
//! the names of the compiler gets its result when the records are written, not at the end of the
//! build.
//!
//! The background check writes the live file `<name>-records.live.json` next to the records
//! folder of each build of the records at the level `n0`. The file has the tree, the units that
//! the driver writes a record for (the unit graph of cargo), and the units whose compile ended
//! (the message of cargo for the unit, also for a unit that cargo does not compile again). A
//! command with no build reads it while the build holds the lock of its folder: the name record
//! of a unit is there when cargo gave the message of the unit and the folder has the record file.
//! The message of a test unit gives two possible file names, and the driver writes one of them.
//!
//! The records of a tree count only when each unit of the graph has its record: a part of the
//! units never gives a result (a name is never "not there" for a unit that is not there).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use semilla_normal::cargo::units::UnitCounts;
use semilla_verify::expand::ExpansionUnit;

/// True in the background check: its builds write the live file.
static ON: AtomicBool = AtomicBool::new(false);

/// The builds of this process write the live file (the background check).
pub fn turn_on() {
    ON.store(true, Ordering::Relaxed);
}

/// The content of the live file.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct State {
    tree: String,
    /// The name of the configuration.
    config: String,
    /// The units with a record, by crate name; `None` before cargo gives the graph.
    units: Option<UnitCounts>,
    /// The possible record files of the units whose message cargo gave.
    ended: BTreeSet<String>,
}

/// The live file of one build of this process. The drop removes the file.
pub(crate) struct Live {
    file: PathBuf,
    state: std::sync::Mutex<State>,
}

/// The file names of one build folder: the live file, the lock of the build, the records.
struct Files {
    live: PathBuf,
    lock: PathBuf,
    records: PathBuf,
}

impl Files {
    fn of(base: &Path, name: &str) -> Files {
        Files {
            live: base.join(format!("{name}-records.live.json")),
            lock: base.join(format!("{name}.lock")),
            records: base.join(format!("{name}-records")),
        }
    }

    /// True while a build holds the lock of the folder.
    fn building(&self) -> bool {
        let Ok(file) = std::fs::File::open(&self.lock) else {
            return false;
        };
        match file.try_lock() {
            Ok(()) => {
                let _ = file.unlock();
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(_)) => false,
        }
    }

    /// The state of the live build of `tree`, while it runs.
    fn state(&self, tree: &str) -> Option<State> {
        let state: State = serde_json::from_str(&std::fs::read_to_string(&self.live).ok()?).ok()?;
        (state.tree == tree && self.building()).then_some(state)
    }
}

impl State {
    /// The record files of the units of the build whose name records are there, and the count of
    /// the units. `None`: cargo did not give the units of the build yet.
    fn named(&self, records: &Path) -> Option<(Vec<&str>, usize)> {
        let units = self.units.as_ref()?;
        let named = self
            .ended
            .iter()
            .map(String::as_str)
            .filter(|unit| units.contains_key(crate_of(unit)) && records.join(unit).is_file());
        Some((named.collect(), units.values().sum()))
    }

    /// The record files of the units, when each unit of the build has its name record.
    fn all_named(&self, records: &Path) -> Option<Vec<&str>> {
        let (named, _) = self.named(records)?;
        let full = self
            .units
            .iter()
            .flatten()
            .all(|(name, count)| named.iter().filter(|unit| crate_of(unit) == name).count() >= *count);
        full.then_some(named)
    }
}

/// The crate name of a record file `<crate>.<kind>.<hash>.jsonl`.
fn crate_of(unit: &str) -> &str {
    unit.split('.').next().unwrap_or_default()
}

impl Live {
    /// The live file of a build of the records folder `<base>/<name>-records`: only in the
    /// background check, and only at the level `n0` (the records of the names).
    pub(crate) fn start(base: &Path, name: &str, tree: &str, config: &semilla_host::cargo::Configuration, level: &str) -> Option<Live> {
        if !ON.load(Ordering::Relaxed) || level != "n0" {
            return None;
        }
        let live = Live {
            file: Files::of(base, name).live,
            state: std::sync::Mutex::new(State {
                tree: tree.to_string(),
                config: config.name(),
                ..State::default()
            }),
        };
        live.write();
        Some(live)
    }

    /// Takes the units of the build from the unit graph of cargo. With no graph, the records of
    /// the build count only at its end.
    pub(crate) fn plan(&self, workspace: &Path, records: &Path, target: &Path, config: &semilla_host::cargo::Configuration) {
        let Ok(units) = semilla_normal::cargo::units::record_units(workspace, records, target, config) else {
            return;
        };
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).units = Some(units);
        self.write();
    }

    /// One line of the output of cargo: the message of a unit gives its records.
    pub(crate) fn line(&self, line: &str) {
        let names = semilla_normal::cargo::message_units(line);
        if names.is_empty() {
            return;
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ended.extend(names);
        self.write();
    }

    /// Writes the file. A reader never sees a part of it: the write goes to a new name first.
    fn write(&self) {
        let text = serde_json::to_string(&*self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).unwrap_or_default();
        let part = self.file.with_extension(format!("{}.part", std::process::id()));
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, &self.file);
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// [R112.2-9] The units of the live build of a tree in the build folder `base` of the
/// configuration `name`, when each unit has its name record. `None`: the tree has no live build,
/// or a unit has no name record yet.
pub(crate) fn units(base: &Path, name: &str, tree: &str) -> Option<Vec<ExpansionUnit>> {
    let files = Files::of(base, name);
    let state = files.state(tree)?;
    let units = state.all_named(&files.records)?.into_iter().map(|unit| ExpansionUnit {
        config: state.config.clone(),
        target: unit.strip_suffix(".jsonl").unwrap_or(unit).to_string(),
        names: crate::recstore::unit_names(&files.records.join(unit)),
        ..ExpansionUnit::default()
    });
    Some(units.collect())
}

/// [R112.2-9] The lines of `semilla status` for each live build of a tree of `trees` (each tree
/// after a step, with its step number): the count of the units with their name record.
#[must_use]
pub fn progress_lines(cache: &Path, trees: &[(usize, String)]) -> Vec<String> {
    let list = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut lines: Vec<String> = ["shared", "build-code"]
        .into_iter()
        .flat_map(|set| list(&cache.join(set)))
        .flat_map(|key| list(&key.join("build")))
        .filter_map(|file| {
            let name = file.file_name()?.to_string_lossy().strip_suffix("-records.live.json")?.to_string();
            progress_line(&Files::of(file.parent()?, &name), trees)
        })
        .collect();
    lines.sort();
    lines
}

/// The line of one live build, when it builds a tree of `trees`.
fn progress_line(files: &Files, trees: &[(usize, String)]) -> Option<String> {
    let text = std::fs::read_to_string(&files.live).ok()?;
    let state: State = serde_json::from_str(&text).ok()?;
    let (step, _) = trees.iter().find(|(_, tree)| *tree == state.tree)?;
    files.state(&state.tree)?;
    let counts = match state.named(&files.records) {
        Some((named, total)) => format!("the name record of {} of {total} unit(s)", named.len()),
        None => "cargo does not give the units of the build yet".to_string(),
    };
    Some(format!(
        "the build of the tree after step {step} (`{}`) runs: {counts}; a statement that waits gets its result when each unit has its name record (R112.2-9)",
        state.config
    ))
}

/// The reader of the output of cargo of a build with a live file: the live file reads each
/// line first, then the reader of the units.
pub(crate) struct Tap<'a, L> {
    pub inner: &'a L,
    pub live: Option<&'a Live>,
}

impl<L: semilla_normal::cargo::UnitListener> semilla_normal::cargo::UnitListener for Tap<'_, L> {
    fn line(&self, line: &str) {
        if let Some(live) = self.live {
            live.line(line);
        }
        self.inner.line(line);
    }

    fn finish(&self) {
        self.inner.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the live file of a build of the tree `t` in `base` with the units `ended`, and the
    /// record files `written`. Holds the lock of the build.
    fn build(base: &Path, ended: &[&str], written: &[&str]) -> std::fs::File {
        let records = Files::of(base, "n0").records;
        std::fs::create_dir_all(&records).unwrap();
        for unit in written {
            std::fs::write(records.join(unit), "").unwrap();
        }
        let state = State {
            tree: "t".into(),
            config: "dev".into(),
            units: Some(UnitCounts::from([("k".to_string(), 2), ("it".to_string(), 1)])),
            ended: ended.iter().map(ToString::to_string).collect(),
        };
        std::fs::write(Files::of(base, "n0").live, serde_json::to_string(&state).unwrap()).unwrap();
        let lock = std::fs::File::create(Files::of(base, "n0").lock).unwrap();
        lock.lock().unwrap();
        lock
    }

    #[test]
    fn the_records_of_a_live_build_count_only_when_each_unit_has_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        // The message of a test unit gives two names, and the driver writes one of the two files.
        let ended = [
            "k.lib.b.jsonl",
            "k.test.b.jsonl",
            "it.bin.c.jsonl",
            "it.test.c.jsonl",
            "other.lib.d.jsonl",
        ];
        let part = build(base, &ended, &["k.test.b.jsonl", "it.test.c.jsonl", "other.lib.d.jsonl"]);
        assert!(units(base, "n0", "t").is_none(), "the library unit of `k` has no name record yet");
        drop(part);
        let lock = build(base, &[&ended[..], &["k.lib.a.jsonl"]].concat(), &["k.lib.a.jsonl"]);
        let found = units(base, "n0", "t").expect("each unit has its name record");
        assert_eq!(
            found.iter().map(|unit| unit.target.as_str()).collect::<Vec<_>>(),
            ["it.test.c", "k.lib.a", "k.test.b"]
        );
        assert!(units(base, "n0", "other").is_none(), "the build is of another tree");
        let line = progress_lines(base.parent().unwrap(), &[(1, "t".into())]);
        assert!(line.is_empty(), "the folder is not a folder set of the cache: {line:?}");
        lock.unlock().unwrap();
        assert!(
            units(base, "n0", "t").is_none(),
            "no build holds the lock: the file is of a build that ended"
        );
    }

    #[test]
    fn the_status_line_counts_the_units_with_their_name_record() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("shared").join("key").join("build");
        let _lock = build(&base, &["k.lib.b.jsonl", "k.test.b.jsonl"], &["k.test.b.jsonl"]);
        let lines = progress_lines(dir.path(), &[(2, "t".into())]);
        assert_eq!(
            lines,
            [
                "the build of the tree after step 2 (`dev`) runs: the name record of 1 of 3 unit(s); a statement that waits gets its result when each unit has its name record (R112.2-9)"
            ]
        );
        assert!(progress_lines(dir.path(), &[(2, "u".into())]).is_empty(), "no build of the tree runs");
    }
}
