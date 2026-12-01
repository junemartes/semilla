//! [R112.2-9] The records of a build while it runs (design 112.2): a fact that waits for the
//! front end gets its result when the records that it reads are written, not at the end of the
//! build.
//!
//! The background check writes the live file `<name>-records.live.json` next to the records
//! folder of each build of the records at the level `n0`. The file has the tree, the start of
//! the build, the units that the driver writes a record for (the unit graph of cargo), and the
//! units whose compile ended (the message of cargo for the unit), with the units that cargo
//! does not compile again (fresh). A command with no build reads it while the build holds the
//! lock of its folder:
//!
//! - the front end record of a unit is there when the driver wrote it in this build (its time
//!   is not before the start), or when cargo gives the unit as fresh;
//! - the name record of a unit is there when cargo gave the message of the unit.
//!
//! The records of a tree count only when each unit of the graph has its record: a part of the
//! units never gives a result (a true fact is never "not placed" for a unit that is not there).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semilla_normal::cargo::units::UnitCounts;
use semilla_verify::expand::ExpansionUnit;

/// True in the background check: its builds write the live file.
static ON: AtomicBool = AtomicBool::new(false);

/// The builds of this process write the live file (the background check).
pub(crate) fn turn_on() {
    ON.store(true, Ordering::Relaxed);
}

/// The content of the live file.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct State {
    tree: String,
    /// The name of the configuration.
    config: String,
    /// The start of the build, in nanoseconds from the epoch.
    start: u64,
    /// The units with a record, by crate name; `None` before cargo gives the graph.
    units: Option<UnitCounts>,
    /// The record files of the units whose message cargo gave.
    ended: BTreeSet<String>,
    /// The record files of the units that cargo gave as fresh.
    fresh: BTreeSet<String>,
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

/// The units of a live build whose records are there, and the counts.
struct Seen {
    /// The record file of each unit whose front end record is there.
    front: Vec<String>,
    /// The record file of each unit whose name record is there.
    names: Vec<String>,
    /// The count of the units of the graph.
    total: usize,
    /// Each unit of the graph has its front end record.
    front_done: bool,
    /// Each unit of the graph has its name record.
    names_done: bool,
}

impl State {
    /// The units of the records folder whose records this build wrote.
    fn seen(&self, records: &Path) -> Option<Seen> {
        let units = self.units.as_ref()?;
        let start = UNIX_EPOCH + Duration::from_nanos(self.start);
        let mut front: Vec<String> = std::fs::read_dir(records)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let unit = format!("{}.jsonl", name.strip_suffix(".front.json")?);
                let written = entry.metadata().ok()?.modified().ok()? >= start;
                (units.contains_key(crate_of(&unit)) && (written || self.fresh.contains(&unit))).then_some(unit)
            })
            .collect();
        front.sort();
        let names: Vec<String> = front.iter().filter(|unit| self.ended.contains(*unit)).cloned().collect();
        let done = |list: &[String]| {
            units
                .iter()
                .all(|(name, count)| list.iter().filter(|unit| crate_of(unit) == name).count() >= *count)
        };
        Some(Seen {
            front_done: done(&front),
            names_done: done(&names),
            total: units.values().sum(),
            front,
            names,
        })
    }
}

/// The crate name of a record file `<crate>.<kind>.<hash>.jsonl`.
fn crate_of(unit: &str) -> &str {
    unit.split('.').next().unwrap_or_default()
}

impl Live {
    /// The live file of a build of the records folder `<base>/<name>-records`: only in the
    /// background check, and only at the level `n0` (the records of the names).
    pub(crate) fn start(base: &Path, name: &str, tree: &str, config: &semilla_normal::cargo::Configuration, level: &str) -> Option<Live> {
        if !ON.load(Ordering::Relaxed) || level != "n0" {
            return None;
        }
        let start = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let live = Live {
            file: Files::of(base, name).live,
            state: std::sync::Mutex::new(State {
                tree: tree.to_string(),
                config: config.name(),
                start: u64::try_from(start.as_nanos()).ok()?,
                ..State::default()
            }),
        };
        live.write();
        Some(live)
    }

