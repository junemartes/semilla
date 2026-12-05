//! Design 96: the step as one graph of tasks. The builds run while Semilla does the work that
//! does not read their results, and the output does not wait for a store write that it does not
//! read. Each test runs the `semilla` binary on a small crate with the timing lines on, and
//! reads the time line of the tasks (R96.7-1). Each step has a tree intent file; the compiled
//! check of the stored steps runs in `semilla status --wait` (design 138), in the process of the
//! command (`SEMILLA_NO_WORKER`), so its timing lines are in the error output of that command.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

const MANIFEST: &str = "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const OLD: &str = "pub fn size(a: u32) -> u32 {\n    a + 1\n}\n\npub fn twice(a: u32) -> u32 {\n    a * 2\n}\n";
const NEW: &str = "pub fn size(a: u32) -> u32 {\n    a + 2\n}\n\npub fn twice(a: u32) -> u32 {\n    a * 2\n}\n";
const NEXT: &str = "pub fn size(a: u32) -> u32 {\n    a + 2\n}\n\npub fn twice(a: u32) -> u32 {\n    let b = a;\n    b * 2\n}\n";

/// The tree intent file of the step from `OLD` to `NEW`.
const ONE_MORE: &str = "step \"Add one more.\" {\n    in fn size { replace { 1 } => { 2 } }\n}\n";

/// The tree intent file of the step from `NEW` to `NEXT`.
const LOCAL: &str = "step \"Add a local.\" {\n    in fn twice { replace { a * 2 } => { let b = a; b * 2 } }\n}\n";

/// The tree intent file of the step from `macro_crate(1)` to `macro_crate(2)`.
const MACRO: &str = "step \"Change the macro.\" {\n    in macro make { replace { 1 } => { 2 } }\n}\n";

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository with `old` as the commit, and `new` and the tree intent file `intent` in the
/// working tree.
fn repository(folder: &Path, old: &str, new: &str, intent: &str) -> PathBuf {
    let repo = folder.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("Cargo.toml"), MANIFEST).unwrap();
    std::fs::write(repo.join(".gitignore"), "/target\n/.semilla/\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), old).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "old"]);
    edit(&repo, new, intent);
    repo
}

/// Writes `src/lib.rs` and the tree intent file of the next step.
fn edit(repo: &Path, text: &str, intent: &str) {
    std::fs::write(repo.join("src/lib.rs"), text).unwrap();
    std::fs::create_dir_all(repo.join(".semilla/intent")).unwrap();
    std::fs::write(repo.join(".semilla/intent/step.intent"), intent).unwrap();
}

/// The cache folder of the tests of a repository.
fn cache(repo: &Path) -> PathBuf {
    repo.parent().unwrap().join("cache")
}

/// Runs `semilla ARGS` with the timing lines and with no background worker. Gives the exit code,
/// stdout, and stderr.
fn semilla(repo: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    command
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .env("SEMILLA_CACHE_DIR", cache(repo))
        .env("SEMILLA_TIMING", "1")
        .env("SEMILLA_NO_WORKER", "1");
    command
        .env_remove("SEMILLA_COMPILED")
        .env_remove("SEMILLA_NO_CHECK")
        .env_remove("SEMILLA_TEST_RULE_OFF");
    let z3 = root.join(".semilla/tools/z3");
    if z3.exists() {
        command.env("SEMILLA_Z3", z3);
    }
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Runs the step `intent`, then the compiled check of the stored steps (`status --wait`). Gives
/// the error output of the check.
fn checked_step(repo: &Path, intent: &str) -> String {
    let (code, out, err) = semilla(repo, &["step", intent]);
    assert_eq!(code, Some(0), "{out}\n{err}");
    let (code, out, err) = semilla(repo, &["status", "--wait"]);
    assert_eq!(code, Some(0), "{out}\n{err}");
    err
}

/// The runs of the tasks of the time line (R96.7-1): the name, the start, and the end.
fn runs(stderr: &str) -> Vec<(String, f64, f64)> {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("[timing] task "))
        .filter_map(|rest| {
            let (name, times) = rest.rsplit_once(": from ")?;
            let (start, end) = times.strip_suffix(" s")?.split_once(" s to ")?;
            Some((name.to_string(), start.parse().ok()?, end.parse().ok()?))
        })
        .collect()
}

