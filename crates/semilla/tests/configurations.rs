//! Design 85 (batch 14c): one build configuration by default. A step checks `dev` with the
//! default features; the options of the command line, the arguments of the MCP tools, and the
//! setting `configurations` of the manifest give other lists. The list is data of the step.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// A manifest with the feature `fast` (not a default feature) and the setting `extra`.
fn manifest(extra: &str) -> String {
    format!("[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\ndefault = []\nfast = []\n{extra}")
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository with `old` as the commit and `new` in the working tree (the file `src/lib.rs`),
/// and `intent` as the tree intent file of the step.
fn repository(folder: &Path, manifest: &str, old: &str, new: &str, intent: &str) -> PathBuf {
    let repo = folder.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("Cargo.toml"), manifest).unwrap();
    std::fs::write(repo.join(".gitignore"), "/target\n/.semilla/\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), old).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "old"]);
    std::fs::write(repo.join("src/lib.rs"), new).unwrap();
    std::fs::create_dir_all(repo.join(".semilla/intent")).unwrap();
    std::fs::write(repo.join(".semilla/intent/step.intent"), intent).unwrap();
    repo
}

/// The output of `semilla verify`: the checked configurations of the stored steps, and the
/// judgment of each statement.
fn verify(repo: &Path) -> String {
    let (code, stdout, stderr) = semilla(repo, &["verify"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    stdout
}

fn command(repo: &Path) -> Command {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo);
    command
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"))
        .env("SEMILLA_NO_WORKER", "1");
    command.env_remove("SEMILLA_COMPILED").env_remove("SEMILLA_NO_CHECK");
    let z3 = root.join(".semilla/tools/z3");
    if z3.exists() {
        command.env("SEMILLA_Z3", z3);
    }
    command
}

/// Runs semilla. Gives the exit code, stdout, and stderr.
fn semilla(repo: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = command(repo).args(args).output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The line of the checked configurations of an output.
fn checked_line(text: &str) -> String {
    // A line of the Markdown report starts with `> `.
    text.lines()
        .map(|line| line.trim().trim_start_matches("> "))
        .find(|line| line.starts_with("checked configurations (target `"))
        .map_or_default(|line| line.split_once("): ").map_or_default(|(_, list)| list.to_string()))
}

const OLD: &str = "pub fn limit() -> u32 {\n    10\n}\n\n#[cfg(feature = \"fast\")]\npub fn fast() -> u32 {\n    1\n}\n";

fn new_code() -> String {
    OLD.replace("10", "20").replace("    1\n", "    2\n")
}

/// The tree intent file of the edit from `OLD` to `new_code()`.
const BOTH: &str = "step \"Raise the values.\" {\n    in fn limit { replace { 10 } => { 20 } }\n    in fn fast { replace { 1 } => { 2 } }\n}\n";

/// The tree intent file of the edit of `limit` only.
const LIMIT: &str = "step \"Raise the limit.\" {\n    in fn limit { replace { 10 } => { 20 } }\n}\n";

// rule+ R85.2-2
#[test]
fn a_feature_that_no_tree_has_is_one_error_line() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &new_code(), BOTH);
    for args in [
        &["step", "the change", "--features", "nosuch"][..],
        &["step", "the change", "--configuration", "debug"],
        &["step", "the change", "--all-features", "--features", "fast"],
    ] {
        let (code, stdout, stderr) = semilla(&repo, args);
        assert_eq!(code, Some(2), "{args:?}\n{stdout}\n{stderr}");
        assert!(
            stderr.starts_with("error: ") && stderr.trim_end().lines().count() == 1,
            "{args:?}\n{stderr}"
        );
        assert!(
            stderr.contains("`dev`") && (stderr.contains("`nosuch`") || stderr.contains("`debug`") || stderr.contains("`--all-features`")),
            "{args:?}\n{stderr}"
        );
    }
    let (_, _, stderr) = semilla(&repo, &["step", "the change", "--features", "nosuch"]);
    assert!(
        stderr.contains("the features: `fast`") && stderr.contains("`release, all features`"),
        "{stderr}"
    );
    // The command did nothing: no step is stored.
    let session = std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap_or_default();
    assert!(!session.contains("\"tree_after\""), "{session}");
    // A command that takes no list: one error line.
    let (code, _, stderr) = semilla(&repo, &["undo", "--release"]);
    assert_eq!(code, Some(2), "{stderr}");
}

// rule- R85.2-2
// rule+ R85.4-1
// rule+ R85.4-2
// rule+ R85.4-3
// rule+ R85.7-1
#[test]
fn the_default_list_is_dev_and_each_line_of_code_that_it_does_not_compile_names_the_option() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &new_code(), BOTH);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(stdout.starts_with("accepted: step 0"), "{stdout}");
    let stdout = verify(&repo);
    assert_eq!(checked_line(&stdout), "`dev`", "{stdout}");
    assert!(
        stdout.contains("no checked configuration compiles the code (`#[cfg(feature = \"fast\")]` at src/lib.rs:5)")
            && stdout.contains("`depot/fast` (`--features fast` checks it)"),
        "{stdout}"
    );
    // The option of the line checks the code: the same step again (after `undo`) has no line of
    // code that is not compiled.
    let (code, _, _) = semilla(&repo, &["undo"]);
    assert_eq!(code, Some(0));
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--features", "fast"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let stdout = verify(&repo);
    assert_eq!(checked_line(&stdout), "`dev, features fast`", "{stdout}");
    assert!(
        !stdout.contains("no checked configuration compiles") && !stdout.contains("checks it"),
        "{stdout}"
    );
}

