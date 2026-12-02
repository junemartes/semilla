//! The command `semilla remaining` and the MCP tool `remaining` (design 102, R102.7-4): the
//! remaining diff of a stored step with no new build, also with a new intent file that nothing
//! stores.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn semilla_env(repo: &Path, args: &[&str]) -> Output {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    command.env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"));
    command.env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"));
    command.output().unwrap()
}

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
    format!("{stdout}{stderr}")
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(repo).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn write(repo: &Path, path: &str, text: &str) {
    let full = repo.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

const OLD: &str =
    "pub fn pick(o: Option<u32>) -> u32 {\n    match o {\n        Some(v) => v,\n        None => 0,\n    }\n}\n\npub const LIMIT: u32 = 10;\n";
const NEW: &str = "pub fn pick(o: Option<u32>) -> u32 {\n    o.unwrap_or(0)\n}\n\npub const LIMIT: u32 = 20;\n";

fn setup() -> (common::TestDir, PathBuf) {
    let dir = common::TestDir::new();
    let repo = dir.path().join("repo");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(&repo, ".gitignore", "/target\n/.semilla/\n");
    write(&repo, "src/lib.rs", OLD);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    write(&repo, "src/lib.rs", NEW);
    (dir, repo)
}

// rule+ R102.7-4
// rule- R102.7-4
#[test]
fn the_remaining_diff_of_a_stored_step_with_a_new_intent_file_and_no_new_build() {
    let (_dir, repo) = setup();
    // R102.7-4 (negative): no stored step: the command with an intent file says so.
    write(
        &repo,
        ".semilla/intent/step.rs",
        "use semilla_intent::prelude::*;\n\n#[change(shop::pick, reason = \"pick uses `unwrap_or`\")]\nfn pick() {}\n",
    );
    let error = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"], 2);
    assert!(error.contains("no stored step"), "{error}");
    // [R106.4-4] Each entry of the step is a proposal (two edits with a new shape of the control
    // flow and a changed declaration): no line has "no proposal" (design 106).
    let step = run(&repo, &["step", "pick with unwrap_or"], 0);
    let proposed = "remaining diff: 0 hunk(s), 0 of 7 changed line(s) with no proposal; 7 proposed by Semilla (3 statements)";
    assert!(step.trim_end().ends_with(proposed), "{step}");
    // R102.7-4 (positive): the stored step: the count line and the last line; no build.
    let text = run(&repo, &["remaining"], 0);
    assert!(text.contains("proposed by Semilla: 7 (3 statements); no proposal: 0 (0 hunks)"), "{text}");
    assert!(text.trim_end().ends_with(proposed), "{text}");
    // A new intent file, and nothing is stored. [R130-1] The sentence on `pick` is removed: a text
    // on Rust code is not a statement, so the proposals of `pick` stay proposals.
    let checked = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"], 0);
    assert!(
        checked.contains("sentence only: 0")
            && checked.contains("a1 removed: a text on Rust code is not a statement of the language (R130-1)")
            && checked.contains("#[change(shop::pick)] fn pick at .semilla/intent/step.rs:3 (a1): removed; only it explains 0 changed line(s)"),
        "{checked}"
    );
    assert!(checked.trim_end().ends_with(proposed), "{checked}");
    let again = run(&repo, &["remaining"], 0);
    assert!(again.trim_end().ends_with(proposed), "{again}");
    // The JSON has the same data: each line in one group.
    let json: serde_json::Value = serde_json::from_str(&run(&repo, &["remaining", "--json"], 0)).unwrap();
    assert_eq!(json["remaining_lines"], 0);
    assert_eq!(json["proposed"], 7);
    assert_eq!(json["proposals"], 3);
    assert_eq!(json["changed_lines"], 7);
    assert_eq!(json["remaining"].as_array().map(Vec::len), Some(0));
    // `--full`: the one list with the state of each entry.
    let full = run(&repo, &["remaining", "--full"], 0);
    assert!(
        full.contains("the one list (each entry, its source, and its state):")
            && full.contains(": proposed by Semilla, not confirmed by the agent: "),
        "{full}"
    );
}
