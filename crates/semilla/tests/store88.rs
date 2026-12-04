//! Design 88: the store by content. A step after a step builds and parses nothing of the tree
//! of the step before (R88.5-2), and the timing lines show the new work of a command (R88.6-1).
//! Each step has a tree intent file. The step command loads the syntax trees and runs the build
//! check; the compiled check of the stored steps runs in `semilla status --wait` (design 138), in
//! the process of the command (`SEMILLA_NO_WORKER`), so its timing lines are in the error output
//! of that command.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

const MANIFEST: &str = "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// Writes the tree intent file of the next step.
fn intent(repo: &Path, text: &str) {
    std::fs::create_dir_all(repo.join(".semilla/intent")).unwrap();
    std::fs::write(repo.join(".semilla/intent/step.intent"), text).unwrap();
}

/// A repository with the files `old` as the commit, and the files `new` and the tree intent file
/// `text` in the working tree. Each file is a pair of its path and its content.
fn repository(folder: &Path, old: &[(&str, &str)], new: &[(&str, &str)], text: &str) -> PathBuf {
    let repo = folder.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("Cargo.toml"), MANIFEST).unwrap();
    std::fs::write(repo.join(".gitignore"), "/target\n/.semilla/\n").unwrap();
    write_files(&repo, old);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "old"]);
    write_files(&repo, new);
    intent(&repo, text);
    repo
}

/// Writes each file of the list.
fn write_files(repo: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        std::fs::write(repo.join(path), content).unwrap();
    }
}