// rule- R85.4-1
// rule- R85.4-2
// rule- R85.4-3
// rule+ R85.6-1
#[test]
fn the_full_list_has_the_lines_of_batch_14b() {
    let dir = common::TestDir::new();
    let old = "pub fn limit() -> u32 {\n    10\n}\n\n#[cfg(target_os = \"none_such_os\")]\npub fn there() -> u32 {\n    1\n}\n";
    let intent = "step \"Raise the values.\" {\n    in fn limit { replace { 10 } => { 20 } }\n    in fn there { replace { 1 } => { 2 } }\n}\n";
    let repo = repository(
        dir.path(),
        &manifest(""),
        old,
        &old.replace("10", "20").replace("    1\n", "    2\n"),
        intent,
    );
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--configuration", "full"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    // No option in a line: each feature state is in the list.
    let stdout = verify(&repo);
    assert!(
        stdout.contains("no checked configuration compiles the code (`#[cfg(target_os = \"none_such_os\")]` at src/lib.rs:5)")
            && !stdout.contains("checks it")
            && !stdout.contains("not on this target"),
        "{stdout}"
    );
    // The default list on the same change: the line says what checks the code. The first
    // step is accepted and stored, so `undo` removes it first.
    let (code, _, _) = semilla(&repo, &["undo"]);
    assert_eq!(code, Some(0));
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let stdout = verify(&repo);
    assert!(stdout.contains("`target_os = \"none_such_os\"` (not on this target)"), "{stdout}");
}

// rule+ R85.3-1
#[test]
fn a_stored_step_keeps_its_list_for_each_later_check() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &OLD.replace("10", "20"), LIMIT);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--release"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let session = std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap();
    assert!(session.contains("\"configurations\"") && session.contains("\"release\""), "{session}");
    for args in [&["status", "--wait", "--verbose"][..], &["verify"], &["review", "--md", "../report.md"]] {
        let (code, stdout, stderr) = semilla(&repo, args);
        assert!(code == Some(0), "{args:?}\n{stdout}\n{stderr}");
        let text = if args[0] == "review" {
            std::fs::read_to_string(dir.path().join("report.md")).unwrap()
        } else {
            stdout.clone()
        };
        assert_eq!(checked_line(&text), "`release`", "{args:?}\n{text}");
        assert!(!text.contains("replace the list of each step"), "{args:?}\n{text}");
    }
}

// rule- R85.3-1
// rule+ R85.3-2
#[test]
fn a_step_of_an_earlier_version_has_the_full_list_and_an_option_of_a_reviewer_replaces_the_list() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &OLD.replace("10", "20"), LIMIT);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    // A reviewer command with an option checks with the list of the option, and says so.
    let (code, stdout, stderr) = semilla(&repo, &["verify", "--configuration", "release, all features"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert_eq!(checked_line(&stdout), "`release, all features`", "{stdout}");
    assert!(
        stdout.contains("! the configurations of the option (`release, all features`) replace the list of each step for this check"),
        "{stdout}"
    );
    // The stored step keeps its own list.
    let (_, stdout, _) = semilla(&repo, &["verify"]);
    assert_eq!(checked_line(&stdout), "`dev`", "{stdout}");
    // A record of an earlier version has no list: the full list.
    let path = repo.join(".semilla/session.json");
    let mut session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    session["changeset"]["steps"][0].as_object_mut().unwrap().remove("configurations");
    std::fs::write(&path, serde_json::to_string_pretty(&session).unwrap()).unwrap();
    let (_, stdout, _) = semilla(&repo, &["verify"]);
    let list = checked_line(&stdout);
    assert!(
        list.contains("`dev`")
            && list.contains("`release`")
            && list.contains("`dev, all features`")
            && list.contains("`release, no default features`"),
        "{stdout}"
    );
}

// rule- R85.3-2
#[test]
fn an_option_of_a_reviewer_that_is_the_list_of_the_step_has_no_line() {
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &OLD.replace("10", "20"), LIMIT);
    let (code, _, stderr) = semilla(&repo, &["step", "the change", "--configuration", "release"]);
    assert_eq!(code, Some(0), "{stderr}");
    let (_, stdout, _) = semilla(&repo, &["verify", "--release"]);
    assert_eq!(checked_line(&stdout), "`release`", "{stdout}");
    assert!(!stdout.contains("replace the list of each step"), "{stdout}");
}

