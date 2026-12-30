//! Runs `cargo check` on a workspace with the semilla MIR driver as the workspace wrapper.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use semilla_host::cargo::{
    CARGO_RUNS, Configuration, Features, MISSING_DEPENDENCY, cargo_metadata, first_errors, missing_dependency, outside_files, target_units,
};
use semilla_host::toolchain::{beside_this_program, build_environment, read_list, toolchain_root};

mod check_build;
mod doctests;
pub mod units;

pub use doctests::doctests_file;

/// Finds the driver binary: `SEMILLA_MIR_DRIVER`, else next to the current executable (or one
/// folder up, for test binaries in `target/debug/deps`), else `target/debug` of the semilla
/// workspace.
///
/// # Errors
/// Returns an error when no driver binary is at one of these places.
pub fn find_driver() -> Result<PathBuf> {
    const NAME: &str = "semilla-mir-driver";
    if let Some(path) = std::env::var_os("SEMILLA_MIR_DRIVER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        bail!("SEMILLA_MIR_DRIVER is {}, but that file does not exist", path.display());
    }
    beside_this_program(NAME).context("cannot find semilla-mir-driver. Run `cargo build -p semilla-mir`, or set SEMILLA_MIR_DRIVER")
}

/// Runs `cargo check --workspace --all-targets` on `workspace` with the driver as
/// `RUSTC_WORKSPACE_WRAPPER`. The driver writes one `.jsonl` file of records for each compiled
/// target to `out`. Each call compiles all workspace crates again (a new `SEMILLA_MIR_RUN`
/// value), so `out` gets a full set of records. The dependencies outside the workspace stay in
/// the cache of `target_dir`.
///
/// # Errors
/// Returns an error when the driver or the toolchain is not found, when the sandbox cannot start, or when the build fails.
pub fn run_cargo_check(workspace: &Path, level: &str, out: &Path, target_dir: &Path) -> Result<()> {
    run_check_command(
        CheckRun {
            workspace,
            level,
            out,
            target_dir,
            nonce: &new_run(),
            mode: Mode::Plain,
            config: &Configuration::DEV,
            trait_table: false,
        },
        None::<&NoListener>,
    )
    .map(|_| ())
}

/// [`run_cargo_check`] for the test of the trait table: the driver also writes the trait table
/// of each crate to `out`. The environment of a build is new (batch 5v, part A), so a test
/// cannot give `SEMILLA_TRAIT_TABLE` to the driver through its own environment.
///
/// # Errors
/// Returns the errors of [`run_cargo_check`].
pub fn run_cargo_check_with_trait_table(workspace: &Path, level: &str, out: &Path, target_dir: &Path) -> Result<()> {
    run_check_command(
        CheckRun {
            workspace,
            level,
            out,
            target_dir,
            nonce: &new_run(),
            mode: Mode::Plain,
            config: &Configuration::DEV,
            trait_table: true,
        },
        None::<&NoListener>,
    )
    .map(|_| ())
}

/// A new value of `SEMILLA_MIR_RUN`: each build with a new value compiles each crate again.
fn new_run() -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    format!("{}-{time}", std::process::id())
}

/// Runs `cargo check` for a delta build: `workspace` is a fixed build folder that changes only by
/// the files of each new tree, and `out` is the fixed records folder of that build folder.
///
/// Cargo compiles only the crates that changed (and the crates that depend on them). The other
/// crates are fresh, and their record files from an earlier build stay valid: a fresh unit has
/// the same sources, flags, dependencies, toolchain, and tracked environment. `SEMILLA_MIR_RUN`
/// is a fingerprint of the driver binary, so a new driver compiles all crates again. After the
/// build, the record files of units that are not in this build are removed.
///
/// # Errors
/// Returns the errors of [`run_cargo_check`], and an error when a record file cannot be removed.
pub fn run_cargo_check_delta(workspace: &Path, level: &str, out: &Path, target_dir: &Path) -> Result<()> {
    run_cargo_check_delta_features(workspace, level, out, target_dir, &[])
}