/// The runs of one task.
fn task<'a>(all: &'a [(String, f64, f64)], name: &str) -> Vec<&'a (String, f64, f64)> {
    all.iter().filter(|(found, _, _)| found == name).collect()
}

/// The count `name` of the first timing line of a phase that has it, or zero. A command can
/// print more than one line of a phase: each check of the command prints its totals.
fn count(stderr: &str, phase: &str, name: &str) -> u64 {
    let prefixes = [format!("[timing] total of {phase} ("), format!("[timing] count of {phase} (")];
    stderr
        .lines()
        .filter_map(|line| prefixes.iter().find_map(|prefix| line.strip_prefix(prefix.as_str())))
        .find_map(|inner| {
            let inner = inner.rsplit_once(')').map_or(inner, |(inner, _)| inner);
            inner
                .split(", ")
                .find_map(|part| part.strip_suffix(name).and_then(|number| number.trim().parse().ok()))
        })
        .unwrap_or(0)
}

/// The files of the folders with the name `name` in the cache, to a depth of 4.
fn files_named(folder: &Path, name: &str, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if path.file_name().is_some_and(|found| found == name) {
            out.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()));
        } else if depth > 0 {
            files_named(&path, name, depth - 1, out);
        }
    }
}

// rule+ R96.1-1
// rule+ R96.2-1
// rule+ R96.3-1
// rule+ R96.9-1
#[test]
fn a_step_after_a_step_runs_its_tasks_while_the_new_tree_builds() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), OLD, NEW, ONE_MORE);
    checked_step(&repo, "add one more");
    edit(&repo, NEXT, LOCAL);
    let err = checked_step(&repo, "add a local");
    let all = runs(&err);
    // R96.1-1: the task of the builds starts before this thread loads the syntax trees.
    let builds = task(&all, "the builds of a step");
    assert_eq!(builds.len(), 1, "{err}");
    let loads = task(&all, "the load of a syntax tree");
    assert!(loads.iter().any(|(_, start, _)| *start >= builds[0].1), "{err}");
    // R96.2-1: the task of each unit starts at its message, while cargo builds.
    assert!(
        count(
            &err,
            "the tasks of the units at their messages (design 96)",
            "units done during the build"
        ) >= 1,
        "{err}"
    );
    // R96.3-1: the opaque inputs come from the guess while the tree builds, and a run uses them.
    let guess = task(&all, "the guess of the opaque inputs");
    assert_eq!(guess.len(), 1, "{err}");
    assert!(guess[0].1 < task(&all, "a build")[0].2, "{err}");
    assert!(count(&err, "the construction of the opaque inputs", "reused") >= 1, "{err}");
    // R96.9-1: the check stores the result of the change set: the session report.
    let mut reports = Vec::new();
    files_named(&cache(&repo), "reports", 4, &mut reports);
    assert!(
        reports.iter().any(|file| file.file_name().is_some_and(|name| name == "session.json")),
        "{reports:?}"
    );
}

// rule- R96.1-1
// rule- R96.3-1
#[test]
fn the_first_step_makes_no_guess_and_a_stored_step_starts_no_build() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), OLD, NEW, ONE_MORE);
    let err = checked_step(&repo, "add one more");
    // R96.3-1: the tree before the step builds too, so no guess runs.
    assert!(task(&runs(&err), "the guess of the opaque inputs").is_empty(), "{err}");
    assert_eq!(task(&runs(&err), "the builds of a step").len(), 1, "{err}");
    // R96.1-1: the same step again takes its result from the store: no task of the builds.
    let (code, _, _) = semilla(&repo, &["undo"]);
    assert_eq!(code, Some(0));
    let err = checked_step(&repo, "add one more");
    assert!(task(&runs(&err), "the builds of a step").is_empty(), "{err}");
}