// rule+ R85.2-3
// rule- R85.2-3
#[test]
fn the_setting_of_the_manifest_gives_the_default_list_and_an_option_replaces_it() {
    let dir = common::TestDir::new();
    let repo = repository(
        dir.path(),
        &manifest("\n[package.metadata.semilla]\nconfigurations = [\"release\", \"dev, features fast\"]\n"),
        OLD,
        &new_code(),
        BOTH,
    );
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert_eq!(checked_line(&verify(&repo)), "`release`, `dev, features fast`");
    semilla(&repo, &["undo"]);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--configuration", "dev"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert_eq!(checked_line(&verify(&repo)), "`dev`");
}

// rule+ R85.8-1
// rule- R85.8-1
#[test]
fn no_configuration_of_the_list_builds_before_the_step() {
    let dir = common::TestDir::new();
    let old = "#[cfg(not(feature = \"fast\"))]\ncompile_error!(\"the crate needs the feature `fast`\");\n\npub fn limit() -> u32 {\n    10\n}\n";
    let repo = repository(dir.path(), &manifest(""), old, &old.replace("10", "20"), LIMIT);
    // The build check finds no new error of the step, so the step is stored. The compiled
    // level of the step has no build: `verify` names the cause and fails.
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let (code, stdout, stderr) = semilla(&repo, &["verify"]);
    assert_eq!(code, Some(1), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("no configuration of the list of the step builds before the step (`dev`: ")
            && stdout.contains("give `--configuration NAME`")
            && stdout.contains("`dev, all features`"),
        "{stdout}"
    );
    semilla(&repo, &["undo"]);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--features", "fast"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert_eq!(checked_line(&verify(&repo)), "`dev, features fast`");
}

// rule+ R85.2-4
// rule- R85.2-4
#[test]
fn the_mcp_tools_take_the_list_as_arguments() {
    use std::io::{BufRead, Write};
    let dir = common::TestDir::new();
    let repo = repository(dir.path(), &manifest(""), OLD, &OLD.replace("10", "20"), LIMIT);
    let mut child = command(&repo).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut ask = |message: serde_json::Value| -> serde_json::Value {
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
    );
    let bad = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "step", "arguments": {"intent": "the change", "configurations": ["debug"]}}}),
    );
    assert!(
        bad["result"]["isError"] == true
            && bad["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("`debug` is not the name of a configuration"),
        "{bad}"
    );
    let good = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "step", "arguments": {"intent": "the change", "release": true}}}),
    );
    assert!(good["result"]["isError"] != true, "{good}");
    let verify = ask(serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "verify", "arguments": {}}}));
    assert_eq!(
        checked_line(verify["result"]["content"][0]["text"].as_str().unwrap_or_default()),
        "`release`",
        "{verify}"
    );
    drop(stdin);
    child.wait().unwrap();
}

// rule+ R85.5-1
// rule- R85.5-1
/// A repository whose step reads two aliases of two features: the build with only `fast` on
/// gives a different value.
fn joint_state(folder: &Path) -> PathBuf {
    let alias = |name: &str, feature: &str| {
        format!("#[cfg(feature = \"{feature}\")]\ntype {name} = u8;\n#[cfg(not(feature = \"{feature}\"))]\ntype {name} = u64;\n")
    };
    let base = format!(
        "{}{}pub fn cut(a: u64) -> u64 {{ a as TA as TB as u64 }}\n",
        alias("TA", "fast"),
        alias("TB", "slow")
    );
    // False in the build with only `fast`: `a as u8 as u64` is not `a as u64`.
    let drop = base.replace("a as TA as TB as u64", "a as TB as u64");
    let manifest = "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfast = []\nslow = []\n";
    let intent = "step \"Cut by TB only.\" {\n    in fn cut { replace { a as TA as TB as u64 } => { a as TB as u64 } }\n}\n";
    repository(folder, manifest, &base, &drop, intent)
}