/// [`run_cargo_check_delta`] with a list of features (`--features`). An empty list builds the
/// default features. Use one build folder and one records folder for each feature set.
///
/// # Errors
/// Returns the errors of [`run_cargo_check_delta`].
pub fn run_cargo_check_delta_features(workspace: &Path, level: &str, out: &Path, target_dir: &Path, features: &[String]) -> Result<()> {
    let features = if features.is_empty() {
        Features::Default
    } else {
        Features::Listed(features.to_vec())
    };
    run_cargo_check_delta_config(workspace, level, out, target_dir, &Configuration::new(false, features)).map(|_| ())
}

/// The files of the records folder after a delta build (batch 5v, part F, rule 2).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Built {
    /// The record files of the units of this build: one file name for each unit that has a
    /// record file. Only these files are records of the tree.
    pub records: Vec<String>,
    /// The names of the files that are not a record of a unit of this build or of an earlier
    /// build of the same folder. No build of Semilla makes such a file. The files are removed.
    pub other: Vec<String>,
    /// [R78.1-2] The library files of the units of this build, from the messages of cargo: the
    /// intent crate (design 78) compiles against them.
    pub libraries: Vec<Library>,
}

/// [R78.1-2] One library file of a unit of a build (a `.rmeta` file of a library, or the file
/// of a proc-macro crate), from the messages of cargo.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Library {
    /// The crate name of the target (`-` becomes `_`).
    pub name: String,
    /// The file of the unit.
    pub file: PathBuf,
    /// True for a unit of a package of the workspace (the manifest is in the build folder).
    pub member: bool,
    /// True for a proc-macro crate.
    pub proc_macro: bool,
    /// The identity of the crate (`StableCrateId`) from its unit record: members only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identity: String,
    /// The features of the unit (a package can have two library units with two feature sets).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// [R78.1-2] The library files of each unit of the messages of a build. A build script, a
/// binary, and a test unit have no library file.
#[must_use]
pub fn unit_libraries(stdout: &str, workspace: &Path) -> Vec<Library> {
    let mut found = Vec::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(|r| r.as_str()) != Some("compiler-artifact") || message["profile"]["test"].as_bool() == Some(true) {
            continue;
        }
        let target = &message["target"];
        let kinds: Vec<&str> = target["kind"].as_array().into_iter().flatten().filter_map(|kind| kind.as_str()).collect();
        let proc_macro = kinds.contains(&"proc-macro");
        if !proc_macro && !kinds.iter().any(|kind| matches!(*kind, "lib" | "rlib")) {
            continue;
        }
        let member = message["manifest_path"]
            .as_str()
            .is_some_and(|path| Path::new(path).starts_with(workspace));
        let name = target["name"].as_str().unwrap_or("").replace('-', "_");
        let features: Vec<String> = message["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|feature| feature.as_str().map(str::to_string))
            .collect();
        for file in message
            .get("filenames")
            .and_then(|f| f.as_array())
            .into_iter()
            .flatten()
            .filter_map(|file| file.as_str())
        {
            let wanted = if proc_macro {
                !file.as_bytes().ends_with(b".rmeta")
            } else {
                file.as_bytes().ends_with(b".rmeta")
            };
            if wanted {
                found.push(Library {
                    name: name.clone(),
                    file: PathBuf::from(file),
                    member,
                    proc_macro,
                    identity: String::new(),
                    features: features.clone(),
                });
            }
        }
    }
    found.sort_by(|a, b| a.file.cmp(&b.file));
    found.dedup();
    found
}

/// The file with the names of the record files that Semilla knows from the builds of a records
/// folder. It is next to the records folder, in a folder that no build can write.
fn known_file(out: &Path) -> PathBuf {
    let mut name = out.file_name().map_or_default(std::ffi::OsStr::to_os_string);
    name.push(".known");
    out.with_file_name(name)
}

fn read_known(out: &Path) -> std::collections::BTreeSet<String> {
    std::fs::read_to_string(known_file(out)).map_or_default(|text| text.lines().map(str::to_string).collect())
}

