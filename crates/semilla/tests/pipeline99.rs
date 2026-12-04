//! Design 99: the step as one pipeline, part 2. Each test runs the `semilla` binary on a small
//! crate with the timing lines on, and reads the time line of the tasks (R96.7-1). Each step has
//! a tree intent file; the compiled check of the stored steps runs in `semilla status --wait`
//! (design 138), in the process of the command (`SEMILLA_NO_WORKER`).

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

const MANIFEST: &str = "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const OLD: &str = "pub fn size(a: u32) -> u32 {\n    a + 1\n}\n\npub fn twice(a: u32) -> u32 {\n    a * 2\n}\n";
const NEW: &str = "pub fn size(a: u32) -> u32 {\n    a + 2\n}\n\npub fn twice(a: u32) -> u32 {\n    a * 2\n}\n";
const NEXT: &str = "pub fn size(a: u32) -> u32 {\n    a + 2\n}\n\npub fn twice(a: u32) -> u32 {\n    let b = a;\n    b * 2\n}\n";
/// `NEW` with a new value in a body.
const CHANGED: &str = "pub fn size(a: u32) -> u32 {\n    a + 2\n}\n\npub fn twice(a: u32) -> u32 {\n    a * 3\n}\n";

/// The tree intent file of the step from `OLD` to `NEW`.
const ONE_MORE: &str = "step \"Add one more.\" {\n    in fn size { replace { 1 } => { 2 } }\n}\n";

/// The tree intent file of the step from `NEW` to `NEXT`.
const LOCAL: &str = "step \"Add a local.\" {\n    in fn twice { replace { a * 2 } => { let b = a; b * 2 } }\n}\n";

/// The tree intent file of the step from `NEW` to `CHANGED`.
const THREE: &str = "step \"Three times.\" {\n    in fn twice { replace { 2 } => { 3 } }\n}\n";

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

/// The environment of each run of the binary.
fn environment(command: &mut Command, repo: &Path) {
    let root = workspace_root();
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
}

/// Runs `semilla ARGS` with the timing lines and with no background worker. Gives the exit code, stdout, and stderr.
fn semilla(repo: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    environment(&mut command, repo);
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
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

/// Runs the step `intent`, then the compiled check of the stored steps (`status --wait`). Gives
/// the error outputs of the step and of the check.
fn checked_step(repo: &Path, intent: &str) -> (String, String) {
    let (code, out, step) = semilla(repo, &["step", intent]);
    assert_eq!(code, Some(0), "{out}\n{step}");
    let (code, out, check) = semilla(repo, &["status", "--wait"]);
    assert_eq!(code, Some(0), "{out}\n{check}");
    (step, check)
}

// rule+ R99.1-1
// rule+ R99.3-1
// rule+ R99.7-1
#[test]
fn a_step_after_a_step_writes_its_tree_one_time_and_reads_the_old_records_while_it_builds() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), OLD, NEW, ONE_MORE);
    checked_step(&repo, "add one more");
    edit(&repo, CHANGED, THREE);
    let (step, check) = checked_step(&repo, "three times");
    let (steps, all) = (runs(&step), runs(&check));
    // R99.3-1: one write of the tree of the working files in the step.
    assert_eq!(task(&steps, "the tree of the working files").len(), 1, "{step}");
    // R99.1-1: the records of the tree before the step are read while the new tree builds.
    let early = task(&all, "the read of the records before the step");
    let build = task(&all, "a build");
    assert!(early.len() == 1 && build.len() == 1, "{check}");
    assert!(early[0].1 < build[0].2, "{check}");
    // R99.7-1: each part of the main chain is a task on the time line of the step or the check.
    for name in ["the start of the step command", "the build check", "the end of the command"] {
        assert!(!task(&steps, name).is_empty(), "no run of `{name}`:\n{step}");
    }
    for name in [
        "the build code test",
        "the end of a build",
        "read the records of a step",
        "the syntax diff of the step",
        "the compare of the bodies of the step",
        "the facts of the core check",
        "the write of a step result",
        "the organization of a change set",
        "the end of the check of a change set",
        "the review data of a change set",
        "the end of the command",
    ] {
        assert!(!task(&all, name).is_empty(), "no run of `{name}`:\n{check}");
    }
}

// rule- R99.1-1
#[test]
fn the_first_step_reads_no_records_before_its_builds() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), OLD, NEW, ONE_MORE);
    let (_, check) = checked_step(&repo, "add one more");
    // The tree before the first step builds in the check: its folder is not complete at the
    // start, so the task reads nothing (and starts no build).
    let all = runs(&check);
    assert!(task(&all, "the read of the records before the step").is_empty(), "{check}");
    assert_eq!(task(&all, "a build").len(), 2, "{check}");
}

/// A tool call: the name of the tool, its arguments, and the text of `src/lib.rs` and of the
/// tree intent file before the call.
type Call<'a> = (&'a str, serde_json::Value, Option<(&'a str, &'a str)>);

/// Runs `semilla mcp` with the tool calls, and gives the text and the error state of each answer.
fn mcp_calls(repo: &Path, calls: &[Call<'_>]) -> Vec<(String, bool)> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command
        .current_dir(repo)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    environment(&mut command, repo);
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |message: serde_json::Value| -> serde_json::Value {
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}),
    );
    let mut out = Vec::new();
    for (index, (name, arguments, file)) in calls.iter().enumerate() {
        // The text of `src/lib.rs` and the tree intent file before the call: an edit between two
        // calls of one server.
        if let Some((text, intent)) = file {
            edit(repo, text, intent);
        }
        let answer =
            ask(serde_json::json!({"jsonrpc": "2.0", "id": index + 2, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
        out.push((
            answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(),
            answer["result"]["isError"] == true,
        ));
    }
    drop(stdin);
    child.wait().unwrap();
    out
}

// rule- R99.3-1
#[test]
fn each_step_of_one_server_writes_its_own_tree() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), OLD, NEW, ONE_MORE);
    // One process with two steps: the tree of the first step is not the tree of the second one.
    let answers = mcp_calls(
        &repo,
        &[
            ("step", serde_json::json!({"intent": "add one more"}), None),
            ("step", serde_json::json!({"intent": "add a local"}), Some((NEXT, LOCAL))),
        ],
    );
    assert!(!answers[0].1, "{}", answers[0].0);
    assert!(!answers[1].1, "{}", answers[1].0);
    assert!(!answers[1].0.contains("no change since the last step"), "{}", answers[1].0);
    assert!(answers[1].0.contains("step 1"), "{}", answers[1].0);
}