    /// Takes the units of the build from the unit graph of cargo. With no graph, the records of
    /// the build count only at its end.
    pub(crate) fn plan(&self, workspace: &Path, records: &Path, target: &Path, config: &semilla_normal::cargo::Configuration) {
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
        let fresh = serde_json::from_str::<serde_json::Value>(line).is_ok_and(|message| message["fresh"].as_bool() == Some(true));
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fresh {
                state.fresh.extend(names.iter().cloned());
            }
            state.ended.extend(names);
        }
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
/// configuration `name`, when each unit of the graph has its front end record of this build.
/// The units have their name records only when each unit has its name record. `None`: the
/// tree has no live build, or a unit has no front end record yet.
pub(crate) fn units(base: &Path, name: &str, tree: &str) -> Option<(Vec<ExpansionUnit>, bool)> {
    let files = Files::of(base, name);
    let state = files.state(tree)?;
    let seen = state.seen(&files.records).filter(|seen| seen.front_done)?;
    let units = seen
        .front
        .iter()
        .map(|unit| {
            let file = files.records.join(unit);
            ExpansionUnit {
                config: state.config.clone(),
                target: unit.strip_suffix(".jsonl").unwrap_or(unit).to_string(),
                package: String::new(),
                root: String::new(),
                cfg: Vec::new(),
                list: Vec::new(),
                names: seen.names_done.then(|| crate::recstore::unit_names(&file)).flatten(),
                front: crate::recstore::front_record(&file),
                macros: None,
                doc_tests: crate::recstore::doc_test_record(&file),
            }
        })
        .collect();
    Some((units, seen.names_done))
}

/// [R112.2-9] The units of one tree from the units of each configuration (with `true` when
/// each unit of the configuration has its name record). `None` when a configuration has no
/// units yet, or when there is no configuration. The units have their name records only when
/// each configuration has each name record: a part of the name records gives no name.
pub(crate) fn join(mut configs: impl Iterator<Item = Option<(Vec<ExpansionUnit>, bool)>>) -> Option<Vec<ExpansionUnit>> {
    let (mut all, names, count) = configs.try_fold((Vec::new(), true, 0), |(mut all, names, count), found| {
        let (units, own) = found?;
        all.extend(units);
        Some((all, names && own, count + 1))
    })?;
    if !names {
        for unit in &mut all {
            unit.names = None;
        }
    }
    (count > 0).then_some(all)
}

/// [R112.2-9] The lines of `semilla status` for each live build of a tree of `trees` (each tree
/// after a step, with its step number): the count of the units with each record.
pub(crate) fn progress_lines(cache: &Path, trees: &[(usize, String)]) -> Vec<String> {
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
    let counts = match state.seen(&files.records) {
        Some(seen) => format!(
            "the front end record of {} of {} unit(s), the name record of {} of {} unit(s)",
            seen.front.len(),
            seen.total,
            seen.names.len(),
            seen.total
        ),
        None => "cargo does not give the units of the build yet".to_string(),
    };
    Some(format!(
        "the build of the tree after step {step} (`{}`) runs: {counts}; a statement that waits gets its result when each unit has the record that it reads (R112.2-9)",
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

    /// A front end record with one item.
    const FRONT: &str = r#"{"front":{"v":1,"items":[{"p":"k::a","k":"function","s":["src/lib.rs",1,0]}]}}"#;

    /// Writes the live file of a build of the tree `t` in `base` with the state of `edit`.
    fn put_state(base: &Path, start: SystemTime, edit: impl FnOnce(&mut State)) {
        let mut state = State {
            tree: "t".into(),
            config: "dev".into(),
            start: u64::try_from(start.duration_since(UNIX_EPOCH).unwrap().as_nanos()).unwrap(),
            units: Some(UnitCounts::from([("k".to_string(), 2), ("it".to_string(), 1)])),
            ..State::default()
        };
        edit(&mut state);
        std::fs::write(Files::of(base, "n0").live, serde_json::to_string(&state).unwrap()).unwrap();
    }

    /// Writes the front end record of a unit; `before` gives it a time before the start.
    fn put_front(base: &Path, unit: &str, before: Option<SystemTime>) {
        let file = base.join("n0-records").join(format!("{unit}.front.json"));
        std::fs::write(&file, FRONT).unwrap();
        if let Some(time) = before {
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
        }
    }

    #[test]
    fn the_records_of_a_live_build_count_only_when_each_unit_has_its_record_of_this_build() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::create_dir_all(base.join("n0-records")).unwrap();
        // The clock of the file times is coarse: a record of this build is written after the
        // start by more than its step.
        let start = SystemTime::now() - Duration::from_secs(1);
        let earlier = start - Duration::from_secs(60);
        let lock = std::fs::File::create(Files::of(base, "n0").lock).unwrap();
        lock.lock().unwrap();
        let ended = ["k.lib.a.jsonl", "it.test.c.jsonl"];
        put_state(base, start, |state| {
            state.fresh.insert("it.test.c.jsonl".into());
            state.ended.extend(ended.map(String::from));
        });
        put_front(base, "k.lib.a", None);
        put_front(base, "it.test.c", Some(earlier));
        // An earlier build left the record of the test unit of `k`: it does not count.
        put_front(base, "k.test.b", Some(earlier));
        assert!(units(base, "n0", "t").is_none(), "a unit has no front end record of this build");
        // The driver writes the record of the test unit in this build.
        put_front(base, "k.test.b", None);
        let (found, names) = units(base, "n0", "t").expect("each unit has its front end record");
        assert_eq!(
            found.iter().map(|unit| unit.target.as_str()).collect::<Vec<_>>(),
            ["it.test.c", "k.lib.a", "k.test.b"]
        );
        assert!(
            found.iter().all(|unit| unit.front.is_some()) && !names,
            "the test unit of `k` has no name record yet"
        );
        assert!(units(base, "n0", "other").is_none(), "the build is of another tree");
        let line = progress_lines(base.parent().unwrap(), &[(1, "t".into())]);
        assert!(line.is_empty(), "the folder is not a folder set of the cache: {line:?}");
        put_state(base, start, |state| {
            state.fresh.insert("it.test.c.jsonl".into());
            state.ended.extend(ended.map(String::from));
            state.ended.insert("k.test.b.jsonl".into());
        });
        assert!(units(base, "n0", "t").is_some_and(|(_, names)| names), "each unit has its name record");
        lock.unlock().unwrap();
        assert!(
            units(base, "n0", "t").is_none(),
            "no build holds the lock: the file is of a build that ended"
        );
    }

    #[test]
    fn a_tree_has_the_name_records_only_when_each_configuration_has_each_name_record() {
        let unit = |target: &str| ExpansionUnit {
            config: "dev".into(),
            target: target.into(),
            package: String::new(),
            root: String::new(),
            cfg: Vec::new(),
            list: Vec::new(),
            names: Some(std::sync::Arc::default()),
            front: None,
            macros: None,
            doc_tests: None,
        };
        let names = |found: Option<Vec<ExpansionUnit>>| found.map(|units| units.iter().filter(|unit| unit.names.is_some()).count());
        assert_eq!(
            names(join([Some((vec![unit("a")], true)), Some((vec![unit("b")], true))].into_iter())),
            Some(2)
        );
        assert_eq!(
            names(join([Some((vec![unit("a")], true)), Some((vec![unit("b")], false))].into_iter())),
            Some(0),
            "a configuration has a part of its name records"
        );
        assert!(join([Some((vec![unit("a")], true)), None].into_iter()).is_none(), "a configuration waits");
        assert!(join(std::iter::empty()).is_none(), "no configuration");
    }

    #[test]
    fn the_status_line_counts_the_units_with_each_record() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("shared").join("key").join("build");
        std::fs::create_dir_all(base.join("n0-records")).unwrap();
        let lock = std::fs::File::create(Files::of(&base, "n0").lock).unwrap();
        lock.lock().unwrap();
        put_state(&base, SystemTime::now() - Duration::from_secs(1), |state| {
            state.ended.insert("k.lib.a.jsonl".into());
        });
        put_front(&base, "k.lib.a", None);
        let lines = progress_lines(dir.path(), &[(2, "t".into())]);
        assert_eq!(
            lines,
            [
                "the build of the tree after step 2 (`dev`) runs: the front end record of 1 of 3 unit(s), the name record of 1 of 3 unit(s); a statement that waits gets its result when each unit has the record that it reads (R112.2-9)"
            ]
        );
        assert!(progress_lines(dir.path(), &[(2, "u".into())]).is_empty(), "no build of the tree runs");
    }
}