/// [`run_cargo_check_delta`] for one build configuration. Use one build folder, one target
/// folder, and one records folder for each configuration.
///
/// The result names the record files of the units of this build. The driver writes one file
/// for each unit, with the name `<crate>.<kind>.<hash>.jsonl`. Semilla computes each name from
/// the unit messages of cargo. A file of the records folder with a different name is removed.
/// If no earlier build of the folder has a unit with that name, the result names the file: a
/// program of the build, and not the driver, made it.
///
/// # Errors
/// Returns the errors of [`run_cargo_check_delta`].
pub fn run_cargo_check_delta_config(workspace: &Path, level: &str, out: &Path, target_dir: &Path, config: &Configuration) -> Result<Built> {
    run_cargo_check_delta_config_with(workspace, level, out, target_dir, config, None::<&NoListener>)
}

/// [R96.2-1] A reader of the messages of cargo while a build runs (design 96). `line` gets each
/// line of the standard output of cargo when cargo writes it. `finish` comes after each run of
/// cargo, before Semilla reads the records folder: the reader ends each task that writes in
/// that folder.
pub trait UnitListener: Sync {
    fn line(&self, line: &str);
    fn finish(&self);
}

/// The reader of a build with no reader: the type has no value, so an `Option<&NoListener>` is
/// always `None`.
enum NoListener {}

impl UnitListener for NoListener {
    fn line(&self, _: &str) {
        match *self {}
    }
    fn finish(&self) {
        match *self {}
    }
}

/// [R96.2-1] The record files of the units of one message of cargo: the names of the files that
/// the driver wrote for the unit of a `compiler-artifact` message, as the full-output reader gives them
/// for the full output. Each other line gives no name. Cargo writes the message of a unit when
/// the compile of the unit ends (the driver ends with the compiler process), so each file of
/// the list is complete.
#[must_use]
pub fn message_units(line: &str) -> std::collections::BTreeSet<String> {
    if !line.starts_with('{') || !line.contains("\"compiler-artifact\"") {
        return std::collections::BTreeSet::new();
    }
    unit_files(line)
}

/// [`run_cargo_check_delta_config`] with a reader of the messages of cargo (R96.2-1).
///
/// # Errors
/// Returns the errors of [`run_cargo_check_delta_config`].
pub fn run_cargo_check_delta_config_with<L: UnitListener>(
    workspace: &Path,
    level: &str,
    out: &Path,
    target_dir: &Path,
    config: &Configuration,
    listener: Option<&L>,
) -> Result<Built> {
    let driver = find_driver()?;
    let fingerprint = driver_fingerprint(&driver)?;
    let mut known = read_known(out);
    let save =
        |known: &std::collections::BTreeSet<String>| std::fs::write(known_file(out), known.iter().fold(String::new(), |out, name| out + name + "\n"));
    let check = |known: &mut std::collections::BTreeSet<String>| match run_check_command(
        CheckRun {
            workspace,
            level,
            out,
            target_dir,
            nonce: &fingerprint,
            mode: Mode::Json,
            config,
            trait_table: false,
        },
        listener,
    ) {
        Ok(stdout) => Ok(stdout),
        Err(error) => {
            // The units that a failed build compiled have record files too.
            if let Some(failed) = error.downcast_ref::<FailedBuild>() {
                known.extend(unit_files(&failed.stdout));
                let _ = save(known);
            }
            Err(error)
        }
    };
    let mut stdout = check(&mut known)?;
    // A fresh unit of the workspace with no record file (design 37.11): a build with other
    // unit names (a different package version) removed the file, and then a tree came back
    // to the sources of the older build. Cargo does not compile the unit, so the driver
    // writes no records. The build folder goes away, and one more build makes each record.
    if fresh_without_records(&stdout, workspace, out) {
        match std::fs::remove_dir_all(target_dir) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        stdout = check(&mut known)?;
    }
    let units = unit_files(&stdout);
    let mut built = Built {
        libraries: unit_libraries(&stdout, &std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf())),
        ..Built::default()
    };
    for entry in std::fs::read_dir(out)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if units.contains(&name) && entry.file_type()?.is_file() {
            built.records.push(name);
            continue;
        }
        // [R112.1-1] The front end record of a unit of the build stays next to its record file.
        if front_unit(&name).is_some_and(|unit| units.contains(&unit)) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
        // [R112.1-1] The front end record of a unit of an earlier build is a file of Semilla too.
        if !known.contains(&name) && !front_unit(&name).is_some_and(|unit| known.contains(&unit)) {
            built.other.push(name);
        }
    }
    // One unit gives one file. If two files have the name of one unit, a program of the build
    // made one of them. Semilla uses none of them.
    let (records, double) = one_file_each(std::mem::take(&mut built.records));
    built.records = records;
    for name in double {
        std::fs::remove_file(out.join(&name))?;
        built.other.push(name);
    }
    built.records.sort();
    built.other.sort();
    known.extend(units);
    save(&known)?;
    // [R123-12] The doc test record of each library of the tree.
    if level == "n0" {
        doctests::DocRun {
            run: CheckRun {
                workspace,
                level,
                out,
                target_dir,
                nonce: &fingerprint,
                mode: Mode::Json,
                config,
                trait_table: false,
            },
            check: &stdout,
        }
        .record()?;
    }
    Ok(built)
}