/// Runs `semilla ARGS` with no background worker, and with the timing lines when `timing` is
/// true. Gives the exit code and stderr.
fn semilla(repo: &Path, args: &[&str], timing: bool) -> (Option<i32>, String) {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    command
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"))
        .env("SEMILLA_NO_WORKER", "1");
    if timing {
        command.env("SEMILLA_TIMING", "1");
    } else {
        command.env_remove("SEMILLA_TIMING");
    }
    command
        .env_remove("SEMILLA_COMPILED")
        .env_remove("SEMILLA_NO_CHECK")
        .env_remove("SEMILLA_TEST_RULE_OFF");
    let z3 = root.join(".semilla/tools/z3");
    if z3.exists() {
        command.env("SEMILLA_Z3", z3);
    }
    let output = command.output().unwrap();
    (output.status.code(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// The error output of a step and of the compiled check of the stored steps after it.
struct Checked {
    step: String,
    status: String,
}

/// Runs the step `title` and then `semilla status --wait`, with the timing lines when `timing`
/// is true. Each command must pass.
fn checked_step_with(repo: &Path, title: &str, timing: bool) -> Checked {
    let (code, step) = semilla(repo, &["step", title], timing);
    assert_eq!(code, Some(0), "{step}");
    let (code, status) = semilla(repo, &["status", "--wait"], timing);
    assert_eq!(code, Some(0), "{status}");
    Checked { step, status }
}

/// Runs the step `title` and then `semilla status --wait`, with the timing lines.
fn checked_step(repo: &Path, title: &str) -> Checked {
    checked_step_with(repo, title, true)
}

/// The counts of the new work of a command (R88.6-1), by name: the sum over the lines of the
/// command. Each check of the command prints one line with the work since the line before it.
fn work(stderr: &str) -> std::collections::BTreeMap<String, u64> {
    let mut out = std::collections::BTreeMap::new();
    let lines: Vec<&str> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("[timing] count of the new work of the command ("))
        .collect();
    assert!(!lines.is_empty(), "no line of the new work:\n{stderr}");
    for part in lines.iter().flat_map(|line| line.trim_end_matches(')').split(", ")) {
        let (count, name) = part.split_once(' ').unwrap();
        *out.entry(name.to_string()).or_insert(0) += count.parse::<u64>().unwrap();
    }
    out
}

/// The loads of a syntax tree that parse its files, and the loads from the store.
fn loads(stderr: &str) -> (usize, usize) {
    let parsed = stderr
        .lines()
        .filter(|line| line.starts_with("[timing] load the syntax workspace: "))
        .count();
    let stored = stderr
        .lines()
        .filter(|line| line.starts_with("[timing] load the syntax workspace (from the store): "))
        .count();
    (parsed, stored)
}

/// The tree of the working folder (a commit of a copy of the index, with no change of the
/// repository).
fn tree_of_working_folder(repo: &Path) -> String {
    let index = repo.join(".git/semilla-test-index");
    let _ = std::fs::copy(repo.join(".git/index"), &index);
    let run = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(repo)
            .env("GIT_INDEX_FILE", &index)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    run(&["add", "-A"]);
    let tree = run(&["write-tree"]);
    let _ = std::fs::remove_file(&index);
    tree
}

const OLD: &str = "pub fn limit() -> u32 {\n    10\n}\n\npub fn kept(a: u32) -> u32 {\n    a + 1\n}\n";
const ONE: &str = "pub fn limit() -> u32 {\n    11\n}\n\npub fn kept(a: u32) -> u32 {\n    a + 1\n}\n";
const TWO: &str = "pub fn limit() -> u32 {\n    12\n}\n\npub fn kept(a: u32) -> u32 {\n    a + 1\n}\n";

/// The tree intent file of the step from `OLD` to `ONE`.
const TO_ONE: &str = "step \"Raise the limit.\" {\n    in fn limit { replace { 10 } => { 11 } }\n}\n";

/// The tree intent file of the step from `ONE` to `TWO`.
const ONE_TO_TWO: &str = "step \"Raise the limit again.\" {\n    in fn limit { replace { 11 } => { 12 } }\n}\n";

/// The tree intent file of the step from `OLD` to `TWO`.
const TO_TWO: &str = "step \"Raise the limit by two.\" {\n    in fn limit { replace { 10 } => { 12 } }\n}\n";

/// A repository with `OLD` as the commit, and `ONE` and its tree intent file in the working tree.
fn limit_repository(folder: &Path) -> PathBuf {
    repository(folder, &[("src/lib.rs", OLD)], &[("src/lib.rs", ONE)], TO_ONE)
}

// [R88.5-2] The new tree of step N is the old tree of step N+1: step N+1 builds nothing of it,
// parses no file of it, and runs no cargo command for it. Only the files of the new tree are
// parsed.
// rule+ R88.5-2
#[test]
fn a_step_after_a_step_builds_and_parses_nothing_of_the_tree_before() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let middle = tree_of_working_folder(&repo);
    checked_step(&repo, "one");
    write_files(&repo, &[("src/lib.rs", TWO)]);
    intent(&repo, ONE_TO_TWO);
    let last = tree_of_working_folder(&repo);
    let second = checked_step(&repo, "two");
    let both = format!("{}\n{}", second.step, second.status);
    // No build of the tree of step 0, and a build of the new tree.
    assert!(
        !both.lines().any(|line| line.contains(&format!("of tree {}", &middle[..8]))),
        "a build of the tree of the step before:\n{both}"
    );
    assert!(
        second
            .status
            .lines()
            .any(|line| line.starts_with("[timing] cargo check") && line.contains(&format!("of tree {}", &last[..8]))),
        "no build of the new tree:\n{both}"
    );
    // The step parses the new tree; the tree before comes from the store.
    let (parsed, stored) = loads(&second.step);
    assert_eq!(parsed, 1, "{}", second.step);
    assert!(stored >= 1, "{}", second.step);
    // The check of the step parses no file: each tree comes from the store.
    let counts = work(&second.status);
    assert_eq!(counts["files parsed"], 0, "{}", second.status);
    assert!(counts["files from the store"] >= 1, "{}", second.status);
}

// rule- R88.5-2
#[test]
fn the_first_step_parses_and_builds_each_tree() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let first = checked_step(&repo, "one");
    // Two trees: the step parses each one, and the check writes and builds each one.
    assert_eq!(loads(&first.step), (2, 0), "{}", first.step);
    let counts = work(&first.status);
    assert_eq!(counts["files parsed"], 0, "{}", first.status);
    assert_eq!(counts["files from the store"], 2, "{}", first.status);
    assert!(counts["trees written"] >= 2 && counts["cargo commands run"] >= 2, "{}", first.status);
}

/// The step `one` again, with the cache of the first step: the session of the repository goes
/// away, the cache stays.
fn warm_step(repo: &Path) -> Checked {
    checked_step(repo, "one");
    std::fs::remove_dir_all(repo.join(".semilla")).unwrap();
    intent(repo, TO_ONE);
    // [R93.1-2] Another intent text: the result of the step is not in the store, so the check
    // runs, with the stored parts of 14f and 14g.
    checked_step(repo, "one, again")
}

// [R88.6-1] The timing lines count the new work of a command: a warm step (the same step
// again, with the cache of the first) writes no tree, parses no file, runs no cargo command,
// and takes the equal bodies from the index.
// rule+ R88.6-1
#[test]
fn a_warm_step_has_no_new_work_in_its_timing_lines() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let warm = warm_step(&repo);
    assert_eq!(loads(&warm.step).0, 0, "{}", warm.step);
    let counts = work(&warm.status);
    assert_eq!(
        (counts["trees written"], counts["files parsed"], counts["cargo commands run"]),
        (0, 0, 0),
        "{}",
        warm.status
    );
    assert!(
        counts["bodies from the index"] >= 1 && counts["bodies decoded"] >= 1 && counts["files from the store"] == 2,
        "{}",
        warm.status
    );
}