// rule- R96.9-1
#[test]
fn a_rejected_step_stores_no_result_of_its_change_set() {
    let dir = common::TestDir::new();
    let new = format!("{OLD}\n#[cfg(feature = \"x\")]\npub fn host() {{}}\n");
    // A false statement: the new tree has `fn host`, not `fn other_host`.
    let repo = repository(dir.path(), OLD, &new, "step \"Add a host.\" {\n    add fn other_host\n}\n");
    let (code, out, err) = semilla(&repo, &["step", "add a host"]);
    assert_eq!(code, Some(1), "{out}\n{err}");
    assert!(out.starts_with("rejected"), "{out}");
    let (code, out, err) = semilla(&repo, &["status", "--wait"]);
    assert_eq!(code, Some(0), "{out}\n{err}");
    assert!(out.starts_with("no open change set"), "{out}");
    let mut reports = Vec::new();
    files_named(&cache(&repo), "reports", 4, &mut reports);
    assert!(reports.is_empty(), "{reports:?}");
}

/// The name of the counts of the places of the source files in the timing lines (R127-1).
const PLACES: &str = "the places of the source files";

/// The counts of the stored compares of the expanded code in the timing lines (R127-7).
const STORED: &str = "the stored compares of the expanded code";

/// A crate with one macro, four calls of it, and one function: the step changes the macro body,
/// so the expanded code of each call changes.
fn macro_crate(value: u32) -> String {
    let calls = ["one", "two", "three", "four"].map(|name| format!("make!({name});\n")).concat();
    format!(
        "macro_rules! make {{\n    ($name:ident) => {{\n        pub fn $name() -> u32 {{\n            {value}\n        }}\n    }};\n}}\n\n{calls}\npub fn size(a: u32) -> u32 {{\n    a + 1\n}}\n"
    )
}

#[test]
fn the_compare_of_expanded_code_computes_each_item_range_one_time_and_a_stored_step_runs_no_compare() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &macro_crate(1), &macro_crate(2), MACRO);
    let err = checked_step(&repo, "change the macro");
    // R127-1: one compare of the expanded code. The line index of each file and the byte range
    // of each item of each side come one time for each unit, not one time for each call.
    // [R147-3] The compare parses no text of an expansion: the counts have no line index and no
    // item range of a virtual crate.
    assert_eq!(count(&err, "the compare of the expanded code", "times"), 1, "{err}");
    assert_eq!(count(&err, STORED, "computed"), 1, "{err}");
    // The crate has one file and two units (the library and its test unit), so each side of each
    // unit has one line index: 4. The line of each call place, each definition place, and each
    // note, and the item range of an attribute input, come from that index.
    assert_eq!(count(&err, PLACES, "line indexes"), 4, "{err}");
    assert_eq!(count(&err, PLACES, "item ranges"), 24, "{err}");
    // R127-7: the same step again reads the outcome of the compare from the store: no compare and
    // no item range. [R147-3] No reader of a stored outcome puts lines of expanded code under the
    // entries, so no line index comes after the read.
    let (code, _, _) = semilla(&repo, &["undo"]);
    assert_eq!(code, Some(0));
    let err = checked_step(&repo, "change the macro");
    assert_eq!(count(&err, "the compare of the expanded code", "times"), 0, "{err}");
    assert_eq!(count(&err, STORED, "from the store"), 1, "{err}");
    assert_eq!(count(&err, PLACES, "line indexes"), 0, "{err}");
    assert_eq!(count(&err, PLACES, "item ranges"), 0, "{err}");
    // The text of the outcome with the store is the text of a computed outcome (`--fresh`: no
    // store).
    let (code, stored, err) = semilla(&repo, &["expand", "--macros", "--step", "0"]);
    assert_eq!(code, Some(0), "{stored}\n{err}");
    let (code, fresh, err) = semilla(&repo, &["--fresh", "expand", "--macros", "--step", "0"]);
    assert_eq!(code, Some(0), "{fresh}\n{err}");
    assert!(stored.contains("make!"), "{stored}");
    assert_eq!(stored, fresh);
}

