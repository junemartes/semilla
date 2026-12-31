//! [R144-1] `semilla step` with a diff and no tree intent file `.semilla/intent/step.intent` is
//! rejected, and nothing is stored. `semilla expand` on the working tree checks the next step as
//! a tree step, and gives the reject when the file is missing or not accepted. The answer names the changed files and nodes that no
//! statement maps, and the guide of the file. An option of a typed statement is removed: the
//! step names it in one line.

mod common;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const OLD: &str = "pub fn total(values: &[u32]) -> u32 {\n    values.iter().sum()\n}\n";
const NEW: &str = "pub fn total(values: &[u32]) -> u32 {\n    values.iter().copied().sum()\n}\n";

/// A tree intent file that maps the edit of `NEW` exactly.
const MAPPED: &str =
    "step \"Copy each value before the sum.\" {\n    in fn total { replace { values.iter().sum() } => { values.iter().copied().sum() } }\n}\n";

/// A tree intent file with a statement that does not fit the edit.
const FALSE: &str = "step \"Sum the values twice.\" {\n    in fn total { replace { values.iter().sum() } => { values.iter().sum::<u32>() } }\n}\n";

/// A repository with a small crate in a commit, and a test folder that holds it.
struct Repo {
    _dir: common::TestDir,
    path: PathBuf,
}

impl Repo {
    fn new() -> Repo {
        let dir = common::TestDir::new();
        let path = dir.path().join("repo");
        let repo = Repo { _dir: dir, path };
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        );
        repo.write(".gitignore", "/target\n/.semilla/\n");
        repo.write("README.md", "A shop.\n");
        repo.write("src/lib.rs", OLD);
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["add", "-A"]);
        repo.git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.path.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git").current_dir(&self.path).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    fn command(&self) -> Command {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
        command.current_dir(&self.path);
        command.env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"));
        command.env("SEMILLA_CACHE_DIR", self.path.parent().unwrap().join("cache"));
        command
    }

    /// Runs `semilla` with `args`, checks the exit code, and gives the output and the error
    /// output.
    #[track_caller]
    fn run(&self, args: &[&str], expect: i32) -> (String, String) {
        let output: Output = self.command().args(args).output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(
            output.status.code(),
            Some(expect),
            "semilla {args:?}\n--- stdout\n{stdout}\n--- stderr\n{stderr}"
        );
        (stdout, stderr)
    }

    /// The stored steps of the session, by `semilla status`.
    fn stored(&self) -> String {
        self.run(&["status", "--no-wait"], 0).0
    }
}

/// The answer of a step with no tree intent file: the head, the inventory, and the guide.
#[track_caller]
fn assert_reject(text: &str, index: usize) {
    assert!(
        text.starts_with(&format!("rejected: step {index} \"the change\" is not stored\n"))
            && text.contains("the step needs a tree intent file `.semilla/intent/step.intent`")
            && text.contains("\nnot mapped:\n")
            && text.ends_with("the guide of the file: `semilla intent doc`\n"),
        "{text}"
    );
}

#[test]
fn a_rust_change_with_no_intent_file_is_rejected_with_the_inventory_and_stores_nothing() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    let before = repo.stored();
    let (text, _) = repo.run(&["step", "the change"], 1);
    assert_reject(&text, 0);
    assert!(text.contains("src/lib.rs") && text.contains("total"), "{text}");
    assert_eq!(repo.stored(), before);
}

#[test]
fn a_change_of_a_file_that_is_not_rust_with_no_intent_file_is_rejected() {
    let repo = Repo::new();
    repo.write("README.md", "A shop with a sum.\n");
    let (text, _) = repo.run(&["step", "the change"], 1);
    assert_reject(&text, 0);
    assert!(text.contains("README.md") && !text.contains("src/lib.rs"), "{text}");
}

#[test]
fn an_empty_diff_with_no_intent_file_keeps_its_error() {
    let repo = Repo::new();
    let (text, error) = repo.run(&["step", "the change"], 2);
    assert!(text.is_empty(), "{text}");
    assert!(
        error.contains("the working tree has no change since the last step") && !error.contains("tree intent file"),
        "{error}"
    );
}

#[test]
fn a_typed_intent_file_alone_is_not_read_and_the_step_is_rejected() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.rs", "#[same(shop::total)]\nfn total() {}\n");
    let (text, _) = repo.run(&["step", "the change"], 1);
    assert_reject(&text, 0);
}

#[test]
fn an_intent_file_that_the_check_does_not_accept_is_rejected_as_before() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.intent", FALSE);
    let (text, _) = repo.run(&["step", "the change"], 1);
    assert!(
        text.starts_with("rejected: step 0 \"the change\" is not stored\n")
            && text.contains("not stored: the check of the intent file does not give `EQUAL`")
            && !text.contains("not mapped:"),
        "{text}"
    );
}