/// A check build that cargo ran and that failed, with the standard output of cargo.
#[derive(Debug)]
struct FailedBuild {
    text: String,
    stdout: String,
}

impl std::fmt::Display for FailedBuild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for FailedBuild {}

/// The error text of a failed cargo run: the first compiler errors with their cause, then the
/// `error` lines of cargo. With `--message-format=json`, the compiler writes each diagnostic as
/// a JSON message to the standard output, and the standard error has only the last line
/// ("could not compile …"). So the text of the compiler errors comes from the JSON messages
/// (trial 4, D14).
pub(crate) fn error_text(stdout: &str, stderr: &str) -> String {
    let mut causes: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(|r| r.as_str()) != Some("compiler-message") {
            continue;
        }
        let Some(diagnostic) = message.get("message") else { continue };
        if diagnostic
            .get("level")
            .and_then(|l| l.as_str())
            .is_none_or(|level| !level.starts_with("error"))
        {
            continue;
        }
        let rendered = diagnostic
            .get("rendered")
            .and_then(|r| r.as_str())
            .or_else(|| diagnostic.get("message").and_then(|m| m.as_str()));
        // The summary "aborting due to N previous errors" is not a cause.
        if let Some(text) = rendered.filter(|text| !text.contains("aborting due to") && !causes.iter().any(|known| known == text.trim_end())) {
            causes.push(text.trim_end().to_string());
        }
        if causes.len() == 5 {
            break;
        }
    }
    let rest = first_errors(stderr);
    if causes.is_empty() {
        return rest;
    }
    format!("{}\n\n{rest}", causes.join("\n\n"))
}

/// [R112.2-1] The name of the front end record of the record file of a unit (`k.lib.1a2b.jsonl`
/// has `k.lib.1a2b.front.json`).
#[must_use]
pub fn front_file(unit: &str) -> String {
    format!("{}.front.json", unit.strip_suffix(".jsonl").unwrap_or(unit))
}

/// [R112.1-1] The name of the record file of the unit of a front end record
/// (`k.lib.1a2b.front.json` is the record of `k.lib.1a2b.jsonl`), of a doc test record
/// (R123-12), or of a file of the macro
/// record (`k.lib.1a2b.macros.json` and `k.lib.1a2b.macros.nodes`, R117.1-1). `None`: the file
/// is no such record.
fn front_unit(name: &str) -> Option<String> {
    name.strip_suffix(".front.json")
        .or_else(|| name.strip_suffix(".doctests.json"))
        .or_else(|| name.strip_suffix(".macros.json"))
        .or_else(|| name.strip_suffix(".macros.nodes"))
        .map(|stem| format!("{stem}.jsonl"))
}

/// [R117.1-1] The name of the macro record of the record file of a unit (`k.lib.1a2b.jsonl`
/// has `k.lib.1a2b.macros.json`).
#[must_use]
pub fn macros_file(unit: &str) -> String {
    format!("{}.macros.json", unit.strip_suffix(".jsonl").unwrap_or(unit))
}