// rule- R88.6-1
#[test]
fn a_step_with_a_new_tree_counts_its_new_work() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    checked_step(&repo, "one");
    std::fs::remove_dir_all(repo.join(".semilla")).unwrap();
    // Another change in the place of the first one: the tree after the step is new.
    write_files(&repo, &[("src/lib.rs", TWO)]);
    intent(&repo, TO_TWO);
    let other = checked_step(&repo, "two");
    assert_eq!(loads(&other.step).0, 1, "{}", other.step);
    let counts = work(&other.status);
    assert!(counts["trees written"] >= 1 && counts["cargo commands run"] >= 1, "{}", other.status);
}

// [R89.5-1] Design 89: the timing line of the new work counts each stored kind. A warm step
// (the same step again, with the cache of the first) takes each construction of the opaque
// inputs from the store and computes none.
// rule+ R89.5-1
#[test]
fn a_warm_step_takes_the_opaque_inputs_from_the_store() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let warm = warm_step(&repo);
    let counts = work(&warm.status);
    assert!(counts["opaque inputs from the store"] >= 1, "{}", warm.status);
    assert_eq!(counts["opaque inputs computed"], 0, "{}", warm.status);
}

// rule- R89.5-1
#[test]
fn the_first_step_computes_the_opaque_inputs() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let first = checked_step(&repo, "one");
    let counts = work(&first.status);
    assert!(counts["opaque inputs computed"] >= 1, "{}", first.status);
    assert_eq!(counts["opaque inputs from the store"], 0, "{}", first.status);
}

const OTHER: &str = "pub fn other(a: u32) -> u32 {\n    a * 2\n}\n";
const OTHER_TWO: &str = "pub fn other(a: u32) -> u32 {\n    a * 3\n}\n";

/// A repository with two files: `OLD` and `OTHER` as the commit, `ONE` and `OTHER` in the working
/// tree. Then the first step, and the files `lib` and `other` with the tree intent file `text` of
/// the next step.
fn two_files_and_a_step(folder: &Path, lib: &str, other: &str, text: &str) -> PathBuf {
    let lib_of = |text: &str| format!("pub mod other;\n{text}");
    let repo = repository(
        folder,
        &[("src/lib.rs", &lib_of(OLD)), ("src/other.rs", OTHER)],
        &[("src/lib.rs", &lib_of(ONE)), ("src/other.rs", OTHER)],
        TO_ONE,
    );
    checked_step(&repo, "one");
    write_files(&repo, &[("src/lib.rs", &lib_of(lib)), ("src/other.rs", other)]);
    intent(&repo, text);
    repo
}

// [R91.6-1] Design 91: a step after a step parses only the files of the new tree with a new
// content; each other file of the new tree comes from the store (the part of each file,
// R91.2-1). The counts of the line of the new work show it.
// rule+ R91.6-1
#[test]
#[ignore = "a tree step prints no timing line of the new work of the step command (R88.6-1)"]
fn a_new_tree_takes_the_files_that_do_not_change_from_the_store() {
    let dir = common::TestDir::new();
    let repo = two_files_and_a_step(dir.path(), TWO, OTHER, ONE_TO_TWO);
    let second = checked_step(&repo, "two");
    let counts = work(&second.step);
    // `src/other.rs` of the new tree comes from the store; `src/lib.rs` is new.
    assert_eq!(counts["files parsed"], 1, "{}", second.step);
    assert!(counts["files from the store"] >= 3, "{}", second.step);
}

// rule- R91.6-1
#[test]
#[ignore = "a tree step prints no timing line of the new work of the step command (R88.6-1)"]
fn a_new_tree_parses_each_file_with_a_new_content() {
    let dir = common::TestDir::new();
    let text =
        "step \"Raise the limit and the factor.\" {\n    in fn limit { replace { 11 } => { 12 } }\n    in fn other { replace { 2 } => { 3 } }\n}\n";
    let repo = two_files_and_a_step(dir.path(), TWO, OTHER_TWO, text);
    let second = checked_step(&repo, "two");
    assert_eq!(work(&second.step)["files parsed"], 2, "{}", second.step);
}

// [R91.5-1] Design 91: with the timing lines, the driver writes a timing line for each member
// crate that it compiles, and the check prints the split of its build.
// rule+ R91.5-1
#[test]
fn a_step_with_the_timing_lines_has_the_split_of_its_build() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let first = checked_step(&repo, "one").status;
    let line = first
        .lines()
        .find(|line| line.starts_with("[timing] the split of cargo check n0 of tree"))
        .unwrap_or_else(|| panic!("no split line:\n{first}"));
    // The library and its test target: two compiles of the member crate.
    let crates: u64 = line
        .split("the compiles of ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse().ok())
        .unwrap_or(0);
    assert!(
        crates >= 1 && line.contains("rustc before the driver") && line.contains("the dependencies and cargo"),
        "{line}"
    );
    assert!(
        first.contains("[timing] total of the builds: the driver (the sum over the member crates)"),
        "{first}"
    );
}