#[test]
fn a_removed_option_is_an_unknown_argument_also_with_an_intent_file() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.intent", MAPPED);
    let options: [&[&str]; 5] = [
        &["--same", "rename a b"],
        &["--reason", "a=b"],
        &["--fast"],
        &["--early-map"],
        &["--tree"],
    ];
    for option in options {
        let args: Vec<&str> = ["step", "the change"].iter().chain(option.iter()).copied().collect();
        let (text, error) = repo.run(&args, 2);
        assert!(text.is_empty(), "{text}");
        assert!(error.contains(&format!("unexpected argument '{}'", option[0])), "{error}");
    }
}

/// A running MCP server of the repository.
struct Mcp {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    stdout: std::io::BufReader<std::process::ChildStdout>,
    next: u32,
}

impl Mcp {
    fn start(repo: &Repo) -> Mcp {
        let mut child = repo.command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take();
        let stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next: 1,
        };
        mcp.ask(
            "initialize",
            &serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        mcp
    }

    fn ask(&mut self, method: &str, params: &serde_json::Value) -> serde_json::Value {
        let message = serde_json::json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        self.next += 1;
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// The tool `step` with `arguments`: true for an error of the tool, and the text.
    fn step(&mut self, arguments: &serde_json::Value) -> (bool, String) {
        let found = self.ask("tools/call", &serde_json::json!({"name": "step", "arguments": arguments}));
        (
            found["result"]["isError"] == true,
            found["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(),
        )
    }

    /// Closes the input of the server and waits for its end.
    fn end(mut self) {
        self.stdin = None;
        self.child.wait().unwrap();
    }
}

#[test]
fn the_mcp_tool_step_gives_the_same_reject() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    let mut mcp = Mcp::start(&repo);
    // The text of an error of a tool starts with `error: `.
    let (error, text) = mcp.step(&serde_json::json!({"intent": "the change"}));
    assert!(error, "{text}");
    assert_reject(text.strip_prefix("error: ").unwrap_or_default(), 0);
    // The tool reads no argument of a typed statement: `same` changes nothing.
    let (error, text) = mcp.step(&serde_json::json!({"intent": "the change", "same": ["rename a b"]}));
    assert!(error, "{text}");
    assert_reject(text.strip_prefix("error: ").unwrap_or_default(), 0);
    mcp.end();
}

#[test]
fn the_step_with_an_intent_file_after_a_reject_is_accepted_as_the_first_step() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    let (text, _) = repo.run(&["step", "the change"], 1);
    assert_reject(&text, 0);
    repo.write(".semilla/intent/step.intent", MAPPED);
    let (text, _) = repo.run(&["step", "the change"], 0);
    assert!(
        text.starts_with("accepted: step 0 \"the change\" stored in group G1 \"the change\"\n") && text.contains("result: EQUAL"),
        "{text}"
    );
}

#[test]
fn expand_on_the_working_tree_with_no_intent_file_gives_the_reject_of_the_step() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    let (text, error) = repo.run(&["expand", "--step", "0"], 2);
    assert!(text.is_empty(), "{text}");
    assert!(
        error.contains("rejected: step 0 of the working tree is not a step that `semilla step` stores\n")
            && error.contains("the step needs a tree intent file `.semilla/intent/step.intent`")
            && error.contains("not mapped:")
            && error.contains("src/lib.rs")
            && error.contains("the guide of the file: `semilla intent doc`"),
        "{error}"
    );
}

#[test]
fn expand_on_the_working_tree_with_an_intent_file_that_the_check_does_not_accept_gives_the_reject() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.intent", FALSE);
    let (text, error) = repo.run(&["expand", "--macros"], 2);
    assert!(text.is_empty(), "{text}");
    assert!(
        error.contains("rejected: step 0 of the working tree is not a step that `semilla step` stores\n")
            && error.contains("not stored: the check of the intent file does not give `EQUAL`")
            && !error.contains("not mapped:"),
        "{error}"
    );
}

#[test]
fn expand_on_the_working_tree_with_an_accepted_intent_file_checks_the_tree_step() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.intent", MAPPED);
    let (text, _) = repo.run(&["expand", "--step", "0"], 0);
    assert!(
        text.starts_with("note: the text of step 0 is computed now, and it has no line of the compiled check")
            && text.contains("\nstep 0  \"expand\"\n  intent file `.semilla/intent/step.intent`")
            && text.contains("result: EQUAL: 1 statements, 0 false"),
        "{text}"
    );
}

#[test]
fn a_stored_step_with_no_intent_file_is_an_error_of_each_check() {
    let repo = Repo::new();
    repo.write("src/lib.rs", NEW);
    repo.write(".semilla/intent/step.intent", MAPPED);
    repo.run(&["step", "the change"], 0);
    // A store of an earlier version of Semilla: the stored step has no tree intent file.
    let path = repo.path.join(".semilla/session.json");
    let mut session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    session["changeset"]["steps"][0].as_object_mut().unwrap().remove("agent");
    std::fs::write(&path, session.to_string()).unwrap();
    let line = "step 0 \"the change\" has no tree intent file `.semilla/intent/step.intent`: an earlier version of Semilla stored it, and Semilla checks only a step with a tree intent file";
    for args in [&["verify"][..], &["status", "--wait"][..]] {
        let output = repo.command().args(args).output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(!output.status.success() && text.contains(line), "semilla {args:?}\n{text}");
    }
}