/// The name of the record file of each unit in the JSON messages of cargo. The driver gives
/// the name `<crate>.<kind>.<hash>.jsonl` to the record file of a unit. The crate name is the
/// target name with `_` for each `-`. The kind is `test` for a test build, else the crate types.
/// The hash is the part after the last `-` of each artifact file name (`libname-<hash>.rmeta`).
///
/// A unit of a test build has two possible names. With a test harness, the compiler gets
/// `--test` and the kind is `test`. A target with `harness = false` gets no `--test`, and the
/// kind is the crate types. The messages of cargo do not say which case applies, so the result
/// has the two names. [`one_file_each`] accepts only one file for each unit.
///
/// A build script has no record file: the driver writes no record for it. The result has no
/// name for a target of the kind `custom-build`.
pub(crate) fn unit_files(stdout: &str) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(|r| r.as_str()) != Some("compiler-artifact") {
            continue;
        }
        let target = &message["target"];
        if target["kind"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|kind| kind.as_str() == Some("custom-build"))
        {
            continue;
        }
        let crate_name = target["name"].as_str().unwrap_or("").replace('-', "_");
        let types = target["crate_types"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|kind| kind.as_str())
            .collect::<Vec<_>>()
            .join("+");
        let test = message["profile"]["test"].as_bool() == Some(true);
        for file in message.get("filenames").and_then(|f| f.as_array()).into_iter().flatten() {
            let Some(file) = file.as_str() else { continue };
            let name = Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if let Some((_, hash)) = name.rsplit_once('-') {
                names.insert(format!("{crate_name}.{types}.{hash}.jsonl"));
                if test {
                    names.insert(format!("{crate_name}.test.{hash}.jsonl"));
                }
            }
        }
    }
    names
}

/// True if cargo did not compile a unit of the workspace (the unit is "fresh") and the records
/// folder has no file of the unit. A build script has no record file and does not count. A unit
/// of a package outside the build folder (a crate of the registry) has no records.
pub(crate) fn fresh_without_records(stdout: &str, workspace: &Path, out: &Path) -> bool {
    stdout.lines().any(|line| {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            return false;
        };
        if message.get("reason").and_then(|r| r.as_str()) != Some("compiler-artifact") || message["fresh"].as_bool() != Some(true) {
            return false;
        }
        let member = message["manifest_path"]
            .as_str()
            .is_some_and(|path| Path::new(path).starts_with(workspace));
        let names = unit_files(line);
        member && !names.is_empty() && !names.iter().any(|name| out.join(name).is_file())
    })
}

/// Divides the record file names of a build: the names of the units with one file, and the
/// names of the units with more than one file. The crate name and the hash of a file name
/// (`<crate>.<kind>.<hash>.jsonl`) identify the unit.
pub(crate) fn one_file_each(names: Vec<String>) -> (Vec<String>, Vec<String>) {
    let unit = |name: &str| {
        let mut parts = name.split('.');
        (parts.next().unwrap_or("").to_string(), parts.nth(1).unwrap_or("").to_string())
    };
    let mut count = std::collections::BTreeMap::new();
    for name in &names {
        *count.entry(unit(name)).or_insert(0usize) += 1;
    }
    names.into_iter().partition(|name| count[&unit(name)] == 1)
}

/// The fingerprint of the driver binary (its size and its time): the value of
/// `SEMILLA_MIR_RUN`, so a new driver compiles each crate of the workspace again.
///
/// # Errors
/// Returns an error when the metadata of `driver` cannot be read.
pub fn driver_fingerprint(driver: &Path) -> Result<String> {
    let meta = std::fs::metadata(driver)?;
    let modified = meta.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    Ok(format!("driver-{}-{modified}", meta.len()))
}

/// The output mode of the cargo command of a check build.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    /// `--message-format=json`.
    Json,
}

/// Runs the cargo command of a check build, and returns its standard output.
///
/// The command runs with a new environment (part A of batch 5v) and in the sandbox (design 27).
/// The text of an internal compiler error in the output of a build.
const ICE_TEXT: &str = "internal compiler error";