#[test]
fn the_feature_graphs_of_the_other_configurations_start_at_the_same_time() {
    let dir = common::TestDir::new();
    let old = "#[cfg(feature = \"extra\")]\npub fn more() -> u32 {\n    1\n}\n";
    let new = "#[cfg(feature = \"extra\")]\npub fn more() -> u32 {\n    2\n}\n";
    let intent = "step \"Change the extra code.\" {\n    in fn more { replace { 1 } => { 2 } }\n}\n";
    let repo = repository(dir.path(), old, new, intent);
    std::fs::write(repo.join("Cargo.toml"), format!("{MANIFEST}\n[features]\nextra = []\nother = []\n")).unwrap();
    git(&repo, &["add", "Cargo.toml"]);
    git(&repo, &["commit", "-q", "--amend", "--no-edit"]);
    let err = checked_step(&repo, "change the extra code");
    // R127-8: the code of the edit is in no checked configuration, so the check reads the feature
    // graph of each other configuration: the runs that the store does not have start together.
    assert_eq!(
        count(&err, "the feature graphs of the other configurations", "runs at the same time"),
        8,
        "{err}"
    );
}

/// The sum of the counts of a part of the driver (R93.5-1) over the builds of a command.
fn driver_part(stderr: &str, part: &str) -> u64 {
    let mark = format!(", {part} ");
    stderr
        .lines()
        .filter(|line| line.starts_with("[timing] the parts of the driver of "))
        .filter_map(|line| {
            let rest = &line[line.find(&mark)? + mark.len()..];
            let open = rest.find('(')?;
            rest[open + 1..].split(' ').next()?.parse::<u64>().ok()
        })
        .sum()
}

#[test]
fn the_key_of_a_body_computes_the_place_of_each_span_one_time_in_a_compile() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &macro_crate(1), &macro_crate(2), MACRO);
    let err = checked_step(&repo, "change the macro");
    // R127-4: the four bodies of the macro share the spans of the macro definition. The driver
    // computes the place of each span one time in a compile, not one time for each body.
    // Two trees of 14 bodies each: 28 keys and 92 places of spans (46 in each compile).
    assert_eq!((driver_part(&err, "key"), driver_part(&err, "key.span")), (28, 92), "{err}");
    // A step after an edit of one body: one compile of 14 keys and 46 places; the driver prints
    // 3 bodies, and 8 bodies are pointers to their stored records.
    edit(
        &repo,
        &macro_crate(2).replace("a + 1", "a + 3"),
        "step \"Add two.\" {\n    in fn size { replace { 1 } => { 3 } }\n}\n",
    );
    let err = checked_step(&repo, "add two");
    let counts = (driver_part(&err, "key"), driver_part(&err, "key.span"), driver_part(&err, "text"));
    assert_eq!(counts, (14, 46, 3), "{err}");
    assert_eq!(driver_part(&err, "pointers"), 8, "{err}");
}

#[test]
fn a_line_above_a_macro_definition_keeps_the_stored_records_of_the_bodies_of_the_macro() {
    let dir = common::TestDir::new();
    // The function `size` is above the macro definition.
    let first = |value: u32| {
        let text = macro_crate(value);
        let (made, size) = text.split_once("pub fn size").expect("a function");
        format!("pub fn size{size}\n{made}")
    };
    let repo = repository(dir.path(), &first(1), &first(2), MACRO);
    let err = checked_step(&repo, "change the macro");
    // R127-10: one writer thread writes the new body records of the command.
    assert_eq!(count(&err, "the database of the store", "writer threads"), 1, "{err}");
    // R127-9: a new line in `size` moves each span of the macro definition. The key of a body
    // of the macro reads the place of each span relative to its item, and its MIR and HIR with no
    // span: of the 12 bodies with a key, 8 are pointers to their stored records and 2 are new
    // records (one of them `size`). With the MIR and the HIR hashed with spans: 0 pointers and 10
    // new records.
    edit(
        &repo,
        &first(2).replace("    a + 1\n", "    let _b = a;\n    a + 1\n"),
        "step \"Add a local.\" {\n    in fn size { add { let _b = a; } }\n}\n",
    );
    let err = checked_step(&repo, "add a local");
    let counts = (
        driver_part(&err, "key"),
        driver_part(&err, "text"),
        driver_part(&err, "pointers"),
        count(&err, "the body records of the store (design 93)", "records written"),
    );
    assert_eq!(counts, (14, 3, 8, 2), "{err}");
}
