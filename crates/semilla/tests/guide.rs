//! [R102.10-1] The example of the loop of the agent in `docs/agent-guide.md` (design 102): each
//! code block of the part "The intent file and the remaining diff" with a mark
//! `<!-- guide-test: … -->` runs here. The old code and the new code make a repository, the
//! intent file goes in its place, and each line of an output block is a line of the output.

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

/// The blocks of the guide with a mark: the mark text and the block text.
fn blocks() -> Vec<(String, String)> {
    let guide = std::fs::read_to_string(workspace_root().join("docs/agent-guide.md")).unwrap();
    let mut out = Vec::new();
    let mut lines = guide.lines();
    while let Some(line) = lines.next() {
        let Some(mark) = line.strip_prefix("<!-- guide-test: ").and_then(|rest| rest.strip_suffix(" -->")) else {
            continue;
        };
        assert!(
            lines.next().is_some_and(|fence| fence.starts_with("```")),
            "the mark `{mark}` has no code block"
        );
        let text: Vec<&str> = lines.by_ref().take_while(|line| !line.starts_with("```")).collect();
        out.push((mark.to_string(), text.join("\n") + "\n"));
    }
    out
}

/// True if each line of the expected block is a line of the output (the order is free).
#[track_caller]
fn has_lines(output: &str, expected: &str) {
    for line in expected.lines() {
        assert!(
            output.lines().any(|found| found == line),
            "the line of the guide is not in the output:\n{line}\n--- output\n{output}"
        );
    }
}

// rule+ R102.10-1
// rule- R102.10-1
#[test]
fn the_example_of_the_loop_in_the_guide_runs() {
    let found = blocks();
    let get = |mark: &str| {
        found
            .iter()
            .find(|(name, _)| name == mark)
            .map_or_else(|| panic!("the guide has no block `{mark}`"), |(_, text)| text.clone())
    };
    let dir = common::TestDir::new();
    let repo = dir.path().join("repo");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(&repo, ".gitignore", "/target\n/.semilla/\n");
    write(&repo, "src/lib.rs", &get("old src/lib.rs"));
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    write(&repo, "src/lib.rs", &get("new src/lib.rs"));
    let first = run(&repo, &["step", "clamp the total"], 0);
    has_lines(&first, &get("output first"));
    // The intent file passes the check, and with it the remaining diff is empty.
    write(&repo, ".semilla/intent/step.rs", &get("intent .semilla/intent/step.rs"));
    run(&repo, &["intent", "check", ".semilla/intent/step.rs"], 0);
    let second = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"], 0);
    let expected = get("output second");
    // `semilla remaining` prints the coverage line with the step number first.
    let lines: Vec<String> = expected
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("changed lines: ") {
                format!("step 0: {}", line.trim_start())
            } else {
                line.to_string()
            }
        })
        .collect();
    has_lines(&second, &lines.join("\n"));
    // Negative: with no intent file each line is a proposal of Semilla.
    assert!(
        first.contains("; 9 proposed by Semilla (4 statements)") && !second.contains("; 9 proposed by Semilla"),
        "{first}"
    );
}