/// [R91.5-1] The split of the time of one `cargo check` from the timing lines of the driver: the
/// count of the member crates that the driver compiled, the sum of the time in rustc before the
/// driver, of the time of the driver, and of the time in rustc after the driver, the time of
/// the compiles of the members (the union of their times, a parallel build counts one time),
/// and the time of the cargo command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriverSplit {
    pub crates: u64,
    pub before: u64,
    pub driver: u64,
    pub after: u64,
    pub members: u64,
    pub total: u64,
    /// [R93.5-1] The parts of the time of the driver: the name, the sum of the times
    /// (nanoseconds), and the sum of the counts over the crates, in the order of the driver.
    pub parts: Vec<(String, u64, u64)>,
}

impl DriverSplit {
    /// The split of the timing lines of one build (nanoseconds). A line of another form does not
    /// count.
    #[must_use]
    pub fn of(lines: &str, started: std::time::SystemTime, ended: std::time::SystemTime) -> DriverSplit {
        let nanos = |time: std::time::SystemTime| {
            time.duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |value| crate::num::nanos_u64(value.as_nanos()))
        };
        let mut split = DriverSplit {
            total: nanos(ended).saturating_sub(nanos(started)),
            ..DriverSplit::default()
        };
        let mut spans: Vec<(u64, u64)> = Vec::new();
        for line in lines.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            let [tag, _, start, end, before, driver, after, ..] = parts.as_slice() else {
                continue;
            };
            let numbers: Option<Vec<u64>> = [start, end, before, driver, after].iter().map(|part| part.parse().ok()).collect();
            let (Some(numbers), true) = (numbers, *tag == "semilla-driver-timing") else {
                continue;
            };
            split.crates += 1;
            split.before += numbers[2];
            split.driver += numbers[3];
            split.after += numbers[4];
            spans.push((numbers[0], numbers[1].max(numbers[0])));
            // [R93.5-1] The field `parts=NAME:NANOS:COUNT,…` (a line of the driver of 14h has
            // none).
            if let Some(field) = parts.iter().find_map(|part| part.strip_prefix("parts=")) {
                split.add_parts(field);
            }
        }
        spans.sort_unstable();
        let mut end = 0;
        for (start, stop) in spans {
            if stop > end {
                split.members += stop - start.max(end);
                end = stop;
            }
        }
        split
    }

    /// [R93.5-1] Adds the parts of one timing line. A part of another form does not count.
    fn add_parts(&mut self, field: &str) {
        for part in field.split(',') {
            let words: Vec<&str> = part.split(':').collect();
            let [name, nanos, count] = words.as_slice() else { continue };
            let (Ok(nanos), Ok(count)) = (nanos.parse::<u64>(), count.parse::<u64>()) else {
                continue;
            };
            match self.parts.iter_mut().find(|(known, _, _)| known == name) {
                Some(found) => {
                    found.1 += nanos;
                    found.2 += count;
                }
                None => self.parts.push((name.to_string(), nanos, count)),
            }
        }
    }

    /// The sum of two splits.
    fn join(&mut self, other: &DriverSplit) {
        self.crates += other.crates;
        self.before += other.before;
        self.driver += other.driver;
        self.after += other.after;
        self.members += other.members;
        self.total += other.total;
        for (name, nanos, count) in &other.parts {
            self.add_parts(&format!("{name}:{nanos}:{count}"));
        }
    }
}