// rule- R91.5-1
#[test]
fn a_step_with_no_timing_lines_gives_the_driver_no_file() {
    fn any_timing_file(dir: &Path) -> bool {
        std::fs::read_dir(dir).into_iter().flatten().flatten().any(|entry| {
            let path = entry.path();
            entry.file_name().to_string_lossy().starts_with("semilla-driver-timing")
                || (path.is_dir() && !path.is_symlink() && any_timing_file(&path))
        })
    }
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let first = checked_step_with(&repo, "one", false);
    assert!(!first.step.contains("the split of"), "{}", first.step);
    assert!(!first.status.contains("the split of"), "{}", first.status);
    assert!(
        !any_timing_file(&dir.path().join("cache")),
        "a timing file of the driver with no timing lines"
    );
}

/// The counts of a timing line of a phase: `[timing] total of PHASE (N times, COUNT NAME, ...)`.
fn phase_counts(stderr: &str, phase: &str) -> std::collections::BTreeMap<String, u64> {
    let mut out = std::collections::BTreeMap::new();
    for line in stderr
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("[timing] total of {phase} (")))
    {
        let inner = line.split("): ").next().unwrap_or_default();
        for part in inner.split(", ").skip(1) {
            if let Some((count, name)) = part.split_once(' ') {
                *out.entry(name.to_string()).or_insert(0) += count.parse::<u64>().unwrap_or(0);
            }
        }
    }
    out
}

/// The first step, then the step from `ONE` to `TWO`. Gives the second step and its check.
fn two_steps(repo: &Path) -> Checked {
    checked_step(repo, "one");
    write_files(repo, &[("src/lib.rs", TWO)]);
    intent(repo, ONE_TO_TWO);
    checked_step(repo, "two")
}

// [R93.1-2] A step after a step takes the result of the check of the step before from the
// store: the session result of the two steps checks only the new step. The timing lines count
// the stored step results (R93.6-1).
// rule+ R93.1-2
// rule+ R93.6-1
#[test]
fn a_step_after_a_step_takes_the_result_of_the_step_before_from_the_store() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let second = two_steps(&repo).status;
    let counts = phase_counts(&second, "the stored step results (design 93)");
    assert_eq!(counts.get("step results from the store"), Some(&1), "{second}");
    assert_eq!(counts.get("step results computed"), Some(&1), "{second}");
}

// rule- R93.1-2
// rule- R93.6-1
#[test]
fn the_first_step_computes_its_result() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let first = checked_step(&repo, "one").status;
    let counts = phase_counts(&first, "the stored step results (design 93)");
    assert_eq!(counts.get("step results from the store"), None, "{first}");
    assert_eq!(counts.get("step results computed"), Some(&1), "{first}");
}

// [R93.3-1] The driver asks the store before it prints: the build of the new tree of a step
// after a step takes the record of each body with a known key from the store, and writes only
// the records that are new. The timing lines count them (R93.6-1).
// rule+ R93.3-1
#[test]
fn a_step_after_a_step_writes_only_the_new_body_records() {
    let dir = common::TestDir::new();
    let repo = limit_repository(dir.path());
    let second = two_steps(&repo).status;
    let counts = phase_counts(&second, "the body records of the store (design 93)");
    assert!(counts.get("records from the store").is_some_and(|count| *count >= 1), "{second}");
}

// rule- R93.3-1
#[test]
fn a_changed_body_gives_a_new_record() {
    let dir = common::TestDir::new();
    // The new tree changes one body: its key is new, so its record is written.
    let repo = limit_repository(dir.path());
    let first = checked_step(&repo, "one").status;
    let counts = phase_counts(&first, "the body records of the store (design 93)");
    assert!(counts.get("records written").is_some_and(|count| *count >= 1), "{first}");
}

// [R99.8-1] A line above each body keeps each key (each place is relative to its item, design
// 99.8): each record of the new tree comes from the store, at the places of the new tree, and
// no record is written.
// rule+ R99.8-1
#[test]
fn a_line_above_each_body_moves_the_stored_records() {
    let dir = common::TestDir::new();
    let repo = repository(
        dir.path(),
        &[("src/lib.rs", OLD)],
        &[("src/lib.rs", &format!("// a new first line\n{OLD}"))],
        "step \"Add a first line.\" {\n    add comment \"// a new first line\" before { pub fn limit … }\n}\n",
    );
    let first = checked_step(&repo, "one").status;
    let counts = phase_counts(&first, "the body records of the store (design 93)");
    assert!(counts.get("records from the store").is_some_and(|count| *count >= 2), "{first}");
    assert!(
        counts.get("stored records moved to new places").is_some_and(|count| *count >= 2),
        "{first}"
    );
}