#[test]
#[ignore = "the judgment of a tree step names no joint state of the conditions that the list does not check"]
fn a_list_that_is_not_the_full_list_adds_no_configuration_for_a_joint_state() {
    let dir = common::TestDir::new();
    let repo = joint_state(dir.path());
    // The list covers each condition (on in `dev, all features`, off in `dev`), and no build of
    // it has `fast` on with `slow` off. Semilla adds no configuration: the note names the option.
    let (code, stdout, stderr) = semilla(&repo, &["step", "probe", "--configuration", "dev", "--all-features"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let stdout = verify(&repo);
    assert!(
        !stdout.contains("added for a joint state")
            && stdout.contains("not checked together: `feature = \"fast\"` on with `feature = \"slow\"` off. To check it: `--features fast`"),
        "{stdout}"
    );
}

#[test]
fn the_full_list_adds_the_configurations_of_a_joint_state_and_a_shorter_list_adds_none() {
    let dir = common::TestDir::new();
    let repo = joint_state(dir.path());
    let (code, stdout, stderr) = semilla(&repo, &["step", "probe", "--configuration", "dev", "--all-features"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(!verify(&repo).contains("added for a joint state"));
    assert!(
        !repo
            .parent()
            .unwrap()
            .join("cache")
            .read_dir()
            .is_ok_and(|mut dir| dir.any(|entry| entry.is_ok_and(|entry| entry.path().join("added-configurations.json").exists())))
    );
    semilla(&repo, &["undo"]);
    // The full list adds the configurations of the joint state (batch 5u).
    let (code, stdout, stderr) = semilla(&repo, &["step", "probe", "--configuration", "full"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let stdout = verify(&repo);
    assert!(stdout.contains("`dev, features fast` (added for a joint state)"), "{stdout}");
}

/// A repository with an optional path dependency `helper` and the feature `fast`. `new` is the
/// manifest of the working tree.
fn with_helper(folder: &Path, old: &str, new: &str) -> PathBuf {
    let repo = repository(
        folder,
        old,
        OLD,
        OLD,
        "step \"Give helper the feature extra.\" {\n    file \"Cargo.toml\" changed\n}\n",
    );
    std::fs::create_dir_all(repo.join("helper/src")).unwrap();
    std::fs::write(
        repo.join("helper/Cargo.toml"),
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\ndefault = []\nextra = []\n",
    )
    .unwrap();
    std::fs::write(repo.join("helper/src/lib.rs"), "pub fn one() -> u32 {\n    1\n}\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "helper"]);
    std::fs::write(repo.join("Cargo.toml"), new).unwrap();
    repo
}

const HELPER: &str = "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\ndefault = []\nfast = []\n\n[dependencies]\nhelper = { path = \"helper\", optional = true }\n";

// rule+ R85.4-4
#[test]
fn a_dependency_that_only_a_configuration_outside_the_list_uses_names_the_option() {
    let dir = common::TestDir::new();
    let new = HELPER.replace("optional = true }", "optional = true, features = [\"extra\"] }");
    let repo = with_helper(dir.path(), HELPER, &new);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    // The line of the features that no checked configuration enables names the options.
    let stdout = verify(&repo);
    assert!(
        stdout.contains("`depot/fast` (`--features fast` checks it)") && stdout.contains("`depot/helper` (`--features helper` checks it)"),
        "{stdout}"
    );
}

// rule- R85.4-4
#[test]
fn a_dependency_that_a_checked_configuration_uses_keeps_its_result() {
    let dir = common::TestDir::new();
    let new = HELPER.replace("optional = true }", "optional = true, features = [\"extra\"] }");
    let repo = with_helper(dir.path(), HELPER, &new);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--features", "helper"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let stdout = verify(&repo);
    assert!(!stdout.contains("`depot/helper`"), "{stdout}");
    // The full list keeps the result of batch 14b.
    semilla(&repo, &["undo"]);
    let (code, stdout, stderr) = semilla(&repo, &["step", "the change", "--configuration", "full"]);
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    let full = verify(&repo);
    assert!(!full.contains("checks it)"), "{full}");
}