/// [R93.3-1] The file of the known keys of the store of Semilla for the next build in a target
/// folder (design 93.3): the driver writes a pointer line for a body with a known key.
static KNOWN_FILES: std::sync::Mutex<Vec<(PathBuf, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// [R93.3-1] The variable of the driver with the path of the file of the known keys.
pub const KNOWN_ENV: &str = "SEMILLA_MIR_KNOWN";

/// [R93.3-1] Gives the builds in a target folder the file of the known keys (`None`: no file).
pub fn set_known_file(target_dir: &Path, file: Option<&Path>) {
    let target = std::fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
    let mut all = KNOWN_FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    all.retain(|(folder, _)| *folder != target);
    if let Some(file) = file {
        all.push((target, file.to_path_buf()));
    }
}

fn known_keys_file(target_dir: &Path) -> Option<PathBuf> {
    let all = KNOWN_FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    all.iter().find(|(folder, _)| folder == target_dir).map(|(_, file)| file.clone())
}

/// [R91.5-1] The split of each `cargo check` of this process, by target folder.
static DRIVER_SPLITS: std::sync::Mutex<Vec<(PathBuf, DriverSplit)>> = std::sync::Mutex::new(Vec::new());

/// [R91.5-1] Takes the splits of the builds in a target folder (the sum, if the folder had more
/// than one build since the last call). `None`: no build with the timing lines.
pub fn take_driver_split(target_dir: &Path) -> Option<DriverSplit> {
    let target = std::fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
    let mut all = DRIVER_SPLITS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut found: Option<DriverSplit> = None;
    all.retain(|(folder, split)| {
        if *folder != target {
            return true;
        }
        found.get_or_insert_with(DriverSplit::default).join(split);
        false
    });
    found
}

/// The inputs of one check build.
#[derive(Clone, Copy)]
struct CheckRun<'a> {
    workspace: &'a Path,
    level: &'a str,
    out: &'a Path,
    target_dir: &'a Path,
    nonce: &'a str,
    mode: Mode,
    config: &'a Configuration,
    trait_table: bool,
}

/// Runs the check build with the driver. If the driver stops the compiler with an internal
/// compiler error, the build runs one more time with no forms of the equivalence check
/// (`SEMILLA_MIR_FORMS=off`): an extraction of Semilla never changes the result of a build
/// (design 61.9, part 0). Each body of a crate that the second run builds then has the mark
/// "no form: …". If the second build fails too, the error of the second build is the result.
fn run_check_command<L: UnitListener>(run: CheckRun<'_>, listener: Option<&L>) -> Result<String> {
    let level = run.level;
    // [R96.2-1] The reader ends its tasks after each run: the second run writes the files again.
    let once = |forms: bool| {
        let result = run_check_once(run, forms, listener);
        if let Some(listener) = listener {
            listener.finish();
        }
        result
    };
    match once(true) {
        Err(error)
            if level == "n0"
                && error
                    .downcast_ref::<FailedBuild>()
                    .is_some_and(|failed| failed.text.contains(ICE_TEXT) || failed.stdout.contains(ICE_TEXT)) =>
        {
            once(false)
        }
        other => other,
    }
}

