//! `semilla tag` for the steps of a session: the tag of the change set of the agent, with the
//! real binary on a small git repository.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn cache_dir(repo: &Path) -> PathBuf {
    repo.parent().unwrap().join("cache")
}

/// Runs semilla (one mode, design 83: the build, the MIR, and the build check).
fn semilla_env(repo: &Path, args: &[&str]) -> Output {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    command.env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"));
    command.env("SEMILLA_CACHE_DIR", cache_dir(repo));
    command.output().unwrap()
}

/// Runs semilla and returns stdout. Panics with the output if the exit code is not `expect`.
#[track_caller]
fn run(repo: &Path, args: &[&str], expect: i32) -> String {
    let output = semilla_env(repo, args);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(expect),
        "semilla {args:?}\n--- stdout\n{stdout}\n--- stderr\n{stderr}"
    );
    stdout
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(repo).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn write(repo: &Path, path: &str, text: &str) {
    let full = repo.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn commit_all(repo: &Path, message: &str) -> String {
    git(repo, &["add", "-A"]);
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            message,
        ],
    );
    git(repo, &["rev-parse", "HEAD"])
}

/// The note of a commit, as JSON.
fn note(repo: &Path, commit: &str) -> serde_json::Value {
    serde_json::from_str(&git(repo, &["notes", "--ref=semilla", "show", commit])).unwrap()
}

const TOTAL_V0: &str = "pub fn total(items: &[u32]) -> u32 {\n    let mut s = 0;\n    for x in items {\n        s += x;\n    }\n    s\n}\n";
const TOTAL_V1: &str = "pub fn total(items: &[u32]) -> u32 {\n    let mut s = 0;\n    for x in items {\n        if *x > 2 {\n            s += x;\n        }\n    }\n    s\n}\n";
/// The tree intent file of the edit from `TOTAL_V0` to `TOTAL_V1`.
const SKIP: &str = "step \"Skip the small items.\" {\n    in fn total { wrap { s += x; } => { if *x > 2 { … } } }\n}\n";

/// A repository with one crate `shop` and one commit (the root commit). Returns the folder.
fn setup() -> common::TestDir {
    let dir = common::TestDir::new();
    let repo = &dir.path().join("repo");
    write(
        repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nnightly = []\n",
    );
    write(repo, ".gitignore", "/target\n/.semilla/\n");
    write(repo, "src/lib.rs", &format!("pub mod cart;\n\n{TOTAL_V0}"));
    write(
        repo,
        "src/cart.rs",
        "pub fn price(n: u32) -> u32 {\n    n * 2\n}\n\npub fn fee(n: u32) -> u32 {\n    n + 1\n}\n",
    );
    git(repo, &["init", "-q", "-b", "main"]);
    commit_all(repo, "base");
    dir
}

#[test]
fn a_commit_with_the_steps_of_the_agent_keeps_the_tag_of_today() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "src/lib.rs", &format!("pub mod cart;\n\n{TOTAL_V1}"));
    write(repo, ".semilla/intent/step.intent", SKIP);
    run(repo, &["step", "skip small items"], 0);
    let commit = commit_all(repo, "skip small items");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.starts_with("result: accepted · 1 step · ") && out.contains(&format!("tagged {commit} with 1 steps; the change set is closed")),
        "{out}"
    );
    let set = note(repo, &commit);
    assert!(set["after_commit"].is_null(), "{set}");
    // The step refs of today.
    assert_eq!(
        git(repo, &["rev-parse", &format!("refs/semilla/{commit}/step-0^{{tree}}")]),
        git(repo, &["rev-parse", "HEAD^{tree}"])
    );
}
