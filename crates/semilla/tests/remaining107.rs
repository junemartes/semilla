//! Design 107: the answers of `semilla remaining --intent FILE` and `semilla intent check` that a
//! writer of an intent file can predict.
//!
//! - [R107.1-1] The intent crate compiles against a checked configuration of the stored step,
//!   with its features; `semilla intent check --step N` uses the same configuration.
//! - [R107.1-3] `semilla remaining` takes the options of the build configurations (its help
//!   lists them), and with no option it uses the list of the stored step.
//! - [R107.3-1] A statement has one number in each run of one file.
//! - [R107.6-1] A false statement gives the exit code 1, and the last line says so.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn run(repo: &Path, args: &[&str]) -> (i32, String) {
    let root = workspace_root();
    let output = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .current_dir(repo)
        .args(args)
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"))
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    )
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

const OLD: &str = "pub fn pick(o: Option<u32>) -> u32 {\n    match o {\n        Some(v) => v,\n        None => 0,\n    }\n}\n\n#[cfg(feature = \"extra\")]\npub fn extra(x: u32) -> u32 {\n    x\n}\n";
const NEW: &str = "pub fn pick(o: Option<u32>) -> u32 {\n    o.unwrap_or(0)\n}\n\n#[cfg(feature = \"extra\")]\npub fn extra(x: u32) -> u32 {\n    if x > 9 {\n        return 9;\n    }\n    x\n}\n";

const GOOD: &str = "/// The two edits.\nfn edits(s: &mut Step) {\n    s.changed(after::shop::extra, \"A limit of 9.\");\n    s.changed(after::shop::pick, \"Pick with unwrap_or.\");\n}\n";
const FALSE: &str = "/// A pair of code with no site.\nfn edits(s: &mut Step) {\n    s.changed(after::shop::extra, \"A limit of 9.\");\n    s.rewritten(|x: u32| x + 1, |x: u32| x + 2, \"No such code.\");\n}\n";

fn repo(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nextra = []\n\n[workspace]\n",
    );
    write(&repo, ".gitignore", "/target\n/.semilla/\n");
    write(&repo, "src/lib.rs", OLD);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    write(&repo, "src/lib.rs", NEW);
    repo
}

/// The lines of the block "what it proves" of an output.
fn block(text: &str) -> Vec<String> {
    text.lines()
        .skip_while(|line| !line.starts_with("what each statement proves"))
        .take_while(|line| !line.starts_with("remaining lines:"))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_check_on_a_stored_step_uses_its_configurations_and_a_false_statement_gives_exit_1() {
    let dir = common::TestDir::new();
    let repo = repo(dir.path());
    let (code, step) = run(&repo, &["step", "two edits", "--features", "extra"]);
    assert_eq!(code, 0, "{step}");
    write(&repo, ".semilla/intent/step.rs", GOOD);
    // R107.1-1 (positive): the stored step builds the feature, so the path resolves.
    let (code, good) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(code, 0, "{good}");
    assert!(!good.contains("error[E0425]") && !good.contains("gated behind"), "{good}");
    assert!(
        // [R130-1] A text on Rust code is removed: the path still resolves, and the call states
        // no line.
        good.contains("s.changed at .semilla/intent/step.rs:3 (group `edits`, a1): removed; only it explains 0 changed line(s)"),
        "{good}"
    );
    // R107.3-1: a second run of the same file gives the same numbers and the same block.
    let (_, again) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(block(&good), block(&again));
    assert!(!block(&good).is_empty(), "{good}");
    // R107.1-3 (positive): the command takes an option of the list for this check only.
    let (code, listed) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs", "--features", "extra"]);
    assert_eq!(code, 0, "{listed}");
    assert!(!listed.contains("takes no option"), "{listed}");
    // R107.1-1: `semilla intent check --step 0` compiles against the configuration of the step.
    let (code, checked) = run(&repo, &["intent", "check", ".semilla/intent/step.rs", "--step", "0"]);
    assert_eq!(code, 0, "{checked}");
    // R107.1-2 (negative): with no step and no option, `dev` does not build the feature: the
    // error names the option.
    let (code, plain) = run(&repo, &["intent", "check", ".semilla/intent/step.rs"]);
    assert_eq!(code, 1, "{plain}");
    assert!(plain.contains("`--features extra` on `semilla step` checks it"), "{plain}");
    // R107.6-1 (negative of the exit code above: no false statement, exit 0); positive: a false
    // statement gives exit 1, and the last line names its place.
    write(&repo, ".semilla/intent/step.rs", FALSE);
    let (code, wrong) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(code, 1, "{wrong}");
    assert!(
        wrong
            .trim_end()
            .lines()
            .last()
            .unwrap_or("")
            .starts_with("false statements: 1 (.semilla/intent/step.rs:4)"),
        "{wrong}"
    );
    // The JSON has the places too.
    let (code, json) = run(&repo, &["remaining", "--intent", ".semilla/intent/step.rs", "--json"]);
    assert_eq!(code, 1, "{json}");
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["false_statements"][0], ".semilla/intent/step.rs:4");
    // Nothing is stored: `remaining` with no file has exit 0.
    let (code, plain) = run(&repo, &["remaining"]);
    assert_eq!(code, 0, "{plain}");
}