fn run_check_once<L: UnitListener>(run: CheckRun<'_>, forms: bool, listener: Option<&L>) -> Result<String> {
    let level = run.level;
    if !matches!(level, "n0" | "n2" | "n3") {
        bail!("unknown level {level:?}: use n0, n2, or n3");
    }
    let driver = find_driver()?;
    let root = toolchain_root()?;
    let folders = check_build::Folders::create(run.out, run.target_dir)?;
    CARGO_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut command = folders.sandbox(run.workspace, &root, &driver)?;
    folders.command(&mut command, run, &root, &driver, forms);
    let timing_file = folders.timing_file(&mut command);
    // The build runs to its end. Then Semilla stops each process that the build left.
    let started = std::time::SystemTime::now();
    let output = match listener {
        Some(listener) => semilla_host::sandbox::run_and_stop_lines(&mut command, &|line: &str| listener.line(line)),
        None => semilla_host::sandbox::run_and_stop(&mut command),
    }
    .context("cannot run cargo")?;
    if let Some(file) = &timing_file {
        folders.record_timing(file, started);
    }
    if !output.status.success() {
        return Err(check_build::check_failure(run, &output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod driver_run_tests {
    use super::*;

    /// [R91.5-1] The split of a build joins the compiles of the member crates: two compiles that
    /// overlap count their union for the wall time, and the parts are sums over the crates.
    // rule+ R91.5-1
    #[test]
    fn the_split_of_a_build_joins_the_compiles_of_the_members() {
        let start = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(1_000);
        let end = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(10_000);
        let lines = "semilla-driver-timing a.lib.1.jsonl 2000 5000 1000 1500 500 7\nsemilla-driver-timing b.lib.2.jsonl 4000 6000 800 1000 200 8\n";
        let split = DriverSplit::of(lines, start, end);
        assert_eq!(
            split,
            DriverSplit {
                crates: 2,
                before: 1800,
                driver: 2500,
                after: 700,
                members: 4000,
                total: 9000,
                parts: Vec::new()
            }
        );
    }

    /// [R91.5-1] The negative case: a line of another form (an error text, a cut line) does not
    /// count, and a build with no line has no member time.
    // rule- R91.5-1
    #[test]
    fn a_line_of_another_form_does_not_count() {
        let start = std::time::UNIX_EPOCH;
        let end = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(500);
        let lines = "error: something\nsemilla-driver-timing a.lib.1.jsonl 10 20 x 1 1 2\nsemilla-driver-timing cut 10\n";
        assert_eq!(
            DriverSplit::of(lines, start, end),
            DriverSplit {
                total: 500,
                ..DriverSplit::default()
            }
        );
    }

    /// [R93.5-1] The parts of the driver of each timing line are sums over the crates, in the
    /// order of the first line.
    // rule+ R93.5-1
    #[test]
    fn the_parts_of_the_driver_are_sums_over_the_crates() {
        let start = std::time::UNIX_EPOCH;
        let end = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(100);
        let lines = "semilla-driver-timing a.lib.1.jsonl 10 20 1 2 3 7 parts=mir:5:2,text:7:1\nsemilla-driver-timing b.lib.2.jsonl 10 20 1 2 3 8 parts=text:3:4,mir:1:1\n";
        let split = DriverSplit::of(lines, start, end);
        assert_eq!(split.parts, vec![("mir".to_string(), 6, 3), ("text".to_string(), 10, 5)]);
    }

    /// [R93.5-1] The negative case: a part of another form does not count, and a line of 14h
    /// (no parts) has no parts.
    // rule- R93.5-1
    #[test]
    fn a_part_of_another_form_does_not_count() {
        let start = std::time::UNIX_EPOCH;
        let end = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(100);
        let lines =
            "semilla-driver-timing a.lib.1.jsonl 10 20 1 2 3 7 parts=mir:x:2,text,key:1:1\nsemilla-driver-timing b.lib.2.jsonl 10 20 1 2 3 8\n";
        assert_eq!(DriverSplit::of(lines, start, end).parts, vec![("key".to_string(), 1, 1)]);
    }

    // [R96.2-1] A message of cargo gives the record file of its unit: only the line of a
    // finished unit (`compiler-artifact`) gives a name, as the full output does.
    // rule+ R96.2-1
    // rule- R96.2-1
    #[test]
    fn a_message_of_a_finished_unit_gives_its_record_file() {
        let artifact = serde_json::json!({"reason": "compiler-artifact", "package_id": "path+file:///w/depot#0.1.0", "target": {"kind": ["lib"], "crate_types": ["lib"], "name": "depot"}, "profile": {"test": false}, "filenames": ["/t/debug/deps/libdepot-0a1b.rmeta"], "fresh": false}).to_string();
        assert_eq!(message_units(&artifact), unit_files(&artifact));
        assert_eq!(message_units(&artifact).into_iter().collect::<Vec<_>>(), ["depot.lib.0a1b.jsonl"]);
        // The negative case: a line of another kind, a build script, and a line of no JSON give
        // no file.
        let started = serde_json::json!({"reason": "build-script-executed", "package_id": "path+file:///w/depot#0.1.0"}).to_string();
        let script = serde_json::json!({"reason": "compiler-artifact", "target": {"kind": ["custom-build"], "crate_types": ["bin"], "name": "build-script-build"}, "profile": {"test": false}, "filenames": ["/t/debug/build/x-1/build_script_build-1"]}).to_string();
        for line in [
            started.as_str(),
            script.as_str(),
            "   Compiling depot v0.1.0",
            "{\"reason\":\"compiler-artifact\"",
        ] {
            assert!(message_units(line).is_empty(), "{line}");
        }
    }
}
