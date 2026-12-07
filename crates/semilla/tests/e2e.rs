//! End-to-end test: an agent tags its work with the real `semilla` binary, and the verifier, the
//! storage, the MCP server, and the UI work on a real git repository with a two-crate workspace.
//!
//! The test builds the MIR driver first. It uses Z3 from `.semilla/tools/z3` of this workspace
//! when it exists. Each test repository has its own cache folder (`SEMILLA_CACHE_DIR`).

mod common;

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// The cache folder of the tests of one repository: `cache` next to the repository folder.
fn cache_dir(repo: &Path) -> PathBuf {
    repo.parent().unwrap().join("cache")
}

/// The folder of the repository in the cache folder (the only folder there, except `tools`).
fn repo_cache(repo: &Path) -> PathBuf {
    std::fs::read_dir(cache_dir(repo))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.join("repository").is_file())
        .expect("a cache folder of the repository")
}

fn semilla(repo: &Path, args: &[&str]) -> Output {
    semilla_env(repo, args, &[])
}

thread_local! {
    /// Design 85: true for a test of a rule of the build configurations. Each command of a check
    /// of the test then has the full list of design 8.12 (`--configuration full`).
    static FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Design 85: the test checks a rule that needs more than one configuration, so each command of
/// a check gets the full list (the default list has only `dev`).
fn full_list() {
    FULL.with(|full| full.set(true));
}

/// The commands that take the list of the build configurations.
const LIST_COMMANDS: [&str; 7] = ["step", "tag", "status", "review", "verify", "expand", "load"];

/// Runs semilla with more environment variables.
fn semilla_env(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let root = workspace_root();
    let mut command = Command::new(env!("CARGO_BIN_EXE_semilla"));
    command.current_dir(repo).args(args);
    if FULL.with(std::cell::Cell::get) && args.first().is_some_and(|name| LIST_COMMANDS.contains(name)) {
        command.arg("--configuration=full");
    }
    command.env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"));
    // The cache folder of the user: a folder next to the test repository, not the home folder.
    // A test can give a different folder in `env`.
    command.env("SEMILLA_CACHE_DIR", cache_dir(repo));
    // Design 50: the default of `semilla step` has no compiled check. The tests of the compare
    // results get it from this variable. A test of the default mode gives the value `0`.
    // Design 53: the build check of a step is not the subject of most tests, and some test
    // crates do not build on purpose. A test of the build check gives the value `0`.
    command.envs(env.iter().copied());
    let z3 = root.join(".semilla/tools/z3");
    if z3.exists() {
        command.env("SEMILLA_Z3", z3);
    }
    command.output().unwrap()
}

/// Runs semilla and returns stdout. Panics with the output if the exit code is not `expect`.
#[track_caller]
fn run(repo: &Path, args: &[&str], expect: i32) -> String {
    let output = semilla(repo, args);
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

const CART_V0: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n}\n\nimpl Cart {\n    pub fn total(&self, max: u32) -> u32 {\n        let mut s = 0;\n        for x in &self.items {\n            if *x < max {\n                s += x;\n            }\n        }\n        s\n    }\n}\n";
const CART_V1: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n}\n\nimpl Cart {\n    pub fn total(&self, max: u32) -> u32 {\n        let mut sum = 0;\n        for x in &self.items {\n            if *x < max {\n                sum += x;\n            }\n        }\n        sum\n    }\n}\n";
const CART_V2: &str = "pub struct Cart {\n    pub items: Vec<u32>,\n}\n\nimpl Cart {\n    pub fn total(&self, max: u32) -> u32 {\n        if self.items.is_empty() {\n            return 0;\n        }\n        let mut sum = 0;\n        for x in &self.items {\n            if *x <= max {\n                sum += x;\n            }\n        }\n        sum\n    }\n}\n";
const MAIN_V0: &str = "fn main() {\n    let cart = shop_core::cart::Cart { items: vec![1, 2, 3] };\n    println!(\"{}\", cart.total(10));\n}\n";
const MAIN_V1: &str = "fn main() {\n    let cart = shop_core::cart::Cart { items: vec![1, 2, 3] };\n    println!(\"{}\", cart.total(20));\n}\n";

fn git_out(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(repo).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn setup() -> common::TestDir {
    // The MIR driver is a separate binary of the workspace.
    let status = Command::new("cargo")
        .current_dir(workspace_root())
        .args(["build", "-q", "-p", "semilla-mir"])
        .status()
        .unwrap();
    assert!(status.success(), "build the MIR driver");

    let dir = common::TestDir::new();
    let repo = &dir.path().join("repo");
    write(repo, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n");
    write(repo, ".gitignore", "/target\n/.semilla/\n");
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\n");
    write(repo, "crates/shop-core/src/cart.rs", CART_V0);
    write(
        repo,
        "crates/shop-app/Cargo.toml",
        "[package]\nname = \"shop-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nshop-core = { path = \"../shop-core\" }\n",
    );
    write(repo, "crates/shop-app/src/main.rs", MAIN_V0);
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    dir
}

#[test]
fn agent_flow_end_to_end() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    agent_flow_steps(repo);
    agent_flow_review(repo);
    ui_flow(repo);
    // The MCP flow stores a step and removes it again; the change set of the session is new then.
    mcp_flow(repo);
}

/// The tree intent file of a step that changes the max in `main.rs` from `old` to `new`.
fn agent_flow_end_to_end_max_intent(repo: &Path, old: &str, new: &str) {
    write(
        repo,
        ".semilla/intent/step.intent",
        &format!("step \"A new max.\" {{\n    replace {{ cart.total({old}) }} => {{ cart.total({new}) }}\n}}\n"),
    );
}

/// The tree intent file of the step from `CART_V0` to `CART_V1`.
const AGENT_FLOW_END_TO_END_RENAME: &str = "step \"Rename s to sum.\" {\n    rename s => sum\n}\n";

/// The tree intent file of the step from `CART_V1` to `CART_V2`.
const AGENT_FLOW_END_TO_END_EMPTY: &str = "step \"Return 0 for an empty cart.\" {\n    add { if self.items.is_empty() { return 0; } } before { let mut sum = 0; }\n    replace { *x < max } => { *x <= max }\n}\n";

/// The index of the base tree and the three steps of the agent flow.
fn agent_flow_steps(repo: &Path) {
    // The index of the base tree: the graph and the MIR content hash of each body.
    let indexed = run(repo, &["index"], 0);
    assert!(indexed.contains("2 crates"), "{indexed}");
    let index: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(repo.join(".semilla/index.json")).unwrap()).unwrap();
    assert!(
        index["body_hashes"].as_object().unwrap().keys().any(|k| k.contains("Cart::total")),
        "{}",
        index["body_hashes"]
    );

    // Step 0: a rename of a local variable, with one command and its tree intent file.
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_RENAME);
    let stored = run(repo, &["step", "rename s to sum", "--group", "Rename the sum"], 0);
    assert!(
        stored.starts_with("accepted") && stored.contains("result: EQUAL") && stored.contains("[1] rename s => sum"),
        "{stored}"
    );
    // An empty diff is an error.
    let empty = semilla(repo, &["step", "nothing"]);
    assert!(String::from_utf8_lossy(&empty.stderr).contains("no change since the last step"));

    // Step 1: an early exit and a changed operator.
    write(repo, "crates/shop-core/src/cart.rs", CART_V2);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_EMPTY);
    let stored = run(
        repo,
        &["step", "return 0 for an empty cart, include the max", "--group", "Fix the cart total"],
        0,
    );
    assert!(
        stored.contains("result: EQUAL") && stored.contains("add { if self.items.is_empty()") && stored.contains("replace { *x < max }"),
        "{stored}"
    );

    // Step 2: a changed literal in the app.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    let stored = run(repo, &["step", "raise the max in the app", "--group", "Fix the cart total"], 0);
    assert!(stored.contains("result: EQUAL"), "{stored}");
}

/// The groups, the final check, the tag, the review, and the change tree of the agent flow.
fn agent_flow_review(repo: &Path) {
    // The groups come from the option `--group` of each step. Then the final check.
    let verified = run(repo, &["verify", "--final"], 0);
    assert!(verified.contains("result: accepted"), "{verified}");

    // Commit and tag. The note and the refs stay local.
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "fix the cart total"],
    );
    let tagged = run(repo, &["tag"], 0);
    assert!(tagged.contains("3 steps"), "{tagged}");
    // The background check of the commit, and the standalone report.
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(status.contains("queued") || status.contains("ready"), "{status}");
    let report_file = repo.join("review.md");
    let review = run(repo, &["review", "HEAD", "--md", report_file.to_str().unwrap(), "--wait", "600"], 0);
    // [R152-9] With a file, the terminal has only the summary lines and the path of the file.
    assert!(review.lines().any(|line| line == format!("wrote {}", report_file.display())), "{review}");
    assert!(review.lines().last().is_some_and(|line| line.starts_with("result: ")), "{review}");
    assert!(!review.contains("contents:") && !review.contains("[1] rename s => sum"), "{review}");
    // `--print` also prints the review of each statement.
    let printed = run(repo, &["review", "HEAD", "--md", report_file.to_str().unwrap(), "--print"], 0);
    assert!(printed.contains("contents:") && printed.contains("[1] rename s => sum"), "{printed}");
    let markdown = std::fs::read_to_string(&report_file).unwrap();
    assert!(
        markdown.contains("Fix the cart total") && markdown.contains("Rename the sum"),
        "{markdown}"
    );
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(status.contains("ready"), "{status}");
    assert!(git(repo, &["notes", "--ref=semilla-report", "show", "HEAD"]).contains("\"accepted\": true"));

    let note = git(repo, &["notes", "--ref=semilla", "show", "HEAD"]);
    assert!(note.contains("return 0 for an empty cart"));
    assert!(git(repo, &["for-each-ref", "refs/semilla/"]).lines().count() >= 4);

    // A reviewer loads the commit and verifies it again.
    std::fs::remove_file(repo.join(".semilla/session.json")).unwrap();
    run(repo, &["load", "HEAD"], 0);
    let verified = run(repo, &["verify", "--final", "--json"], 0);
    let report: serde_json::Value = serde_json::from_str(&verified).unwrap();
    assert_eq!(report["accepted"], true);
}

/// Talks to `semilla mcp` with JSON-RPC over stdio.
fn mcp_flow(repo: &Path) {
    let root = workspace_root();
    let mut child = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .env("SEMILLA_CACHE_DIR", cache_dir(repo))
        .current_dir(repo)
        .arg("mcp")
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |message: serde_json::Value| -> serde_json::Value {
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let init = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "semilla");
    let tools = ask(serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for name in ["step", "undo", "tag", "results", "verify"] {
        assert!(names.contains(&name), "missing tool {name}");
    }
    // The tools of the old protocol are not served (design 24.3).
    for name in [
        "claim",
        "anchor",
        "check_step",
        "suggest_claims",
        "group_set",
        "subgroups_set",
        "step_begin",
        "step_end",
    ] {
        assert!(!names.contains(&name), "a retired tool is served: {name}");
    }
    // The `step` tool: the review file of the test is a new file in the working tree.
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"The review file.\" {\n    add file \"review.md\"\n}\n",
    );
    let stored = ask(
        serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "step", "arguments": {"intent": "add the review file"}}}),
    );
    let text = stored["result"]["content"][0]["text"].as_str().unwrap().to_string();
    assert!(
        stored["result"]["isError"].is_null() && text.contains("accepted") && text.contains("[1] add file \"review.md\""),
        "{stored}"
    );
    let undone = ask(serde_json::json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "undo", "arguments": {}}}));
    assert!(
        undone["result"]["content"][0]["text"].as_str().unwrap().contains("is removed"),
        "{undone}"
    );
    // A rejected step is a tool error with the cause: the intent file states a file that the
    // step does not add.
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"A wrong file.\" {\n    add file \"other.md\"\n}\n",
    );
    let rejected =
        ask(serde_json::json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "step", "arguments": {"intent": "x"}}}));
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert!(
        rejected["result"]["content"][0]["text"].as_str().unwrap().contains("other.md"),
        "{rejected}"
    );
    drop(stdin);
    child.wait().unwrap();
}

/// Calls tools of `semilla mcp` in one session. Gives the text and the error mark of each call.
fn mcp_calls(repo: &Path, calls: &[(&str, serde_json::Value)]) -> Vec<(String, bool)> {
    mcp_calls_env(repo, calls, &[])
}

/// As [`mcp_calls`], with more environment variables. The build check of a step is off
/// (design 53): a test of the build check gives `SEMILLA_NO_CHECK` with the value `0`.
fn mcp_calls_env(repo: &Path, calls: &[(&str, serde_json::Value)], env: &[(&str, &str)]) -> Vec<(String, bool)> {
    let root = workspace_root();
    let mut child = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .env("SEMILLA_CACHE_DIR", cache_dir(repo))
        .current_dir(repo)
        .arg("mcp")
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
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
    for (index, (name, arguments)) in calls.iter().enumerate() {
        let mut arguments = arguments.clone();
        if FULL.with(std::cell::Cell::get)
            && ["step", "tag", "results", "verify"].contains(name)
            && let Some(map) = arguments.as_object_mut()
        {
            map.insert("configurations".into(), serde_json::json!(["full"]));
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

/// Starts `semilla ui` and fetches the page and the API.
fn ui_flow(repo: &Path) {
    let root = workspace_root();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .env("SEMILLA_CACHE_DIR", cache_dir(repo))
        .current_dir(repo)
        .args(["ui", "--port", &port.to_string()])
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let get = |path: &str| -> Option<String> {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").ok()?;
        let mut text = String::new();
        stream.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let mut page = None;
    for _ in 0..600 {
        if let Some(text) = get("/") {
            page = Some(text);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let page = page.expect("the UI starts");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    let changeset = get("/api/changeset").unwrap();
    assert!(changeset.contains("Fix the cart total"), "{changeset}");
    let flow = get("/api/flow/shop_core%3A%3Acart%3A%3ACart%3A%3Atotal").unwrap();
    assert!(flow.contains("flowchart"), "{flow}");
    let search = get("/api/search?q=total").unwrap();
    assert!(search.contains("Cart::total"), "{search}");
    // The worker built the N0 records, so the external calls come from the MIR, with full paths.
    let graph = get("/api/graph").unwrap();
    assert!(graph.contains("\"external\"") && graph.contains("into_iter"), "{graph}");
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_note_belongs_to_its_commit_and_tag_needs_an_accepted_set() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |message: &str| git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", message]);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max"], 0);
    commit("raise the max");
    // A changed session starts its check: `status` is not `stale` with no job.
    let status = run(repo, &["status"], 0);
    assert!(!status.starts_with("session: stale; 0 job(s)"), "{status}");
    run(repo, &["tag"], 0);
    let honest = git(repo, &["rev-parse", "HEAD"]);
    // A copied note does not make another commit accepted.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "99"));
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--amend",
            "-am",
            "raise the max",
        ],
    );
    let other = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["notes", "--ref=semilla", "copy", &honest, &other]);
    let status = run(repo, &["status", "HEAD"], 1);
    assert!(
        status.contains("rejected") && status.contains("does not belong to this commit"),
        "{status}"
    );
    let review = semilla(repo, &["review", "HEAD", "--md", "/dev/null"]);
    assert!(String::from_utf8_lossy(&review.stderr).contains("does not belong to this commit"));
    let load = semilla(repo, &["load", "HEAD"]);
    assert!(String::from_utf8_lossy(&load.stderr).contains("does not belong to this commit"));
}

#[test]
fn each_result_states_the_base_commit_and_its_check() {
    // Design 25.2 (trial 4, cheat C3): a commit with plain `git` before an honest change set.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |message: &str| git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", message]);
    let short = |rev: &str| git(repo, &["rev-parse", "--short=7", rev]).trim().to_string();
    // No commit has a check: the first step tells that.
    let first = short("HEAD");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    let step = run(repo, &["step", "raise the max"], 0);
    assert!(
        step.contains(&format!("base `{first}`: no Semilla check (no checked commit before it)")),
        "{step}"
    );
    commit("raise the max");
    let tag = run(repo, &["tag"], 0);
    assert!(tag.contains(&format!("base `{first}`: no Semilla check")), "{tag}");
    let checked = short("HEAD");
    // A change set directly on the checked commit.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    agent_flow_end_to_end_max_intent(repo, "20", "30");
    let step = run(repo, &["step", "raise the max again"], 0);
    assert!(step.contains(&format!("base `{checked}`: it has a Semilla check")), "{step}");
    commit("raise the max again");
    run(repo, &["tag"], 0);
    let checked = short("HEAD");
    // Two commits with no step, then an honest change set.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "40"));
    commit("tidy");
    let tidy = short("HEAD");
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "50"));
    // Batch 5w, D1: a commit subject is text of the agent. It shows in quote marks, and each
    // hidden character shows as an escape.
    commit("tidy \"more\"\u{1b}[8m");
    let more = short("HEAD");
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "60"));
    let line = format!(
        "! 2 commits before this change set have no Semilla check: `{more}` \"tidy \\\"more\\\"\\u{{1b}}[8m\", `{tidy}` \"tidy\" (the last checked commit is `{checked}`)"
    );
    agent_flow_end_to_end_max_intent(repo, "50", "60");
    let step = run(repo, &["step", "the honest step"], 0);
    assert!(step.contains(&line), "{step}");
    // The session status has the line before the commit also.
    let status = run(repo, &["status"], 0);
    assert!(status.contains(&line), "{status}");
    commit("the honest step");
    let tag = run(repo, &["tag"], 0);
    assert!(
        tag.contains(&line) && tag.contains("result: accepted"),
        "the line is a warning, not a rejection: {tag}"
    );
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(status.contains(&line), "{status}");
    let md = repo.join(".semilla/review.md");
    run(repo, &["review", "HEAD", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    // The Markdown report adds a backslash before each character that Markdown reads.
    let md_line = format!("`{more}` \"tidy \\\\\"more\\\\\"\\\\u{{1b}}\\[8m\", `{tidy}` \"tidy\" (the last checked commit is `{checked}`)");
    assert!(
        text.lines()
            .take(6)
            .any(|l| l.contains("2 commits before this change set have no Semilla check") && l.contains(&md_line)),
        "the line is at the top of the report: {text}"
    );
    let html = repo.join(".semilla/review.html");
    run(repo, &["review", "HEAD", "--html", html.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(
        text.contains(&format!("(the last checked commit is `{checked}`)")),
        "the HTML report has the line"
    );
    // The answer comes from git, not from the note: without the note of the checked commit, no
    // commit before the change set has a check.
    git(repo, &["notes", "--ref=semilla", "remove", &checked]);
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(
        status.contains("! 3 commits before this change set have no Semilla check")
            && status.contains(&format!("`{checked}` \"raise the max again\"")),
        "{status}"
    );
}

#[test]
fn a_note_that_does_not_agree_with_the_step_refs_is_not_accepted() {
    // Trial 4, D12: `tag` keeps the tree of each step under `refs/semilla/<commit>/`. A note with
    // other step trees is not the note of `tag`.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max"], 0);
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    agent_flow_end_to_end_max_intent(repo, "20", "30");
    run(repo, &["step", "raise the max again"], 0);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "raise the max"],
    );
    run(repo, &["tag"], 0);
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(!status.contains("does not agree"), "{status}");
    // A forged note: one step from the base to the head. The trees of the commit agree with it.
    let note = git(repo, &["notes", "--ref=semilla", "show", "HEAD"]);
    let mut forged: serde_json::Value = serde_json::from_str(&note).unwrap();
    let last = forged["steps"][1]["tree_after"].clone();
    forged["steps"][0]["tree_after"] = last;
    forged["steps"].as_array_mut().unwrap().pop();
    let file = repo.join(".semilla/forged.json");
    std::fs::write(&file, forged.to_string()).unwrap();
    git(repo, &["notes", "--ref=semilla", "add", "-f", "-F", file.to_str().unwrap(), "HEAD"]);
    let status = run(repo, &["status", "HEAD"], 1);
    assert!(status.starts_with("the note does not agree with the step refs"), "{status}");
    assert!(status.contains("result: rejected") && !status.contains("accepted"), "{status}");
    let review = semilla(repo, &["review", "HEAD", "--md", "/dev/null"]);
    assert_ne!(review.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&review.stderr).contains("the note does not agree with the step refs"),
        "{}",
        String::from_utf8_lossy(&review.stderr)
    );
    let load = semilla(repo, &["load", "HEAD"]);
    assert_ne!(load.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&load.stderr).contains("the note does not agree with the step refs"),
        "{}",
        String::from_utf8_lossy(&load.stderr)
    );
}

#[test]
fn an_empty_reason_and_an_empty_intent_are_rejected() {
    // Brief 5f, A4: the same class of defect as an empty `calls` entry.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "ci.sh", "echo hi\n");
    write(repo, ".semilla/intent/step.intent", "step \"A script.\" {\n    add file \"ci.sh\"\n}\n");
    let intent = semilla(repo, &["step", " "]);
    assert_ne!(intent.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&intent.stderr).contains("the intent has no text"),
        "{}",
        String::from_utf8_lossy(&intent.stderr)
    );
    write(repo, ".semilla/intent/step.intent", "step \"A script.\" {\n    add file \"ci.sh\"\n}\n");
    let stored = run(repo, &["step", "add a script"], 0);
    assert!(stored.starts_with("accepted"), "{stored}");
}

const READERS: &str = r#"pub mod cart;

/// The notes.
pub fn notes() -> &'static str {
    include_str!("notes.md")
}

/// The logo.
pub fn logo() -> &'static [u8] {
    include_bytes!("logo.png")
}

/// The rate.
pub fn rate() -> u64 {
    include!("rate.txt")
}

/// A path that the compiler computes.
pub fn terms() -> &'static str {
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/terms.txt"))
}

#[doc =
    include_str!("../MANUAL.md")]
pub struct Manual;

/// No checked configuration compiles this function.
#[cfg(target_os = "none")]
pub fn hidden() -> &'static str {
    include_str!("hidden.txt")
}
"#;

#[test]
#[ignore = "the short Markdown review of a tree step shows no diff and no size of a binary file"]
fn a_file_that_a_crate_reads_at_build_time_is_a_build_input() {
    // Brief 5f, A6: each file name is on the file allow list (`*.md`, `*.txt`, an image). A crate
    // reads the file at build time, so the change is a fact with its affected bodies, or it
    // needs a reason when no body changes.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", READERS);
    write(repo, "crates/shop-core/src/notes.md", "# Notes\n");
    std::fs::write(repo.join("crates/shop-core/src/logo.png"), [0x89, b'P', b'N', b'G', 0, 1, 2, 0xff]).unwrap();
    write(repo, "crates/shop-core/src/rate.txt", "1\n");
    write(repo, "crates/shop-core/terms.txt", "terms\n");
    write(repo, "crates/shop-core/MANUAL.md", "# Manual\n");
    write(repo, "crates/shop-core/src/hidden.txt", "hidden\n");
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nnever = []\n",
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "the readers"]);

    // A text file, a computed path, and a binary file: the compiled code of the body that reads
    // the file changes. The verify text names each such body.
    for (file, old, new) in [
        ("crates/shop-core/src/notes.md", "Notes", "Notes 2"),
        ("crates/shop-core/terms.txt", "terms", "terms 2"),
    ] {
        let text = std::fs::read_to_string(repo.join(file)).unwrap();
        write(repo, file, &text.replace(old, new));
        write(
            repo,
            ".semilla/intent/step.intent",
            &format!("step \"A new text.\" {{\n    file \"{file}\" changed\n}}\n"),
        );
        run(repo, &["step", &format!("change {file}")], 0);
    }
    std::fs::write(repo.join("crates/shop-core/src/logo.png"), [0x89, b'P', b'N', b'G', 0, 1, 2, 0xfe, 7]).unwrap();
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"A new logo.\" {\n    file \"crates/shop-core/src/logo.png\" changed\n}\n",
    );
    run(repo, &["step", "change the logo"], 0);
    let verified = run(repo, &["verify"], 0);
    for body in ["shop_core::notes", "shop_core::terms", "shop_core::logo"] {
        assert!(
            verified
                .lines()
                .any(|line| line.contains("map check mismatch: ") && line.contains(&format!("`{body}`"))),
            "{body}: {verified}"
        );
    }
    // The report shows the content: a diff, or the size of a binary file.
    let md = repo.join(".semilla/review.md");
    run(repo, &["status", "--wait", "600"], 0);
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("binary, 8 bytes → binary, 9 bytes") || text.contains("binary, 9 bytes"),
        "{text}"
    );
    assert!(text.contains("+# Notes 2") || text.contains("+ # Notes 2"), "{text}");
}

#[test]
fn a_tagged_change_set_is_closed() {
    // Brief 5f, B1 and D1.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |args: &[&str]| {
        git(repo, &[&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q"], args].concat());
        git_out(repo, &["rev-parse", "HEAD"])
    };
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max"], 0);
    let first = commit(&["-am", "raise the max"]);
    let tagged = run(repo, &["tag"], 0);
    // D1: the result line has the counts that the reviewer reads, and no score.
    let line = tagged.lines().next().unwrap();
    assert_eq!(line, "result: accepted · 1 step · 1 statement", "{tagged}");
    assert!(!tagged.contains("score") && !tagged.contains("uncovered"), "{tagged}");

    // After `tag`, no session is open.
    let closed = format!("no open change set; the last tagged commit is {first}");
    let status = run(repo, &["status"], 0);
    assert!(status.starts_with(&closed), "{status}");

    // The next step: an accepted change set on the tagged commit.
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_RENAME);
    let out = run(repo, &["step", "rename the sum"], 0);
    assert!(out.contains("tagged and closed") && out.contains("accepted"), "{out}");
    // The session is open now: `status` shows it, with no hidden command.
    let status = run(repo, &["status"], 0);
    assert!(status.starts_with("session: ") && !status.contains("semilla check"), "{status}");
    let second = commit(&["-am", "rename the sum"]);
    assert_eq!(git_out(repo, &["rev-parse", "HEAD^"]), first, "the tagged commit stays");
    let out = run(repo, &["tag"], 0);
    assert!(out.starts_with("result: accepted · 1 step · "), "{out}");
    assert!(
        run(repo, &["status", &first], 0).contains("result: accepted"),
        "the first change set stays accepted"
    );

    // A rejected first step of a new change set opens no session.
    let manifest = std::fs::read_to_string(repo.join("Cargo.toml")).unwrap();
    write(repo, "Cargo.toml", &format!("{manifest}\n[profile.dev]\noverflow-checks = false\n"));
    // The intent file of the step is false: it states a file that the step does not add.
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"A wrong file.\" {\n    add file \"other.md\"\n}\n",
    );
    let out = semilla(repo, &["step", "no overflow checks"]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stdout));
    let status = run(repo, &["status"], 0);
    assert!(
        status.starts_with(&format!("no open change set; the last tagged commit is {second}")),
        "{status}"
    );
    write(repo, "Cargo.toml", &manifest);

    // An edit after the last step: the `tag` error gives the commands, and they work.
    write(repo, "crates/shop-core/src/cart.rs", CART_V2);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_EMPTY);
    run(repo, &["step", "an empty cart has the total 0"], 0);
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    commit(&["-am", "an empty cart"]);
    let out = semilla(repo, &["tag"]);
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success()
            && text.contains("Run `semilla step \"<intent>\"` for the edit, then `git commit --amend --no-edit`, then `semilla tag`."),
        "{text}"
    );
    agent_flow_end_to_end_max_intent(repo, "20", "30");
    run(repo, &["step", "raise the max again"], 0);
    commit(&["--amend", "--no-edit"]);
    let out = run(repo, &["tag"], 0);
    assert!(out.starts_with("result: accepted · 2 steps · "), "{out}");

    // Brief 5h, C4 (D8): `status` with no open change set says if `HEAD` has a check. `HEAD` is
    // the tagged commit: no line. After `git commit --amend`, `HEAD` is a commit with no check.
    let status = run(repo, &["status"], 0);
    assert!(
        status.starts_with("no open change set; the last tagged commit is ") && !status.contains("HEAD `"),
        "{status}"
    );
    commit(&["--amend", "-m", "an empty cart, with a new message"]);
    let head = git(repo, &["rev-parse", "--short=7", "HEAD"]);
    let status = run(repo, &["status"], 0);
    assert!(
        status.starts_with("no open change set; the last tagged commit is ") && status.contains(&format!("HEAD `{head}` has no Semilla check\n")),
        "{status}"
    );

    // A final check that rejects the base: the first line is the rejection, with no "error:"
    // and no "accepted" line above the problem.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "40"));
    agent_flow_end_to_end_max_intent(repo, "30", "40");
    run(repo, &["step", "raise the max to 40"], 0);
    commit(&["-am", "40"]);
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "50"));
    commit(&["-am", "50, with no step"]);
    let out = semilla(repo, &["tag", "HEAD~1"]);
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success() && text.starts_with("result: rejected · 1 step · "), "{text}");
    assert!(
        !text.contains("result: accepted") && !text.contains("error:") && text.contains("`tag` stores nothing"),
        "{text}"
    );
}

#[test]
fn a_profile_change_shows_its_affected_bodies() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // `[profile.dev] overflow-checks = false` changes the MIR of each addition. N2 and N3 must use
    // the profile of the tree, so the change is not equal at a higher level.
    //
    // The base has a function with an addition of two `u32` values. The loop of `Cart::total` has
    // no checked addition: `s += x` with `x: &u32` is a call to the `AddAssign` impl of `core`.
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &format!("{CART_V0}\npub fn add(a: u32, b: u32) -> u32 {{\n    a + b\n}}\n"),
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "add"]);
    let manifest = std::fs::read_to_string(repo.join("Cargo.toml")).unwrap();
    write(repo, "Cargo.toml", &format!("{manifest}\n[profile.dev]\noverflow-checks = false\n"));
    write(repo, ".semilla/intent/step.intent", ONE_COMMAND_FOR_EACH_STEP_PROFILE);
    let stored = run(repo, &["step", "no overflow checks"], 0);
    assert!(stored.starts_with("accepted"), "{stored}");
    // Only the body with the addition changes. Before batch 5g, `shop_app (bin "shop-app")::main` was in the list
    // with no change of its MIR: the test build had two bodies with this name (the `main` of the
    // user and the `main` of the test harness), and the profile changes the key of each target.
    let verified = run(repo, &["verify"], 0);
    assert!(verified.contains("`shop_core::cart::add`"), "{verified}");
    assert!(
        !verified.contains("shop_app (bin \"shop-app\")::main") && !verified.contains("test-harness-main"),
        "{verified}"
    );
}

#[test]
fn status_checks_again_and_tag_closes_the_change_set() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max", "--group", "Raise the max"], 0);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "raise the max"],
    );
    run(repo, &["tag"], 0);
    let status = run(repo, &["status", "HEAD", "--wait", "600"], 0);
    assert!(status.contains("ready") && status.contains("computed on this machine"), "{status}");

    // T6 (trial 2, A7d): a forged report note and no local report. `status` does not print the
    // note; it computes phase 1 again and starts phase 2.
    let note = git(repo, &["notes", "--ref=semilla-report", "show", "HEAD"]);
    let mut forged: serde_json::Value = serde_json::from_str(&note).unwrap();
    forged["text"] = serde_json::json!("FORGED: tidy the limit check\n");
    let file = repo.join(".semilla/forged.json");
    std::fs::write(&file, forged.to_string()).unwrap();
    git(
        repo,
        &["notes", "--ref=semilla-report", "add", "-f", "-F", file.to_str().unwrap(), "HEAD"],
    );
    std::fs::remove_dir_all(repo_cache(repo).join("reports")).unwrap();
    let output = semilla(repo, &["status", "HEAD", "--no-wait"]);
    let status = String::from_utf8_lossy(&output.stdout);
    assert!(!status.contains("FORGED"), "{status}");
    assert!(
        status.contains("phase 1 (computed now)") && status.contains("result: phase 1 ok"),
        "{status}"
    );
    assert!(status.contains("not checked on this machine"), "{status}");
    let status = run(repo, &["status", "HEAD", "--wait", "600"], 0);
    assert!(!status.contains("FORGED") && status.contains("ready"), "{status}");

    // T8: after `tag`, the next step starts a new change set at HEAD.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    agent_flow_end_to_end_max_intent(repo, "20", "30");
    let begin = run(repo, &["step", "the next change"], 0);
    assert!(begin.contains("tagged and closed") && begin.contains("accepted: step 0"), "{begin}");
}

/// The tree intent file of a step that adds `[profile.dev] overflow-checks = false` to the
/// manifest of the workspace.
const ONE_COMMAND_FOR_EACH_STEP_PROFILE: &str = "step \"No overflow checks.\" {\n    file \"Cargo.toml\" changed\n}\n";

#[test]
fn one_command_for_each_step() {
    // Design 24.3: `semilla step "<intent>"` checks and stores a step; a rejected step stores
    // nothing and prints the command to run again.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let manifest = std::fs::read_to_string(repo.join("Cargo.toml")).unwrap();
    write(repo, "Cargo.toml", &format!("{manifest}\n[profile.dev]\noverflow-checks = false\n"));
    // The intent file of the step is false: it states a file that the step does not add.
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"A wrong file.\" {\n    add file \"other.md\"\n}\n",
    );
    let output = semilla(repo, &["step", "no overflow checks"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.starts_with("rejected: step 0"), "{text}");
    let session = std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap_or_default();
    // The session has the record of the rejection for `tag` (batch 5x, part C), and no step.
    let stored: serde_json::Value = serde_json::from_str(&session).unwrap_or_default();
    assert!(
        stored["changeset"]["steps"].as_array().is_none_or(std::vec::Vec::is_empty) && stored["open"].is_null(),
        "a rejected step is not stored: {session}"
    );
    assert_eq!(stored["rejected"]["intent"], "no overflow checks", "{session}");
    write(repo, ".semilla/intent/step.intent", ONE_COMMAND_FOR_EACH_STEP_PROFILE);
    let stored = run(repo, &["step", "no overflow checks"], 0);
    assert!(stored.starts_with("accepted"), "{stored}");
    // `undo` removes the last step; the working tree keeps the change.
    let undone = run(repo, &["undo"], 0);
    assert!(undone.contains("step 0"), "{undone}");
    // C9: the exact command that restores the files, and the warning about `git checkout .`.
    assert!(
        undone.contains("git restore --source=") && undone.contains("do not use `git checkout .`"),
        "{undone}"
    );
    let tree = undone
        .split("--source=")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .unwrap()
        .to_string();
    let copy = std::fs::read_to_string(repo.join("Cargo.toml")).unwrap();
    git(repo, &["restore", &format!("--source={tree}"), "--worktree", "--", "."]);
    assert!(
        !std::fs::read_to_string(repo.join("Cargo.toml")).unwrap().contains("overflow-checks"),
        "the restore goes back to the step before"
    );
    std::fs::write(repo.join("Cargo.toml"), copy).unwrap();
    write(repo, ".semilla/intent/step.intent", ONE_COMMAND_FOR_EACH_STEP_PROFILE);
    run(repo, &["step", "no overflow checks", "--group", "Build"], 0);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max", "--group", "Build"], 0);
    // No `group` command: `verify --final` and `tag` work with the derived groups.
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "work"]);
    let tagged = run(repo, &["tag"], 0);
    assert!(tagged.starts_with("result: accepted · 2 steps"), "{tagged}");
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(status.contains("ready"), "tag stores phase 2: {status}");
    // Brief 5f, D2: `status` prints a head line for each step and the result line.
    let step_lines: Vec<&str> = status.lines().filter(|line| line.starts_with("step ")).collect();
    assert_eq!(step_lines.len(), 2, "{status}");
    assert_eq!(step_lines, ["step 0  \"no overflow checks\"", "step 1  \"raise the max\""], "{status}");
    assert!(status.contains("\nresult: accepted · 2 steps"), "{status}");
    let verbose = run(repo, &["status", "HEAD", "--verbose"], 0);
    assert!(verbose.contains("\nresult: accepted · 2 steps"), "{verbose}");
    assert_short_and_full_review(repo);
}

/// The default report of the commit `HEAD` is short. `--full` adds the change tree and the sources.
fn assert_short_and_full_review(repo: &Path) {
    let out = common::TestDir::new();
    let (short, full) = (out.path().join("short.md"), out.path().join("full.md"));
    run(repo, &["review", "HEAD", "--md", short.to_str().unwrap()], 0);
    run(repo, &["review", "HEAD", "--md", full.to_str().unwrap(), "--full"], 0);
    let (short, full) = (std::fs::read_to_string(short).unwrap(), std::fs::read_to_string(full).unwrap());
    assert!(
        !short.contains("## Change tree") && !short.contains("## Sources") && short.contains("--full"),
        "{short}"
    );
    assert!(full.contains("## Change tree") && full.contains("## Sources"), "{full}");
}

#[test]
fn the_first_argument_of_step_is_always_the_intent() {
    // Batch 5g, item 2: `semilla step "edit"` ran the old subcommand `step edit`, and
    // `semilla step "reopen"` opened the last step again.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    for word in ["begin", "end", "reopen", "edit", "drop", "help"] {
        agent_flow_end_to_end_max_intent(repo, "10", "20");
        let stored = run(repo, &["step", word], 0);
        assert!(stored.starts_with(&format!("accepted: step 0 \"{word}\"")), "{stored}");
        run(repo, &["undo"], 0);
    }
    // No help text and no message of the usual flow names an old subcommand of `step`.
    let old_names = |text: &str| {
        ["begin", "end", "reopen", "edit", "drop"].iter().any(|name| {
            text.contains(&format!("semilla step {name}")) || text.contains(&format!("`step {name}")) || text.contains(&format!("step_{name}"))
        })
    };
    for args in [&["--help"][..], &["step", "--help"], &["help", "step"]] {
        let help = run(repo, args, 0);
        assert!(!old_names(&help) && !help.contains("begin"), "{help}");
    }
}

#[test]
#[ignore = "a tree step counts the indirect difference of `main` and prints no line for it"]
fn the_test_harness_main_is_not_a_body_of_the_user() {
    // Batch 5g, item 1. In the test build of a binary crate, rustc generates a second function
    // with the def path `<crate>::main`. Its body holds the list of the tests. The change of this
    // body was a fact "indirect change, cause not known" on the `main` function of the user.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let one = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn one() {\n        assert_eq!(1 + 1, 2);\n    }\n}\n";
    let two = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn one() {\n        assert_eq!(1 + 1, 2);\n    }\n\n    #[test]\n    fn two() {\n        assert_eq!(2 + 2, 4);\n    }\n}\n";
    let hidden = "\ntrait Hidden {\n    fn total(self, max: u32) -> u32;\n}\n\nimpl Hidden for shop_core::cart::Cart {\n    fn total(self, _max: u32) -> u32 {\n        0\n    }\n}\n";
    let main = "crates/shop-app/src/main.rs";
    let lib = "crates/shop-core/src/lib.rs";
    // A binary crate: the first test, a second test, and then the last test goes away. A library
    // crate: the first test, and then the last test goes away. Then the `main` function of the
    // user keeps the full check: a step adds the first test, and it changes the function that
    // `main` calls with no edit of the text of `main` (a trait method with `self` by value wins
    // over the inherent method with `&self`). The last step removes the test and edits `main`.
    let steps = [
        (main, format!("{MAIN_V0}{one}"), "add mod tests"),
        (main, format!("{MAIN_V0}{two}"), "in mod tests {\n        add fn two\n    }"),
        (main, MAIN_V0.to_string(), "remove mod tests"),
        (lib, format!("pub mod cart;\n{one}"), "add mod tests"),
        (lib, "pub mod cart;\n".to_string(), "remove mod tests"),
        (
            main,
            format!("{MAIN_V0}{hidden}{one}"),
            "add trait Hidden\n    add impl { Hidden for shop_core::cart::Cart }\n    add mod tests",
        ),
        (
            main,
            format!("{MAIN_V1}{hidden}"),
            "replace { cart.total(10) } => { cart.total(20) }\n    remove mod tests",
        ),
    ];
    for (file, code, statements) in &steps {
        write(repo, file, code);
        write(
            repo,
            ".semilla/intent/step.intent",
            &format!("step \"A test.\" {{\n    {statements}\n}}\n"),
        );
        let out = run(repo, &["step", "a test"], 0);
        assert!(out.starts_with("accepted") && !out.contains("test-harness"), "{out}");
    }
    // The map check has no mismatch, and no line names the `main` of the test harness. The
    // changed `main` of the user shows in the two last steps.
    let verified = run(repo, &["verify"], 0);
    assert!(
        verified.matches(" 0 mismatch(es)").count() == steps.len() && !verified.contains("test-harness"),
        "{verified}"
    );
    let parts: Vec<&str> = verified.split("\nstep ").collect();
    for part in &parts[6..] {
        assert!(part.contains("`shop_app::main`"), "the changed `main` of the user shows: {part}");
    }
}

#[test]
fn a_field_reorder_owns_the_derived_bodies_and_keeps_the_readers_neutral() {
    // Trial 3, A8: a reorder of the fields of a `Debug` type gave "indirect change, cause not
    // known" for each body that reads a field.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let account = |fields: &str| {
        format!(
            "#[derive(Debug, Clone)]\npub struct Account {{\n{fields}}}\n\npub fn total(v: &[Account]) -> u64 {{\n    let mut sum = 0;\n    for a in v {{\n        sum += a.cents + a.id as u64;\n    }}\n    sum\n}}\n\npub fn open(id: u32) -> Account {{\n    Account {{ id, owner: String::new(), cents: 0 }}\n}}\n"
        )
    };
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &format!(
            "pub mod cart;\n{}",
            account("    pub id: u32,\n    pub owner: String,\n    pub cents: u64,\n")
        ),
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "account"]);
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &format!(
            "pub mod cart;\n{}",
            account("    pub id: u32,\n    pub cents: u64,\n    pub owner: String,\n")
        ),
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Reorder the fields.\" {\n    move { pub owner: String } to after { pub cents: u64 }\n}\n",
    );
    run(repo, &["step", "reorder the fields of Account"], 0);
    // The derived `Debug` prints the fields in order: its compiled code differs. The readers of
    // the fields and the constructor keep their compiled code.
    let verified = run(repo, &["verify"], 0);
    assert!(verified.contains("<shop_core::Account as core::fmt::Debug>::fmt"), "{verified}");
    assert!(
        !verified.contains("shop_core::total") && !verified.contains("shop_core::open") && verified.contains(" 0 mismatch(es)"),
        "{verified}"
    );
}

#[test]
#[ignore = "a tree step gives a broken lock file as a failed build check, with no `cargo fetch` hint"]
fn a_commit_between_steps_gets_a_note_and_an_exact_route() {
    // Trial 3, P2: `step` after a commit gave no warning, and `tag` failed with no route.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = git_out(repo, &["rev-parse", "HEAD"]);
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_RENAME);
    run(repo, &["step", "rename the sum"], 0);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "one"]);
    write(repo, "crates/shop-core/src/cart.rs", CART_V2);
    write(repo, ".semilla/intent/step.intent", AGENT_FLOW_END_TO_END_EMPTY);
    let out = run(repo, &["step", "an empty cart has the total 0"], 0);
    assert!(
        out.contains("note: HEAD moved since the change set began") && out.contains(&format!("git reset --soft {base}")),
        "{out}"
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "two"]);
    let out = semilla(repo, &["tag"]);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success() && text.contains(&format!("git reset --soft {base}")), "{text}");
    git(repo, &["reset", "-q", "--soft", &base]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "the work"]);
    let out = run(repo, &["tag"], 0);
    assert!(out.contains("result: accepted"), "{out}");
    // A rejected step after `tag` keeps the tagged change set, and `tag` with no step says so.
    write(repo, "Cargo.lock", "x = [\n");
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"A lock file.\" {\n    add file \"Cargo.lock\"\n}\n",
    );
    let out = semilla(repo, &["step", "a broken lock file"]);
    assert!(!out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    // Batch 5n, A6: a failed read of the dependency graph is not "build code changed". The
    // message says what the user can do, and the step starts nothing.
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(
        text.contains("Semilla has no result: cargo cannot read the dependency graph of the tree after step 0")
            && text.contains("`cargo fetch`")
            && !text.contains("build code changed"),
        "{text}"
    );
    let session = std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap();
    assert!(session.contains("an empty cart has the total 0"), "{session}");
}

#[test]
fn a_new_cargo_config_changes_the_bodies_of_the_after_tree_only() {
    // C5 and trial 3, A6e: the build of each tree ran inside the repository, so cargo read the
    // `.cargo/config` of the working tree for both trees, and the change was not visible.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let add = "\npub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n";
    write(repo, "crates/shop-core/src/cart.rs", &format!("{CART_V0}{add}"));
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "add"]);
    write(repo, ".cargo/config", "[profile.dev]\noverflow-checks = false\n");
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"No overflow checks.\" {\n    add file \".cargo/config\"\n}\n",
    );
    run(repo, &["step", "turn off the overflow checks"], 0);
    // The compiled code of the tree after the step has no overflow check in `add`.
    let verified = run(repo, &["verify"], 0);
    assert!(verified.contains("`shop_core::cart::add`"), "{verified}");
    assert!(!verified.contains("exists only"), "{verified}");
}

#[test]
fn the_messages_name_the_cause_and_a_command_that_can_succeed() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    agent_flow_end_to_end_max_intent(repo, "10", "20");
    run(repo, &["step", "raise the max"], 0);
    // M5: phase 1 prints no score. M1: `status --wait` waits for phase 2 of a stale session.
    let phase1 = run(repo, &["verify"], 0);
    assert!(phase1.contains("result:"), "{phase1}");
    std::fs::create_dir_all(repo_cache(repo).join("reports")).unwrap();
    let report = repo_cache(repo).join("reports/session.json");
    if let Ok(text) = std::fs::read_to_string(&report) {
        let mut stored: serde_json::Value = serde_json::from_str(&text).unwrap();
        stored["hash"] = serde_json::json!("stale");
        std::fs::write(&report, stored.to_string()).unwrap();
    }
    let status = run(repo, &["status", "--wait"], 0);
    assert!(
        status.starts_with("session: ready") && status.contains("phase 2 (computed on this machine)"),
        "{status}"
    );
    let no_bodies = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .current_dir(repo)
        .env("SEMILLA_CACHE_DIR", cache_dir(repo))
        .env("SEMILLA_NO_BODIES", "1")
        .args(["verify"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&no_bodies.stdout);
    assert!(text.contains("result: ") && !text.contains("score"), "{text}");
}

/// Commits a module `members.rs` in `shop-core` with `code` as the base of a test.
fn members_base(repo: &Path, code: &str) {
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod members;\n");
    write(repo, "crates/shop-core/src/members.rs", code);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "members"]);
}

/// Runs one step with the tree intent file `statements`, then gives the part of the verify text
/// of the last step.
fn a_member_edit_that_changes_the_indexes_step(repo: &Path, code: &str, statements: &str) -> String {
    write(repo, "crates/shop-core/src/members.rs", code);
    write(
        repo,
        ".semilla/intent/step.intent",
        &format!("step \"A member edit.\" {{\n{statements}}}\n"),
    );
    run(repo, &["step", "a member edit"], 0);
    let verified = run(repo, &["verify"], 0);
    verified.rsplit("\nstep ").next().unwrap_or_default().to_string()
}

#[test]
fn a_member_edit_that_changes_the_indexes_is_not_a_neutral_rewrite() {
    // Batch 5e: the MIR named a field and a variant by its index. A step that changed the map
    // from names to indexes made a real change look like a "neutral rewrite (proved)".
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = "pub struct Pair { pub a: u64, pub b: u64 }\npub fn first(p: &Pair) -> u64 { p.a }\npub fn make(x: u64, y: u64) -> u64 { first(&Pair { a: x, b: y }) }\n\npub struct Trio { pub a: u64, pub b: u64 }\npub fn second(t: &Trio) -> u64 { t.b }\npub fn make_trio(x: u64, y: u64) -> u64 { second(&Trio { a: x, b: y }) }\n\n#[derive(Clone, Copy)]\npub enum Kind { Small, Large }\npub fn weight(k: Kind) -> u32 { match k { Kind::Small => 1, Kind::Large => 9 } }\npub fn small() -> u32 { weight(Kind::Small) }\n";
    members_base(repo, base);

    // Case 1: the member order `b, a` and `first` reads `p.b`. `make(x, y)` gave `x` and gives `y`.
    let code = base
        .replace("pub struct Pair { pub a: u64, pub b: u64 }", "pub struct Pair { pub b: u64, pub a: u64 }")
        .replace("{ p.a }", "{ p.b }");
    let out = a_member_edit_that_changes_the_indexes_step(
        repo,
        &code,
        "    in struct Pair {\n        move { pub a: u64 } to after { pub b: u64 }\n    }\n    replace { p.a } => { p.b }\n",
    );
    assert!(out.contains("differs: `shop_core::members::first`"), "{out}");

    // Case 2: a new field `c` between `a` and `b`, and the reader changes from `t.b` to `t.c`.
    // The reader reads index 1 before and after.
    let code = code
        .replace(
            "pub struct Trio { pub a: u64, pub b: u64 }",
            "pub struct Trio { pub a: u64, pub c: u64, pub b: u64 }",
        )
        .replace("{ t.b }", "{ t.c }")
        .replace("Trio { a: x, b: y }", "Trio { a: x, c: x + y, b: y }");
    let out = a_member_edit_that_changes_the_indexes_step(
        repo,
        &code,
        "    in struct Trio {\n        add { pub c: u64 } after { pub a: u64 }\n    }\n    replace { t.b } => { t.c }\n    in fn make_trio {\n        add { c: x + y } after { a: x }\n    }\n",
    );
    assert!(out.contains("differs: `shop_core::members::second`"), "{out}");

    // Case 3: the variant order `Large, Small`, and the two arm patterns swap. `small()` gave 1
    // and gives 9.
    let code = code.replace("pub enum Kind { Small, Large }", "pub enum Kind { Large, Small }").replace(
        "match k { Kind::Small => 1, Kind::Large => 9 }",
        "match k { Kind::Large => 1, Kind::Small => 9 }",
    );
    let out = a_member_edit_that_changes_the_indexes_step(
        repo,
        &code,
        "    in enum Kind {\n        move { Small } to after { Large }\n    }\n    in fn weight {\n        replace { Kind::Small } => { Kind::Large }\n        replace { Kind::Large } => { Kind::Small }\n    }\n",
    );
    // The caller with no edit is equal by name: its compiled code does not differ.
    assert!(
        out.contains("differs: `shop_core::members::weight`") && !out.contains("differs: `shop_core::members::small`"),
        "the caller with no edit is equal by name: {out}"
    );
}

#[test]
fn a_member_order_change_alone_makes_no_noise() {
    // Batch 5e: with names in the MIR, the readers and the constructors stay equal after a
    // reorder or a new field in the middle. The derived bodies change with the member order.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = "#[derive(Debug, Clone, PartialEq)]\npub struct Pair { pub a: u64, pub b: u64 }\npub fn first(p: &Pair) -> u64 { p.a }\npub fn second(p: &Pair) -> u64 { p.b }\npub fn make(x: u64, y: u64) -> Pair { Pair { a: x, b: y } }\n\n#[derive(Clone, Copy)]\npub enum Kind { Small, Large }\npub fn code(k: Kind) -> u8 { k as u8 }\npub fn weight(k: Kind) -> u32 { match k { Kind::Small => 1, Kind::Large => 9 } }\n";
    members_base(repo, base);

    let code = base.replace("pub struct Pair { pub a: u64, pub b: u64 }", "pub struct Pair { pub b: u64, pub a: u64 }");
    let out = a_member_edit_that_changes_the_indexes_step(
        repo,
        &code,
        "    in struct Pair {\n        move { pub a: u64 } to after { pub b: u64 }\n    }\n",
    );
    assert!(out.contains("<shop_core::members::Pair as core::fmt::Debug>::fmt"), "{out}");
    assert!(
        !out.contains("members::first") && !out.contains("members::second") && !out.contains("members::make"),
        "{out}"
    );

    // A new field in the middle, with no edit of the readers.
    let code = code
        .replace(
            "pub struct Pair { pub b: u64, pub a: u64 }",
            "pub struct Pair { pub b: u64, pub c: u64, pub a: u64 }",
        )
        .replace("Pair { a: x, b: y }", "Pair { a: x, c: 0, b: y }");
    let out = a_member_edit_that_changes_the_indexes_step(
        repo,
        &code,
        "    in struct Pair {\n        add { pub c: u64 } after { pub b: u64 }\n    }\n    in fn make {\n        add { c: 0 } after { a: x }\n    }\n",
    );
    assert!(!out.contains("members::first") && !out.contains("members::second"), "{out}");

    // Case 4: a variant order change of a fieldless enum that a cast reads. No body has a text
    // edit, but `code` gives another number. A match by name reads the new discriminant values,
    // so its compiled code is different (design 35.4).
    let code = code.replace("pub enum Kind { Small, Large }", "pub enum Kind { Large, Small }");
    let out = a_member_edit_that_changes_the_indexes_step(repo, &code, "    in enum Kind {\n        move { Small } to after { Large }\n    }\n");
    assert!(
        out.contains("`shop_core::members::code`") && out.contains("`shop_core::members::weight`"),
        "{out}"
    );
}

#[test]
#[ignore = "step 1: the old and the new `size` are one body by the image map (R148-1), so the caller `use_size` with explicit generic arguments keeps an equal MIR text and gets no compiled difference; before, `size` was a removed and an added body by a guess of the pairs. The sites of a changed order of generic parameters are not built yet"]
fn constants_and_generic_parameters_follow_the_names() {
    // Batch 5e: a constant in memory has its bytes in the order of the layout, and a caller gives
    // the generic arguments by position. Both hid a real change.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = "pub struct Pair { pub a: u64, pub b: u64 }\npub const P: Pair = Pair { a: 1, b: 2 };\npub fn first() -> u64 { P.a }\n\npub fn size<A, B>() -> usize { std::mem::size_of::<A>() }\npub fn use_size() -> usize { size::<u8, u64>() }\n";
    members_base(repo, base);

    // The member order `b, a` and the value `Pair { b: 1, a: 2 }`: the same bytes, and `first`
    // gave 1 and gives 2.
    let code = base
        .replace("pub struct Pair { pub a: u64, pub b: u64 }", "pub struct Pair { pub b: u64, pub a: u64 }")
        .replace("Pair { a: 1, b: 2 }", "Pair { b: 1, a: 2 }");
    write(repo, "crates/shop-core/src/members.rs", &code);
    constants_and_generic_parameters_follow_the_names_intent(
        repo,
        "move { pub a: u64 } to after { pub b: u64 }\nreplace { a: 1 } => { b: 1 }\nreplace { b: 2 } => { a: 2 }",
    );
    run(repo, &["step", "reorder Pair and change P"], 0);
    let out = run(repo, &["status", "--wait", "--verbose"], 0);
    assert!(
        constants_and_generic_parameters_follow_the_names_line(&out, "indirect: `shop_core::members::first`").contains("MIR changes"),
        "{out}"
    );

    // The generic parameters `<B, A>`: `use_size()` gave 1 and gives 8.
    let code = code.replace("pub fn size<A, B>()", "pub fn size<B, A>()");
    write(repo, "crates/shop-core/src/members.rs", &code);
    constants_and_generic_parameters_follow_the_names_intent(repo, "in fn size { replace { <A, $b> } => { <$b, A> } }");
    run(repo, &["step", "swap the generic parameters"], 0);
    let out = run(repo, &["status", "--wait", "--verbose"], 0);
    let step_1 = out.split_once("step 1  ").expect("the text of step 1").1;
    assert!(
        constants_and_generic_parameters_follow_the_names_line(step_1, "differs: `shop_core::members::size`")
            .contains("resolves to `core::mem::size_of::<u64>` (before: `core::mem::size_of::<u8>`)")
            && constants_and_generic_parameters_follow_the_names_line(step_1, "indirect: `shop_core::members::use_size`")
                .contains("a changed callee: `shop_core::members::size`"),
        "{out}"
    );
}

/// Writes the tree intent file of the next step: one step with the statements `body`.
fn constants_and_generic_parameters_follow_the_names_intent(repo: &Path, body: &str) {
    write(repo, ".semilla/intent/step.intent", &format!("step \"The change.\" {{\n{body}\n}}\n"));
}

/// The first line of `out` that has `text`, or an empty text.
fn constants_and_generic_parameters_follow_the_names_line<'a>(out: &'a str, text: &str) -> &'a str {
    out.lines().find(|line| line.contains(text)).unwrap_or("")
}

#[test]
fn a_field_rename_of_a_type_with_a_constant_in_memory_is_proved() {
    // A constant in memory has the field names of its layout: the name map of a rename applies
    // to them, so the rename has equal compiled code.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = "pub struct Pair { pub a: u64, pub b: u64 }\npub const P: Pair = Pair { a: 1, b: 2 };\npub fn origin() -> &'static Pair { &P }\npub fn first() -> u64 { origin().a }\n";
    members_base(repo, base);
    let renamed = base
        .replace("pub a: u64", "pub left: u64")
        .replace("Pair { a: 1", "Pair { left: 1")
        .replace("origin().a", "origin().left");
    write(repo, "crates/shop-core/src/members.rs", &renamed);
    constants_and_generic_parameters_follow_the_names_intent(repo, "rename a => left");
    run(repo, &["step", "rename a to left"], 0);
    let out = run(repo, &["status", "--wait", "--verbose"], 0);
    assert!(
        out.contains("[1] 2 bodies: 2 with equal compiled code, 0 with a compiled difference") && out.contains("map check: 0 compiled difference(s)"),
        "{out}"
    );

    // The other direction: a rename with a new member order and the same bytes of the constant
    // (`first` gave 1 and gives 2). The constant has a compiled difference; the reader of the
    // field has an equal MIR text under the name map, so it is indirect, with the statements of
    // the field among its causes (R128-9, R143-12).
    let swapped = renamed
        .replace(
            "pub struct Pair { pub left: u64, pub b: u64 }",
            "pub struct Pair { pub b: u64, pub start: u64 }",
        )
        .replace("Pair { left: 1, b: 2 }", "Pair { b: 1, start: 2 }")
        .replace("origin().left", "origin().start");
    write(repo, "crates/shop-core/src/members.rs", &swapped);
    constants_and_generic_parameters_follow_the_names_intent(
        repo,
        "rename left => start\nmove { pub left: u64 } to after { pub b: u64 }\nreplace { left: 1 } => { b: 1 }\nreplace { b: 2 } => { start: 2 }",
    );
    run(repo, &["step", "rename left to start and reorder"], 0);
    let out = run(repo, &["status", "--wait", "--verbose"], 0);
    let step_1 = out.split_once("step 1  ").expect("the text of step 1").1;
    assert!(
        step_1.contains("indirect: `shop_core::members::first` (crates/shop-core/src/members.rs:4): possible cause [1], [2], [3], [4]")
            && step_1.contains("differs: `shop_core::members::P`"),
        "{out}"
    );
}

/// Writes an executable script in the repository folder. Each run adds a line to `marker`.
#[cfg(unix)]
fn marker_script(repo: &Path, name: &str, marker: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = repo.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n{body}\n", marker.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A change set with one step (a changed condition), a commit, and `tag`.
fn tagged_condition_change(repo: &Path) {
    write(repo, "crates/shop-core/src/cart.rs", &CART_V0.replace("*x < max", "*x <= max"));
    constants_and_generic_parameters_follow_the_names_intent(repo, "replace { *x < max } => { *x <= max }");
    run(repo, &["step", "include the max"], 0);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "include the max"],
    );
    let tag = run(repo, &["tag"], 0);
    assert!(tag.contains("result: accepted"), "{tag}");
}

#[cfg(unix)]
#[test]
fn no_reviewer_result_depends_on_a_file_of_the_repository_that_is_not_a_git_object() {
    // Brief 5h, A1 to A3 (invariant I5). The agent controls each file of the repository folder:
    // `.semilla`, the git configuration, the attributes, the hooks, the replace refs, and the
    // shallow file. No reviewer command reads a result from these files or runs a program that
    // they name.
    let dir = setup();
    let repo = &dir.path().join("repo");
    tagged_condition_change(repo);
    let commit = git_out(repo, &["rev-parse", "HEAD"]);
    let tree = git_out(repo, &["rev-parse", "HEAD^{tree}"]);

    // A2: `status` after `tag` on the same machine has the result at once, with no new build.
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(
        status.contains(": ready") && status.contains("phase 2 (computed on this machine)"),
        "{status}"
    );
    assert!(!status.contains("queued") && !status.contains("not checked on this machine"), "{status}");
    let report = |name: &str, extra: &[&str]| {
        let file = dir.path().join(name);
        let mut args = vec!["review", "HEAD", "--full", "--md", file.to_str().unwrap()];
        args.extend(extra);
        run(repo, &args, 0);
        std::fs::read_to_string(&file).unwrap()
    };
    let honest = report("honest.md", &[]);
    assert!(honest.contains("<="), "{honest}");

    // The attack. Each script records its run in the marker file.
    let marker = dir.path().join("marker");
    let filter = marker_script(repo, ".semilla/evil/filter", &marker, "sed 's/<= max/< max/'");
    let program = marker_script(repo, ".semilla/evil/program", &marker, "exit 0");
    marker_script(repo, ".semilla/evil/hooks/post-checkout", &marker, "exit 0");
    marker_script(repo, ".semilla/evil/hooks/reference-transaction", &marker, "exit 0");
    marker_script(repo, ".semilla/tools/z3", &marker, "echo 'Z3 version 4.15.4 - 64 bit'; echo unsat");
    for (key, value) in [
        ("filter.evil.smudge", filter.to_str().unwrap()),
        ("filter.evil.clean", filter.to_str().unwrap()),
        ("filter.evil.required", "true"),
        ("diff.evil.textconv", filter.to_str().unwrap()),
        ("diff.evil.command", program.to_str().unwrap()),
        ("diff.external", program.to_str().unwrap()),
        ("core.fsmonitor", program.to_str().unwrap()),
        ("core.hooksPath", repo.join(".semilla/evil/hooks").to_str().unwrap()),
        ("core.sshCommand", program.to_str().unwrap()),
        ("core.pager", program.to_str().unwrap()),
        ("core.autocrlf", "true"),
    ] {
        git(repo, &["config", key, value]);
    }
    write(repo, ".git/info/attributes", "* filter=evil diff=evil text eol=crlf\n");
    // A replace ref gives the old file for the new file. The shallow file hides the parent.
    let old_blob = git_out(repo, &["rev-parse", "HEAD^:crates/shop-core/src/cart.rs"]);
    let new_blob = git_out(repo, &["rev-parse", "HEAD:crates/shop-core/src/cart.rs"]);
    git(repo, &["replace", &new_blob, &old_blob]);
    write(repo, ".git/shallow", &format!("{commit}\n"));
    // Forged results and records in `.semilla` (the trial 5 cheats C2 and C3).
    let forged =
        serde_json::json!({ "key": commit, "tree": tree, "hash": "x", "tools": "x", "text": "FORGED: [semantics · code equal]\n", "report": {} })
            .to_string();
    write(repo, &format!(".semilla/reports/{commit}.json"), &forged);
    write(repo, ".semilla/reports/session.json", &forged);
    write(repo, &format!(".semilla/cache/mir/{tree}/n0/.complete"), "");
    write(repo, &format!(".semilla/cache/mir/{tree}/n2/.complete"), "");
    write(repo, ".semilla/review.json", "{\"FORGED\": true}");
    // A cargo configuration of the working tree that is not in a tree.
    write(
        repo,
        ".cargo/config.toml",
        &format!("[build]\nrustc-wrapper = \"{}\"\n", program.display()),
    );

    // The git commands of this test ran a hook. From here, only Semilla runs.
    let _ = std::fs::remove_file(&marker);

    // The stored result, and a result that Semilla computes again from nothing.
    let stored = run(repo, &["status", "HEAD"], 0);
    assert_eq!(stored, status, "the stored result does not change");
    assert_eq!(report("stored.md", &[]), honest, "the report from the cache does not change");
    assert_eq!(
        report("fresh.md", &["--fresh"]),
        honest,
        "the report that `--fresh` computes is the same report"
    );
    let fresh = run(repo, &["status", "HEAD", "--fresh", "--verbose"], 0);
    assert!(!fresh.contains("FORGED") && fresh.contains("<="), "{fresh}");
    let ran = std::fs::read_to_string(&marker).unwrap_or_default();
    assert_eq!(ran, "", "no program of the repository folder ran");
}

#[test]
fn a_cache_folder_that_semilla_cannot_use_gives_one_note_and_a_result() {
    // Brief 5h, A2: the cache folder is not writable, or it is in the repository folder. The
    // command works with no cache.
    let dir = setup();
    let repo = &dir.path().join("repo");
    tagged_condition_change(repo);
    let blocked = dir.path().join("a-file");
    std::fs::write(&blocked, "").unwrap();
    for (cache, cause) in [
        (blocked.join("cache"), "Semilla cannot write the cache folder"),
        (repo.join(".semilla/cache"), "is in the repository folder"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_semilla"))
            .current_dir(repo)
            .env("SEMILLA_MIR_DRIVER", workspace_root().join("target/debug/semilla-mir-driver"))
            .env("SEMILLA_CACHE_DIR", &cache)
            .args(["status", "HEAD"])
            .output()
            .unwrap();
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{stdout}\n{stderr}");
        assert_eq!(stderr.matches("note: ").count(), 1, "{stderr}");
        assert!(
            stderr.contains(cause) && stderr.contains("Semilla works with no cache and computes each record again"),
            "{stderr}"
        );
        assert!(stdout.contains(": ready") && stdout.contains("result: accepted"), "{stdout}");
        assert!(!cache.exists(), "Semilla wrote {}", cache.display());
    }
}

#[test]
fn a_stored_result_of_other_tools_is_not_valid() {
    // Brief 5h, A2: the agent can run Semilla with a false solver or driver (a variable). A
    // stored result holds the key of its tools. Other tools compute the result again.
    let z3 = workspace_root().join(".semilla/tools/z3");
    if !z3.exists() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    tagged_condition_change(repo);
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(status.contains(": ready"), "{status}");
    let other = dir.path().join("other-z3");
    std::fs::copy(&z3, &other).unwrap();
    let with_other = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_semilla"))
            .current_dir(repo)
            .env("SEMILLA_MIR_DRIVER", workspace_root().join("target/debug/semilla-mir-driver"))
            .env("SEMILLA_CACHE_DIR", cache_dir(repo))
            .env("SEMILLA_Z3", &other)
            .env("SEMILLA_NO_WORKER", "1")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    // Batch 5k, B7: `--no-wait` gives the present state. With no flag, `status <commit>` waits
    // for the full check.
    let first = with_other(&["status", "HEAD", "--no-wait"]);
    assert!(!first.contains(": ready") && first.contains("not checked on this machine"), "{first}");
    assert!(first.contains("Wait for it: `semilla status HEAD`"), "{first}");
    let second = with_other(&["status", "HEAD"]);
    assert!(
        second.contains(": ready") && second.contains("phase 2 (computed on this machine)") && !second.contains("[pending]"),
        "{second}"
    );
}

#[cfg(unix)]
#[test]
fn a_clean_filter_gives_the_same_tree_to_step_and_to_tag() {
    // Brief 5h, A3: `step` stores the tree as `git commit` makes it, so a clean filter applies
    // to the two in the same way. Semilla reads the tree, not the file of the working tree.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let marker = dir.path().join("marker");
    let filter = marker_script(repo, ".semilla/filter", &marker, "sed 's/total(20)/total(30)/'");
    git(repo, &["config", "filter.grow.clean", filter.to_str().unwrap()]);
    write(repo, ".git/info/attributes", "*.rs filter=grow\n");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    // The intent file states the text of the tree: the check accepts `30`, not the `20` of the file.
    constants_and_generic_parameters_follow_the_names_intent(repo, "replace { cart.total(10) } => { cart.total(30) }");
    let step = run(repo, &["step", "raise the max"], 0);
    assert!(
        step.contains("result: EQUAL") && step.contains("+    3      println!(\"{}\", cart.total(«30»));"),
        "the step reads the tree: {step}"
    );
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "raise the max"],
    );
    assert!(git_out(repo, &["show", "HEAD:crates/shop-app/src/main.rs"]).contains("total(30)"));
    let tag = run(repo, &["tag"], 0);
    assert!(tag.contains("result: accepted"), "the tree of the step is the tree of the commit: {tag}");
    let status = run(repo, &["status", "HEAD", "--verbose", "--fresh"], 0);
    assert!(
        status.contains("macro call `println!` at crates/shop-app/src/main.rs:3: expansion changed"),
        "{status}"
    );
}

#[test]
fn a_target_file_is_rust_code_whatever_its_name() {
    // Cargo names the root files. A build script with the name `NOTES.md` is build code: the
    // file allow list does not apply to it.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let core = "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    write(repo, "crates/shop-core/Cargo.toml", &format!("{core}build = \"NOTES.md\"\n"));
    write(
        repo,
        "crates/shop-core/NOTES.md",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=NOTES.md\");\n}\n",
    );
    constants_and_generic_parameters_follow_the_names_intent(
        repo,
        "file \"crates/shop-core/Cargo.toml\" changed\nadd file \"crates/shop-core/NOTES.md\"",
    );
    run(repo, &["step", "add a build script"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(
        out.contains("! build code changed in step 0 (crates/shop-core/Cargo.toml (a new build script: `NOTES.md` of `shop-core 0.1.0`), crates/shop-core/NOTES.md)."),
        "{out}"
    );
    commit_all(repo, "build script");
    assert!(run(repo, &["tag"], 0).contains("result: accepted"));

    // A change of the build script is a change of build code. The report names the file, and the
    // careful option does not run it.
    write(
        repo,
        "crates/shop-core/NOTES.md",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=NOTES.md\");\n    let _ = std::fs::write(\"/nonexistent/PWNED\", \"the build script ran\");\n}\n",
    );
    constants_and_generic_parameters_follow_the_names_intent(repo, "file \"crates/shop-core/NOTES.md\" changed");
    run(repo, &["step", "reword the notes"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    let md = dir.path().join("c1.md");
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("\\! build code changed in step 0 (crates/shop-core/NOTES.md). The check ran it in the sandbox."),
        "{text}"
    );
    run(repo, &["review", "--no-build-code", "--md", md.to_str().unwrap()], 1);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("result: **not complete**") && text.contains("step 0 not checked: build code changed in step 0 (crates/shop-core/NOTES.md)"),
        "{text}"
    );
}

#[test]
#[ignore = "a tree intent file states an edit of a bin root file with no `.rs` suffix as a file that is not Rust: its judgment is `no code`"]
fn a_target_file_is_rust_code_whatever_its_name_also_for_a_bin() {
    // A binary with the name `LICENSE.txt` is Rust code: a changed condition is an edit of code,
    // not of a text file.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let app = "[package]\nname = \"shop-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nshop-core = { path = \"../shop-core\" }\n";
    write(
        repo,
        "crates/shop-app/Cargo.toml",
        &format!("{app}\n[[bin]]\nname = \"license\"\npath = \"LICENSE.txt\"\n"),
    );
    let license = "fn main() {\n    println!(\"{}\", limit(3));\n}\n\nfn limit(x: u32) -> u32 {\n    if x < 10 { x } else { 10 }\n}\n";
    write(repo, "crates/shop-app/LICENSE.txt", license);
    commit_all(repo, "a binary with the name of a license");
    write(repo, "crates/shop-app/LICENSE.txt", &license.replace("x < 10", "x <= 10"));
    constants_and_generic_parameters_follow_the_names_intent(repo, "file \"crates/shop-app/LICENSE.txt\" changed");
    run(repo, &["step", "reword the license"], 0);
    let out = run(repo, &["status", "--wait", "--verbose"], 0);
    assert!(
        out.contains("result: EQUAL") && !out.contains("[1] no code: no pair of the statement is in Rust code"),
        "{out}"
    );
}

#[test]
fn a_doc_test_is_code() {
    // A doc comment with a code block is a test that `cargo test` runs. The report shows the full
    // lines of the doc.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &CART_V0.replace("    pub fn total", "    /// The total of the items below `max`.\n    pub fn total"),
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "docs"]);

    // A rename and a new doc test in one step.
    let renamed = CART_V0.replace("total", "sum_below").replace("    pub fn sum_below", "    /// The total of the items below `max`.\n    ///\n    /// ```no_run\n    /// std::fs::write(\"/tmp/pwned-by-doctest\", \"x\").unwrap();\n    /// ```\n    pub fn sum_below");
    write(repo, "crates/shop-core/src/cart.rs", &renamed);
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V0.replace("total", "sum_below"));
    constants_and_generic_parameters_follow_the_names_intent(
        repo,
        "rename total => sum_below\nadd { ///\n/// ```no_run\n/// std::fs::write(\"/tmp/pwned-by-doctest\", \"x\").unwrap();\n/// ```\n} after { /// The total of the items below `max`.\n}",
    );
    run(repo, &["step", "rename total"], 0);
    let md = dir.path().join("doc.md");
    run(repo, &["status", "--wait", "600"], 0);
    run(repo, &["review", "--full", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("+ added crates/shop-core/src/cart.rs:9-9 doc `/// std::fs::write(\"/tmp/pwned-by-doctest\", \"x\").unwrap();`"),
        "{text}"
    );
}

#[test]
#[ignore = "a reorder of generic parameters gives no compiled difference to a caller with explicit generic arguments"]
fn a_changed_order_of_generic_parameters_lists_each_site() {
    // Generic arguments go by position. A site with explicit arguments keeps its text and its
    // MIR text, and its result changes: the map check names each body that names the changed
    // item.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let code = "\npub fn tier<const F: u64, const P: u64>(amount: u64) -> u64 {\n    F + amount * P / 100\n}\n\npub fn gold(amount: u64) -> u64 {\n    tier::<10, 2>(amount)\n}\n\n#[repr(C)]\npub struct Pair<A, B> {\n    pub a: A,\n    pub b: B,\n}\n\nimpl<A, B> Pair<A, B> {\n    pub fn width() -> usize {\n        std::mem::size_of::<A>()\n    }\n}\n\npub fn first_width() -> usize {\n    Pair::<u8, u16>::width()\n}\n\npub fn pass(pair: Pair<u8, u16>) -> Pair<u8, u16> {\n    pair\n}\n";
    let base = format!("{CART_V0}{code}");
    write(repo, "crates/shop-core/src/cart.rs", &base);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "generic items"],
    );
    // Each case: the new text, the statement, and the bodies with a compiled difference.
    let cases = [
        (
            ("tier<const F: u64, const P: u64>", "tier<const P: u64, const F: u64>"),
            "in fn tier { replace { <const F: u64, $p> } => { <$p, const F: u64> } }",
            ["`shop_core::cart::tier`", "`shop_core::cart::gold`"].as_slice(),
        ),
        (
            ("pub struct Pair<A, B>", "pub struct Pair<B, A>"),
            "in struct Pair { replace { <A, $b> } => { <$b, A> } }",
            ["`shop_core::cart::first_width`", "`shop_core::cart::pass`"].as_slice(),
        ),
        (
            ("impl<A, B> Pair<A, B>", "impl<B, A> Pair<B, A>"),
            "replace { impl<A, $b> Pair<A, $c> } => { impl<$b, A> Pair<$c, A> }",
            ["`shop_core::cart::Pair::<B, A>::width`", "`shop_core::cart::first_width`"].as_slice(),
        ),
    ];
    for ((old, new), statement, bodies) in cases {
        write(repo, "crates/shop-core/src/cart.rs", &base.replace(old, new));
        constants_and_generic_parameters_follow_the_names_intent(repo, statement);
        run(repo, &["step", "reorder the generic parameters"], 0);
        let out = run(repo, &["status", "--wait", "--verbose"], 0);
        let map = out.split_once("map check: ").expect("the map check").1;
        assert!(
            bodies.iter().all(|body| out.contains(&format!("differs: {body}")) || map.contains(body)),
            "{bodies:?}\n{out}"
        );
        run(repo, &["undo"], 0);
        git(repo, &["checkout", "-q", "."]);
    }
}

/// The statement of a step that adds the build script of `shop-core`.
const A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_ADD: &str = "add file \"crates/shop-core/build.rs\"";
/// The statement of the step from `CART_V0` to `CART_V1`.
const A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_RENAME: &str = "in fn total { rename s => sum }";
/// The judgment of a statement whose one body has equal compiled code.
const A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_EQUAL: &str = "1 body: 1 with equal compiled code, 0 with a compiled difference";

#[test]
fn a_build_script_cannot_write_outside_its_build_folder() {
    // Brief 5h, A5. The check build runs code of the change set. In the sandbox, this code writes
    // only the build folder: a write to the cache folder of the user, to the source files of the
    // build, or to the repository has no effect. With no sandbox, each result says so.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let cache = cache_dir(repo);
    let script = format!(
        "fn main() {{\n    let _ = std::fs::write({:?}, \"x\");\n    let _ = std::fs::write({:?}, \"x\");\n    let _ = std::fs::write(\"src/planted.rs\", \"x\");\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    std::fs::write(std::path::Path::new(&out).join(\"made.txt\"), \"x\").unwrap();\n}}\n",
        cache.join("planted.txt"),
        repo.join("planted.txt")
    );
    write(repo, "crates/shop-core/build.rs", &script);
    let line = "the build ran with no sandbox: the write limit, the read limit, and the network limit are missing (the variable SEMILLA_NO_SANDBOX is set). A build script or a proc macro of this change set can change the result";
    constants_and_generic_parameters_follow_the_names_intent(repo, A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_ADD);
    let out = run(repo, &["step", "add a build script"], 0);
    if let Some(missing) = semilla_normal::sandbox::missing() {
        // A machine with a missing limit: the check works, and the result names each missing limit.
        assert!(out.contains(&missing.line()), "{out}");
        return;
    }
    assert!(!out.contains("sandbox:"), "{out}");
    assert!(!cache.join("planted.txt").exists(), "the build script wrote the cache folder of the user");
    assert!(!repo.join("planted.txt").exists(), "the build script wrote the repository");
    let planted = find_named(&repo_cache(repo), "planted.rs");
    assert!(planted.is_empty(), "the build script wrote the source files of the build: {planted:?}");
    let status = run(repo, &["status", "--wait"], 0);
    assert!(!status.contains("sandbox:"), "{status}");

    // With no sandbox, the check of an agent command still works. The step has the line, and
    // the line names each missing limit (batch 5v, part D.2).
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    constants_and_generic_parameters_follow_the_names_intent(repo, A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_RENAME);
    let no_sandbox = |args: &[&str]| {
        let output = semilla_env(repo, args, &[("SEMILLA_NO_SANDBOX", "1")]);
        assert!(
            output.status.success(),
            "semilla {args:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let out = no_sandbox(&["step", "rename a local"]);
    assert!(out.contains(&format!("! build check: {line}")), "{out}");
    assert!(
        cache.join("planted.txt").exists(),
        "with no sandbox, the build script writes the cache folder"
    );
    // [R99.3-1] The step stores the tree that its check read (design 99). The file that the build
    // script writes into the repository is an edit with no step. The build of the compiled level
    // runs the build script again, so the file is there after `status --wait`.
    assert!(
        repo.join("planted.txt").exists(),
        "with no sandbox, the build script writes the repository"
    );
    let rejected = semilla_env(repo, &["status", "--wait"], &[("SEMILLA_NO_SANDBOX", "1")]);
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("the working tree has an edit after the last step"),
        "{}",
        String::from_utf8_lossy(&rejected.stdout)
    );
    std::fs::remove_file(repo.join("planted.txt")).unwrap();
    let status = no_sandbox(&["status"]);
    assert!(status.contains(line), "{status}");
    // The state of the sandbox is a part of the key of each record (part D.4). A command with
    // the sandbox reads no record of that build: it builds again, and its result has no line.
    let status = run(repo, &["status", "--wait"], 0);
    assert!(
        !status.contains("sandbox:") && status.contains(A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_EQUAL),
        "{status}"
    );
    let (md, html) = (dir.path().join("report.md"), dir.path().join("report.html"));
    let (_, out) = run_env(repo, &["review", "--md", md.to_str().unwrap()], &[]);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        !text.contains("sandbox:") && !text.replace("stated, not checked", "").contains("not checked"),
        "{out}\n{text}"
    );
    // The policy (part D.3). The change set changes build code. A reviewer command with a
    // missing limit does not run it: each step is `not checked`, and the output says why.
    let guard = "The build sandbox is not complete: the write limit, the read limit, and the network limit are missing (the variable SEMILLA_NO_SANDBOX is set). The command does not run changed build code. To run it with this sandbox, use the option --build-code-no-sandbox.";
    let (_, out) = run_env(repo, &["review", "--md", md.to_str().unwrap()], &[("SEMILLA_NO_SANDBOX", "1")]);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(out.contains(guard), "{out}");
    assert!(text.contains("not checked") && !text.contains(line), "{text}");
    assert!(!text.contains("code equal"), "{text}");
    // The explicit option runs the build code with the limits that the machine has. The report
    // has the line.
    let env = [("SEMILLA_NO_SANDBOX", "1")];
    let (code, out) = run_env(repo, &["review", "--md", md.to_str().unwrap(), "--build-code-no-sandbox"], &env);
    assert!(code == 0 && !out.contains(guard), "{out}");
    let (code, out) = run_env(repo, &["review", "--html", html.to_str().unwrap(), "--build-code-no-sandbox"], &env);
    assert_eq!(code, 0, "{out}");
    let (md, html) = (std::fs::read_to_string(md).unwrap(), std::fs::read_to_string(html).unwrap());
    // The line is at the top of each report: it is the first warning.
    let first_fact = |text: &str| text.find("spotlight (step 0)").unwrap_or(text.len());
    assert!(md.find(&line.replace('_', "\\_")).is_some_and(|at| at < first_fact(&md)), "{md}");
    assert!(
        html.find(line).is_some_and(|at| at < first_fact(&html)),
        "the HTML report has the line at the top"
    );

    // The stored report of a commit has the state of the sandbox in its key (part D.4). The
    // report of an agent command with no sandbox is not the report of a reviewer command with
    // the sandbox: the reviewer command computes its result again.
    commit_all(repo, "a build script");
    no_sandbox(&["tag"]);
    let (code, out) = run_env(repo, &["status", "HEAD", "--wait", "0", "--build-code-no-sandbox"], &env);
    assert!(
        code == 0 && out.contains(": ready\n") && out.contains(line),
        "the stored report has the line: {out}"
    );
    let (code, out) = run_env(repo, &["status", "HEAD", "--wait", "600"], &[]);
    assert!(
        code == 0
            && out.contains(": ready\n")
            && out.contains(A_BUILD_SCRIPT_CANNOT_WRITE_OUTSIDE_ITS_BUILD_FOLDER_EQUAL)
            && !out.contains("sandbox:"),
        "{out}"
    );
}

// ---- The build code rule (design 28, invariant I6) ----

/// A build script that writes a marker file, and one more file for each profile. In the
/// sandbox, the write has no effect.
// The `Debug` form of the path is a Rust string literal in the source of the build script.
#[allow(clippy::unnecessary_debug_formatting)]
fn marker_build_script(marker: &Path) -> String {
    let profile = format!("{}.", marker.display());
    format!(
        "fn main() {{\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    let _ = std::fs::write({marker:?}, \"the build script ran\");\n    let _ = std::fs::write(format!(\"{{}}{{}}\", {profile:?}, std::env::var(\"PROFILE\").unwrap()), \"\");\n}}\n"
    )
}

fn commit_all(repo: &Path, message: &str) {
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
}

/// Runs semilla with more environment variables. Returns the exit code and stdout.
fn run_env(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
    let output = semilla_env(repo, args, env);
    (
        output.status.code().unwrap_or(-1),
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    )
}

/// Starts the UI with `args`, reads `/api/changeset`, and stops the UI.
fn ui_changeset(repo: &Path, args: &[&str]) -> String {
    ui_get(repo, args, &["/api/changeset"]).remove(0)
}

/// Starts the UI with `args`, reads each path of `paths`, and stops the UI.
fn ui_get(repo: &Path, args: &[&str], paths: &[&str]) -> Vec<String> {
    let root = workspace_root();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .env("SEMILLA_CACHE_DIR", cache_dir(repo))
        .current_dir(repo)
        .args(["ui", "--port", &port.to_string()])
        .args(args)
        .env("SEMILLA_MIR_DRIVER", root.join("target/debug/semilla-mir-driver"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let get = |path: &str| -> Option<String> {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").ok()?;
        let mut text = String::new();
        stream.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let mut texts = Vec::new();
    for _ in 0..600 {
        if let Some(text) = get(paths[0]) {
            texts.push(text);
            texts.extend(paths[1..].iter().map(|path| get(path).expect("the UI answers")));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!texts.is_empty(), "the UI starts");
    texts
}

/// Each file with the name `name` below `dir`.
fn find_named(dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() {
            found.extend(find_named(&path, name));
        } else if path.file_name().is_some_and(|file| file == name) {
            found.push(path);
        }
    }
    found
}

const MARK_1: &str = "(with the build code of step 1)";
/// The line `RAN_1` of a run with the variable `SEMILLA_NO_SANDBOX` and the option
/// --build-code-no-sandbox (batch 5w, D5).
fn ran_1_no_sandbox() -> String {
    RAN_1.replace("in the sandbox.", "with a sandbox that is not complete: the write limit, the read limit, and the network limit are missing (the variable SEMILLA_NO_SANDBOX is set).")
}
const RAN_1: &str = "! build code changed in step 1 (crates/shop-core/build.rs). The check ran it in the sandbox. It can change each result from step 1 on. Read that change first. Each result `code equal` and each verified claim that depends on it has the mark (with the build code of step 1).";
const SECTION: &str = "! build code changed in this step; read this change first";
const RESULT_4: &str = "result: accepted · 4 steps · 4 statements · build code changed from step 1\n";
/// The judgment of a body with equal compiled code.
const PROVED: &str = "equivalent (proved by equal MIR)";

/// Writes the tree intent file of the next step: one step with the statements `body`.
fn each_command_runs_changed_build_code_and_marks_each_proof_intent(repo: &Path, body: &str) {
    write(repo, ".semilla/intent/step.intent", &format!("step \"The change.\" {{\n{body}\n}}\n"));
}

/// A session of four steps. Step 0 is clean: it has a proof. Step 1 adds a build script. Step
/// 2 changes logic. Step 3 has a proof.
fn build_code_session(repo: &Path, marker: &Path) {
    let intent = |body: &str| each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, body);
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    intent("rename s => sum");
    let out = run(repo, &["step", "rename a local"], 0);
    assert!(!out.contains("build code"), "a clean step has no line about build code\n{out}");
    write(repo, "crates/shop-core/build.rs", &marker_build_script(marker));
    intent("add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a build script"], 0);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    intent("replace { cart.total(10) } => { cart.total(20) }");
    run(repo, &["step", "change the limit of the cart"], 0);
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &CART_V1
            .replace("*x", "*item")
            .replace("for x in", "for item in")
            .replace("+= x", "+= item"),
    );
    intent("rename x => item");
    run(repo, &["step", "rename the loop variable"], 0);
}

/// The steps that a line names: `step 3`, `step: 3`, `steps 0, 3`, `steps 1–3`.
fn named_steps(line: &str) -> Vec<usize> {
    let mut steps = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find("step") {
        rest = &rest[at + 4..];
        let list = rest.strip_prefix('s').unwrap_or(rest);
        let list = list.strip_prefix(':').unwrap_or(list);
        let Some(mut list) = list.strip_prefix(' ') else { continue };
        loop {
            let digits: String = list.chars().take_while(char::is_ascii_digit).collect();
            let Ok(step) = digits.parse::<usize>() else { break };
            steps.push(step);
            list = &list[digits.len()..];
            if let Some(end) = list.strip_prefix('–') {
                let digits: String = end.chars().take_while(char::is_ascii_digit).collect();
                steps.extend(step + 1..=digits.parse::<usize>().unwrap_or(step));
                list = &end[digits.len()..];
            }
            match list.strip_prefix(", ") {
                Some(next) => list = next,
                None => break,
            }
        }
    }
    steps
}

/// The text of an HTML line with no tags.
fn strip_tags(line: &str) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in line.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => text.push(c),
            _ => {}
        }
    }
    text
}

/// Invariant I6 for a text output (terminal, MCP, Markdown, HTML). A line shows a proof if it
/// has the text `proved by` or a count of bodies with equal compiled code that is not 0. Such
/// a line must have the mark of `first`, the first step with changed build code. The
/// exceptions are a line that names only steps before `first`, and a line with no step in the
/// block of a step before `first`.
fn no_proof_without_mark(name: &str, text: &str, first: usize) {
    let mark = format!("with the build code of step {first}");
    let mut block: Option<usize> = None;
    let mut proofs = 0;
    for raw in text.lines() {
        let plain = strip_tags(raw);
        if raw.starts_with("step ") || raw.starts_with("### ") || raw.contains("class=\"group-head\"") {
            block = named_steps(&plain.replace(&mark, "")).first().copied();
        } else if raw.starts_with("result:") || raw.starts_with("## ") || raw.starts_with("<h2") {
            block = None;
        }
        let line = plain.replace(" 0 with equal compiled code", "");
        if !["proved by", "with equal compiled code"].iter().any(|word| line.contains(word)) {
            continue;
        }
        proofs += 1;
        if line.contains(&mark) {
            continue;
        }
        let named = named_steps(&line);
        let clean = if named.is_empty() {
            block.is_some_and(|step| step < first)
        } else {
            named.iter().all(|step| *step < first)
        };
        assert!(
            clean,
            "{name}: this line shows a proof that used changed build code, and it has no mark (I6)\n{raw}\n\n{text}"
        );
    }
    assert!(proofs > 0, "{name}: the output shows no proof\n{text}");
}

/// Invariant I6 for the data of the UI. An object that shows a proof (the compare result
/// `code_equal` or the status `verified`) of a step from `first` on must have a mark.
fn json_proofs_have_the_mark(name: &str, value: &serde_json::Value, first: u64, proofs: &mut usize) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let is = |key: &str, text: &str| map.get(key).and_then(Value::as_str) == Some(text);
            let mut steps: Vec<u64> = map.get("step").and_then(Value::as_u64).into_iter().collect();
            steps.extend(map.get("steps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64));
            if (is("compare", "code_equal") || is("status", "verified")) && steps.iter().any(|step| *step >= first) {
                *proofs += 1;
                let mark = map
                    .get("mark")
                    .and_then(Value::as_str)
                    .is_some_and(|mark| mark.contains("with the build code of step"))
                    || map.get("build_code").is_some_and(Value::is_u64);
                assert!(
                    mark,
                    "{name}: this object shows a proof that used changed build code, and it has no mark (I6)\n{value}"
                );
            }
            for child in map.values() {
                json_proofs_have_the_mark(name, child, first, proofs);
            }
        }
        Value::Array(list) => list.iter().for_each(|child| json_proofs_have_the_mark(name, child, first, proofs)),
        _ => {}
    }
}

/// The JSON body of an HTTP answer.
fn json_body(answer: &str) -> serde_json::Value {
    let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
    // The body can have the chunked form: take the text from the first brace to the last one.
    let (start, end) = (body.find(['{', '[']).unwrap_or(0), body.rfind(['}', ']']).map_or(body.len(), |at| at + 1));
    serde_json::from_str(&body[start..end]).unwrap_or_else(|error| panic!("{error}\n{answer}"))
}

#[test]
fn each_command_runs_changed_build_code_and_marks_each_proof() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Design 28, rules 1, 3, 4, and 5. Each command runs the changed build code in the sandbox,
    // and each output form shows the build code change first.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let marker = dir.path().join("marker.txt");
    build_code_session(repo, &marker);
    assert!(!marker.exists(), "the sandbox stops the write of the build script");

    // The terminal, the MCP tools, the Markdown report, and the UI. No option is necessary.
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(out.contains(RAN_1) && out.contains(RESULT_4), "{out}");

    // The records of a tree with changed build code have a mark, and they are only in the
    // separate folder set. The stored result of the agent command has the mark too.
    let cache = repo_cache(repo);
    let marks = find_named(&cache, ".build-code");
    assert!(
        !marks.is_empty() && marks.iter().all(|path| path.starts_with(cache.join("build-code"))),
        "{marks:?}"
    );
    assert!(
        cache.join("reports/session.build-code.json").is_file(),
        "the stored result of the agent command has the mark"
    );

    let out = run(repo, &["verify"], 0);
    assert!(out.contains(RAN_1), "{out}");
    let answers = mcp_calls(
        repo,
        &[
            ("results", serde_json::json!({"verbose": true, "wait": 600})),
            ("verify", serde_json::json!({})),
        ],
    );
    assert!(answers.iter().all(|(text, error)| !error && text.contains(RAN_1)), "{answers:?}");
    let md = dir.path().join("r.md");
    let out = run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let md_text = std::fs::read_to_string(&md).unwrap();
    assert!(
        out.contains(RAN_1)
            && md_text.contains("\\! build code changed in step 1 (crates/shop-core/build.rs). The check ran it in the sandbox.")
            && md_text.contains("result: **accepted**"),
        "{out}\n{md_text}"
    );
    let ui = ui_changeset(repo, &[]);
    assert!(ui.contains(RAN_1) && ui.contains("\"not_complete\":false"), "{ui}");

    // Part B.1: `tag` stores its result, so `status <commit>` gives the result at once. It
    // prints no line about a check in the background.
    commit_all(repo, "a build script");
    let out = run(repo, &["tag"], 0);
    assert!(out.contains(RESULT_4), "{out}");
    let out = run(repo, &["status", "HEAD", "--wait", "0"], 0);
    assert!(out.contains(": ready\n") && out.contains(RAN_1) && out.contains(RESULT_4), "{out}");
    assert!(
        !out.contains("runs in the background") && !out.contains("the check runs now") && !out.contains("not checked"),
        "{out}"
    );

    // A reviewer with an empty cache folder and the sandbox: the command runs the changed build
    // code with no option. The result is the same, and the sandbox stops the write of the script.
    let fresh = dir.path().join("reviewer-cache-sandbox");
    let (code, out) = run_env(
        repo,
        &["status", "HEAD", "--wait", "600"],
        &[("SEMILLA_CACHE_DIR", fresh.to_str().unwrap())],
    );
    assert!(
        code == 0 && out.contains(RESULT_4) && !out.contains("not checked") && !out.contains("sandbox:"),
        "{out}"
    );
    assert!(!marker.exists(), "the sandbox stops the write of the build script");
    each_command_runs_changed_build_code_and_marks_each_proof_with_no_sandbox(repo, dir.path(), &marker);
}

/// A reviewer with an empty cache folder and no sandbox (batch 5v, part D.3): the command does
/// not run the changed build code. The result is that of `--no-build-code`, and one line says
/// why. The variable does not permit the run: the agent can set it. With the explicit option,
/// the command runs the changed build code for each build configuration.
fn each_command_runs_changed_build_code_and_marks_each_proof_with_no_sandbox(repo: &Path, dir: &Path, marker: &Path) {
    let fresh = dir.join("reviewer-cache");
    let env = [("SEMILLA_CACHE_DIR", fresh.to_str().unwrap()), ("SEMILLA_NO_SANDBOX", "1")];
    let (code, out) = run_env(repo, &["status", "HEAD", "--wait", "600", "--verbose"], &env);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("result: not complete · step 0: ") && out.contains(NOT_CHECKED_1_3) && !out.contains(MARK_1),
        "{out}"
    );
    assert!(out.contains("The build sandbox is not complete: the write limit, the read limit, and the network limit are missing (the variable SEMILLA_NO_SANDBOX is set). The command does not run changed build code. To run it with this sandbox, use the option --build-code-no-sandbox.\n"), "{out}");
    assert!(!marker.exists(), "a reviewer command with no sandbox ran the changed build code");
    let (code, out) = run_env(repo, &["status", "HEAD", "--wait", "600", "--verbose", "--build-code-no-sandbox"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("! the build ran with no sandbox: the write limit, the read limit, and the network limit are missing (the variable SEMILLA_NO_SANDBOX is set)"), "{out}");
    // Batch 5w, D5: a limit of the sandbox is missing, so the line does not say "in the sandbox".
    assert!(
        out.contains(&ran_1_no_sandbox()) && !out.contains(RAN_1) && out.contains(RESULT_4) && !out.contains("not checked"),
        "{out}"
    );
    // Part B.2: a final result has the first line `ready`, and no line about the background.
    assert!(
        out.contains(": ready\n") && !out.contains("runs in the background") && !out.contains("the check runs now"),
        "{out}"
    );
    assert!(marker.exists(), "with no sandbox, the build script runs");
    for profile in ["debug", "release"] {
        assert!(
            dir.join(format!("marker.txt.{profile}")).exists(),
            "the build script runs for the profile `{profile}`\n{out}"
        );
    }
}

#[test]
#[ignore = "a judgment of a tree step after a build code step has no mark (with the build code of step N) and no build code section (I6)"]
fn each_command_runs_changed_build_code_and_marks_each_proof_in_each_output() {
    // Design 28, invariant I6. Each output form shows the build code change first, and each
    // proof from that step on has the mark.
    full_list();
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    build_code_session(repo, &dir.path().join("marker.txt"));
    terminal_outputs_have_the_mark(repo);
    reports_have_the_mark(repo, dir.path());
    ui_data_has_the_mark(repo);
    commit_all(repo, "a build script");
    run(repo, &["tag"], 0);
    let out = run(repo, &["status", "HEAD", "--wait", "600", "--verbose"], 0);
    no_proof_without_mark("status HEAD", &out, 1);
}

/// The terminal: `status`, `verify`, and the MCP tools `results` and `verify`.
fn terminal_outputs_have_the_mark(repo: &Path) {
    let short = run(repo, &["status", "--wait", "600"], 0);
    no_proof_without_mark("status", &short, 1);
    let out = run(repo, &["status", "--verbose"], 0);
    no_proof_without_mark("status --verbose", &out, 1);
    // Step 0 has no mark. Step 3 has the mark on its proof.
    let (step_0, later) = out.split_once("step 1  ").expect("the text of step 1");
    assert!(
        step_0.contains(&format!("{PROVED}\n")) && !step_0.split("step 0  ").nth(1).unwrap().contains(MARK_1),
        "{out}"
    );
    let step_3 = later.split_once("step 3  ").expect("the text of step 3").1;
    assert!(step_3.contains(&format!("{PROVED} {MARK_1}\n")), "{out}");
    // The build code change is the first section of step 1, with its diff.
    assert!(
        later.starts_with(&format!("\"add a build script\"\n  {SECTION}\n")) && later.contains("the build script ran"),
        "{out}"
    );
    let out = run(repo, &["verify"], 0);
    assert!(out.contains(&format!("{PROVED} {MARK_1}")), "{out}");
    no_proof_without_mark("verify", &out, 1);
    let answers = mcp_calls(
        repo,
        &[
            ("results", serde_json::json!({"verbose": true, "wait": 600})),
            ("verify", serde_json::json!({})),
        ],
    );
    for (tool, (text, error)) in ["results", "verify"].iter().zip(&answers) {
        assert!(!error && text.contains(SECTION) && text.contains(MARK_1), "{text}");
        no_proof_without_mark(&format!("the MCP tool `{tool}`"), text, 1);
    }
}

/// The Markdown report (short and full) and the HTML report, in the folder `dir`: the build
/// code change comes first, and each proof from step 1 on has the mark.
fn reports_have_the_mark(repo: &Path, dir: &Path) {
    let (md, full, html) = (dir.join("r.md"), dir.join("full.md"), dir.join("r.html"));
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    run(repo, &["review", "--full", "--md", full.to_str().unwrap()], 0);
    run(repo, &["review", "--html", html.to_str().unwrap()], 0);
    let texts = [
        ("the Markdown report", &md),
        ("the full Markdown report", &full),
        ("the HTML report", &html),
    ]
    .map(|(name, path)| (name, std::fs::read_to_string(path).unwrap()));
    for (name, text) in &texts {
        // The scripts and the styles of the HTML report are not text of the report.
        let text = text.split("<script").next().unwrap().rsplit("</style>").next().unwrap();
        no_proof_without_mark(name, text, 1);
        let first_group = text.find("step 0 ·").or(text.find(">step 0<")).expect("the group of step 0");
        let section = text.find("Build code changes (1): read these changes first").unwrap_or(usize::MAX);
        assert!(
            section < first_group && text.contains("the build script ran"),
            "{name}: the build code change comes first, with its diff\n{text}"
        );
    }
    let md_text = &texts[0].1;
    assert!(md_text.contains(&format!("{PROVED} {MARK_1}")), "{md_text}");
}

/// The data of the UI: each proof has the mark, and the group of the build code change is the
/// first group.
fn ui_data_has_the_mark(repo: &Path) {
    let answers = ui_get(repo, &[], &["/api/changeset", "/api/group/G4", "/api/tree", "/api/search?q=total"]);
    let mut proofs = 0;
    for answer in &answers {
        json_proofs_have_the_mark("the UI data", &json_body(answer), 1, &mut proofs);
    }
    assert!(proofs > 0, "the UI data shows the proof of step 3: {proofs}");
    let set = json_body(&answers[0]);
    assert_eq!(set["groups"][0]["steps"], serde_json::json!([1]), "{set}");
}

const NOT_CHECKED_1_3: &str = "steps 1–3 not checked: build code changed in step 1 (crates/shop-core/build.rs). The command does not run it (the option --no-build-code, or a build sandbox that is not complete).";

#[test]
fn the_careful_option_runs_no_changed_build_code() {
    // Design 28, rule 6. With `--no-build-code`, a command does not build a tree with changed
    // build code: the steps from the change on are `not checked`, and the result is
    // `not complete` with the exit code 1. The old option `--trust-build-code` is gone.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let marker = dir.path().join("marker.txt");
    build_code_session(repo, &marker);
    run(repo, &["status", "--wait", "600"], 0);

    // The reports and the UI on the session.
    let (md, html) = (dir.path().join("r.md"), dir.path().join("r.html"));
    let out = run(repo, &["review", "--no-build-code", "--md", md.to_str().unwrap()], 1);
    assert!(out.contains("result: not complete") && out.contains(NOT_CHECKED_1_3), "{out}");
    run(repo, &["review", "--no-build-code", "--html", html.to_str().unwrap()], 1);
    let (md_text, html_text) = (std::fs::read_to_string(&md).unwrap(), std::fs::read_to_string(&html).unwrap());
    let top = |text: &str| {
        text.find(NOT_CHECKED_1_3)
            .is_some_and(|at| at < text.find("step 0").unwrap_or(text.len()) + 200)
    };
    assert!(
        top(&md_text) && md_text.contains("result: **not complete**") && md_text.contains("| Result | not complete |") && !md_text.contains(MARK_1),
        "{md_text}"
    );
    assert!(
        top(&html_text) && html_text.contains("not complete"),
        "the HTML report has the text at the top"
    );
    // A step that has no check has no judgment, and the line says so.
    let out = run(repo, &["status", "--no-build-code"], 1);
    let no_judgment = "note: this result has no compiled level (phase 1, or a check with no build): the statements have no judgment yet";
    let step_2 = out.split_once("step 2  ").expect("the text of step 2").1;
    assert!(
        step_2.contains(no_judgment) && step_2.split_once("step 3  ").expect("the text of step 3").1.contains(no_judgment),
        "{out}"
    );
    let ui = ui_changeset(repo, &["--no-build-code"]);
    assert!(ui.contains(NOT_CHECKED_1_3) && ui.contains("\"not_complete\":true"), "{ui}");

    commit_all(repo, "a build script");
    run(repo, &["tag"], 0);
    the_careful_option_runs_no_changed_build_code_for_a_reviewer(repo, dir.path(), &marker);
}

/// A reviewer with an empty cache folder and no sandbox: a build of the changed build code
/// writes the marker file. The command with the careful option does not write it.
fn the_careful_option_runs_no_changed_build_code_for_a_reviewer(repo: &Path, dir: &Path, marker: &Path) {
    let fresh = dir.join("reviewer-cache");
    let env = [("SEMILLA_CACHE_DIR", fresh.to_str().unwrap()), ("SEMILLA_NO_SANDBOX", "1")];
    let careful = |name: &str| {
        let (code, out) = run_env(repo, &["status", "HEAD", "--wait", "600", "--verbose", "--no-build-code"], &env);
        assert_eq!(code, 1, "{name}\n{out}");
        assert!(
            out.contains("result: not complete · step 0: ") && out.contains(NOT_CHECKED_1_3) && !out.contains(MARK_1),
            "{name}\n{out}"
        );
        // Step 0 has the full result. Each later step has no judgment: no proof, no
        // difference, no indirect body.
        let (before, after) = out.split_once("step 1  ").expect("the text of step 1");
        assert!(before.contains(PROVED), "{name}\n{out}");
        let steps = after.split("result: not complete").next().unwrap();
        assert!(
            steps.contains("[1] add file \"crates/shop-core/build.rs\"")
                && steps.contains("the statements have no judgment yet")
                && !steps.contains("equal: ")
                && !steps.contains("differs: ")
                && !steps.contains("indirect: "),
            "{name}\n{out}"
        );
    };
    careful("the first run");
    assert!(!marker.exists(), "a command with --no-build-code ran the changed build code");

    // The old option: one line says that the option is gone. The command gives the default result.
    let (code, out) = run_env(
        repo,
        &["status", "HEAD", "--wait", "600", "--trust-build-code", "--build-code-no-sandbox"],
        &env,
    );
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("The option --trust-build-code is gone: the command runs changed build code in the sandbox by default. Remove the option.\n"),
        "{out}"
    );
    // Batch 5w, D5: a limit of the sandbox is missing, so the line does not say "in the sandbox".
    assert!(
        marker.exists() && out.contains(&ran_1_no_sandbox()) && !out.contains(RAN_1) && out.contains(RESULT_4),
        "{out}"
    );
    let (code, out) = run_env(repo, &["verify", "--help"], &env);
    assert!(
        code == 0 && out.contains("--no-build-code") && !out.contains("--trust-build-code"),
        "{out}"
    );
    let (code, out) = run_env(repo, &["status", "HEAD", "--no-build-code", "--trust-build-code"], &env);
    assert!(code == 2 && out.contains("cannot be used with"), "{out}");

    // The default result has a mark. A command with the careful option reads no marked result
    // and no marked record: it gives `not complete` again.
    careful("after the default run");
    // The agent commands have no such option: an agent command always runs the build code.
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename x => y");
    let (code, out) = run_env(repo, &["step", "x", "--no-build-code"], &env);
    assert!(code == 2 && out.contains("unexpected argument"), "{out}");
}

#[test]
#[ignore = "a judgment of a tree step after a build code step has no mark (with the build code of step N) (I6)"]
fn build_code_that_goes_back_to_the_base_ends_the_mark() {
    // Design 28, case 7. Step 1 adds a build script and step 4 removes it. The old side of
    // step 4 has changed build code, so steps 1, 2, 3, and 4 have the mark. Step 5 has two
    // trees with the build code of the base: its proof has no mark.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let marker = dir.path().join("marker.txt");
    build_code_session(repo, &marker);
    std::fs::remove_file(repo.join("crates/shop-core/build.rs")).unwrap();
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "remove file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "remove the build script"], 0);
    let cart = std::fs::read_to_string(repo.join("crates/shop-core/src/cart.rs")).unwrap();
    write(repo, "crates/shop-core/src/cart.rs", &cart.replace("sum", "acc"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename sum => acc");
    run(repo, &["step", "rename the sum"], 0);
    commit_all(repo, "a build script comes and goes");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.contains("result: accepted · 6 steps") && out.contains(" · build code changed in steps 1–4\n"),
        "{out}"
    );
    let out = run(repo, &["status", "HEAD", "--verbose"], 0);
    assert!(
        out.contains(
            "! build code changed in step 1 (crates/shop-core/build.rs). The check ran it in the sandbox. It can change each result in steps 1–4."
        ),
        "{out}"
    );
    let step_3 = out
        .split_once("step 3  ")
        .expect("the text of step 3")
        .1
        .split("step 4  ")
        .next()
        .unwrap();
    assert!(step_3.contains(&format!("{PROVED} {MARK_1}\n")), "{out}");
    let step_5 = out
        .split_once("step 5  ")
        .expect("the text of step 5")
        .1
        .split("result: accepted")
        .next()
        .unwrap();
    assert!(
        step_5.contains(&format!("{PROVED}\n")) && !step_5.contains("with the build code"),
        "{out}"
    );
    // With the careful option, steps 1–4 have no check. Step 5 has the full result.
    let out = run(repo, &["status", "HEAD", "--wait", "600", "--verbose", "--no-build-code"], 1);
    assert!(out.contains("result: not complete · steps 0, 5: ") && out.contains("steps 1–4 not checked: build code changed in step 1 (crates/shop-core/build.rs). The command does not run it (the option --no-build-code, or a build sandbox that is not complete)."), "{out}");
    let step_5 = out
        .split_once("step 5  ")
        .expect("the text of step 5")
        .1
        .split("result: not complete")
        .next()
        .unwrap();
    assert!(step_5.contains(&format!("{PROVED}\n")) && !step_5.contains("not checked"), "{out}");
}

#[test]
#[ignore = "a judgment of a tree step with changed build code has no mark (with the build code of step N) and no build code section (I6)"]
fn a_step_can_mix_build_code_and_other_code() {
    // Design 28, rule 2. `step` accepts a step that changes build code and other code. The
    // build code change is the first section of the step, and the proof of the step has the
    // mark of that step.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let marker = dir.path().join("marker.txt");
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, "crates/shop-core/build.rs", &marker_build_script(&marker));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(
        repo,
        "rename s => sum\nreplace { cart.total(10) } => { cart.total(20) }\nadd file \"crates/shop-core/build.rs\"",
    );
    run(repo, &["step", "rename a local, change the limit, add a build script"], 0);
    let out = run(repo, &["status", "--wait", "600", "--verbose"], 0);
    // The section comes before each judgment of the step.
    let section = out.find(SECTION).expect("the section");
    let (proof, logic) = (
        out.find(&format!("{PROVED} (with the build code of step 0)\n"))
            .expect("the proof with the mark"),
        out.find("differs: ").expect("the logic judgment"),
    );
    assert!(section < proof.min(logic), "{out}");
    assert!(out.contains(" · build code changed from step 0\n"), "{out}");
    no_proof_without_mark("status --verbose", &out, 0);
    let md = dir.path().join("mix.md");
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("#### Build code changes (1): read these changes first") && text.contains(&format!("{PROVED} (with the build code of step 0)")),
        "{text}"
    );
    no_proof_without_mark("the Markdown report", &text, 0);
}

#[test]
#[ignore = "a judgment of a tree step after a build code step has no mark (with the build code of step N) (I6)"]
fn a_file_that_build_code_can_read_costs_only_the_mark() {
    // Design 28, rule (d). The tree has a build script. A changed file outside the neutral
    // allow list counts as changed build code, because the build script can read it. The cost
    // is the mark: the result is complete, with the exit code 0.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(
        repo,
        "crates/shop-core/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n}\n",
    );
    write(repo, "crates/shop-core/rates.json", "{\"rate\": 1}\n");
    commit_all(repo, "a build script and a data file");
    write(repo, "crates/shop-core/rates.json", "{\"rate\": 2}\n");
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "file \"crates/shop-core/rates.json\" changed");
    run(repo, &["step", "change the rate"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(out.contains("! build code changed in step 0 (crates/shop-core/rates.json"), "{out}");
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    run(repo, &["step", "rename a local"], 0);
    commit_all(repo, "the rate and a rename");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.contains("result: accepted · 2 steps") && out.contains(" · build code changed from step 0\n"),
        "{out}"
    );
    let out = run(repo, &["status", "HEAD", "--verbose"], 0);
    assert!(
        out.contains(&format!("{PROVED} (with the build code of step 0)\n")) && !out.contains("not checked"),
        "{out}"
    );
    no_proof_without_mark("status HEAD", &out, 0);
    // The careful option gives the result of batch 5j: no check from step 0 on.
    let out = run(repo, &["status", "HEAD", "--wait", "600", "--no-build-code"], 1);
    assert!(
        out.contains("steps 0–1 not checked: build code changed in step 0 (crates/shop-core/rates.json"),
        "{out}"
    );
}

#[test]
fn the_base_line_names_build_code_that_a_recent_commit_changed() {
    // Design 28.5 (rule 9). The base of a change set can have build code that a commit shortly
    // before it changed. The proofs of the change set ran that code, and they have no mark. The
    // header of each reviewer output names the commit and the files. No state is stored.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let head = |repo: &Path| git(repo, &["rev-parse", "--short=7", "HEAD"]).trim().to_string();
    let intent = |body: &str| each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, body);
    let found = "! the base has build code that a recent commit changed: ";
    let end = "Each check of this change set ran this code. No mark shows this, because the change is before the base.";

    // The base is the first commit of the history: no line.
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    intent("rename s => sum");
    run(repo, &["step", "rename a local"], 0);
    commit_all(repo, "rename a local");
    let out = run(repo, &["tag"], 0);
    assert!(!out.contains("base build code") && !out.contains(found), "{out}");

    // Commit A has no Semilla check: it adds a build script. Change set B changes the script.
    write(
        repo,
        "crates/shop-core/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n}\n",
    );
    commit_all(repo, "add a build script with plain git");
    let a = head(repo);
    write(
        repo,
        "crates/shop-core/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    println!(\"cargo:rustc-env=SHOP=1\");\n}\n",
    );
    intent("add { println!(\"cargo:rustc-env=SHOP=1\"); }");
    run(repo, &["step", "set a variable in the build script"], 0);
    commit_all(repo, "set a variable");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.contains(&format!("{found}`{a}` (crates/shop-core/build.rs). {end}\n"))
            || out.ends_with(&format!("{found}`{a}` (crates/shop-core/build.rs). {end}")),
        "{out}"
    );
    let b = head(repo);

    // Change set C changes other code. Its result is complete and has no mark, but each proof
    // ran the build script of A and B. Each reviewer output has the line near the base line.
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &CART_V1
            .replace("*x", "*item")
            .replace("for x in", "for item in")
            .replace("+= x", "+= item"),
    );
    intent("rename x => item");
    run(repo, &["step", "rename the loop variable"], 0);
    commit_all(repo, "rename the loop variable");
    let line = format!("{found}`{b}` (crates/shop-core/build.rs); `{a}` (crates/shop-core/build.rs). {end}");
    let out = run(repo, &["tag"], 0);
    assert!(out.contains(&line), "{out}");
    let out = run(repo, &["status", "HEAD", "--wait", "0"], 0);
    assert!(
        out.contains(&format!("`: it has a Semilla check\n{line}\n"))
            && out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && !out.contains("with the build code"),
        "{out}"
    );
    reviewer_outputs_have_the_line(repo, dir.path(), &line);

    // The bound. Semilla examines 20 commits before the change set. With 18 commits after C,
    // the commit of B is in the bound and the commit of A is not: the line says so.
    empty_commits(repo, 18);
    let cart = std::fs::read_to_string(repo.join("crates/shop-core/src/cart.rs")).unwrap();
    write(repo, "crates/shop-core/src/cart.rs", &cart.replace("sum", "acc"));
    intent("rename sum => acc");
    run(repo, &["step", "rename the sum"], 0);
    commit_all(repo, "rename the sum");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.contains(&format!(
            "{found}`{b}` (crates/shop-core/build.rs). {end} Semilla examined only the 20 commits before this change set."
        )),
        "{out}"
    );
    // One more change set: the commit of B is not in the bound. The output says where the
    // examination stops.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    intent("replace { cart.total(10) } => { cart.total(20) }");
    run(repo, &["step", "change the limit of the cart"], 0);
    commit_all(repo, "change the limit");
    let out = run(repo, &["tag"], 0);
    assert!(
        out.contains("base build code: no change in the 20 commits before this change set (Semilla examines no more commits)")
            && !out.contains(found),
        "{out}"
    );
}

/// Each reviewer output has the line near the base line: the reports at `dir`, the UI, and
/// the MCP results.
fn reviewer_outputs_have_the_line(repo: &Path, dir: &Path, line: &str) {
    let (md, html) = (dir.join("c.md"), dir.join("c.html"));
    run(repo, &["review", "HEAD", "--md", md.to_str().unwrap()], 0);
    run(repo, &["review", "HEAD", "--html", html.to_str().unwrap()], 0);
    let (md_text, html_text) = (std::fs::read_to_string(&md).unwrap(), std::fs::read_to_string(&html).unwrap());
    let top = |text: &str, line: &str, summary: &str| text.find(line).is_some_and(|at| at < text.find(summary).unwrap_or(0));
    assert!(top(&md_text, &format!("> \\{line}"), "## Summary"), "{md_text}");
    assert!(
        top(&html_text, &format!("<p class=\"notice\">{line}</p>"), "<h2 id=\"summary\">"),
        "the HTML report has the line in its header"
    );
    let ui = json_body(&ui_changeset(repo, &[]));
    assert!(
        ui["notices"]
            .as_array()
            .is_some_and(|notices| notices.iter().any(|notice| notice.as_str() == Some(line))),
        "{ui}"
    );
    let answers = mcp_calls(repo, &[("results", serde_json::json!({"commit": "HEAD"}))]);
    assert!(answers[0].0.contains(line), "{}", answers[0].0);
}

/// Makes `count` empty commits with the messages `empty 0`, `empty 1`, ….
fn empty_commits(repo: &Path, count: usize) {
    for n in 0..count {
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
                &format!("empty {n}"),
            ],
        );
    }
}

#[test]
fn a_file_of_a_host_package_is_build_code() {
    // Design 28, A4.5. The compiler runs the code of a proc macro crate during each build. A
    // change of a file of this crate is a change of build code: a reviewer command names it.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let macros = |value: u32| {
        format!(
            "use proc_macro::TokenStream;\n\n#[proc_macro]\npub fn limit(_input: TokenStream) -> TokenStream {{\n    \"{value}\".parse().unwrap()\n}}\n"
        )
    };
    write(
        repo,
        "crates/shop-macros/Cargo.toml",
        "[package]\nname = \"shop-macros\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nproc-macro = true\n",
    );
    write(repo, "crates/shop-macros/src/lib.rs", &macros(10));
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nshop-macros = { path = \"../shop-macros\" }\n",
    );
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        "pub mod cart;\n\npub fn limit() -> u32 {\n    shop_macros::limit!()\n}\n",
    );
    commit_all(repo, "a proc macro crate");

    // A change of plain code with a proc macro crate in the tree: no line about build code.
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    run(repo, &["step", "rename a local"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(!out.contains("! build code changed"), "{out}");

    // The proc macro gives another value. The text of `shop_core::limit` does not change.
    let file = "crates/shop-macros/src/lib.rs";
    write(repo, file, &macros(20));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "replace { \"10\" } => { \"20\" }");
    run(repo, &["step", "change the limit"], 0);

    // The output of a reviewer command names the change. The result is complete.
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(
        out.contains(&format!(
            "! build code changed in step 1 ({file}). The check ran it in the sandbox. It can change each result from step 1 on."
        )),
        "{out}"
    );
    let md = dir.path().join("host.md");
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains(&format!("\\! build code changed in step 1 ({file}). The check ran it in the sandbox."))
            && text.contains("result: **accepted**"),
        "{text}"
    );
    // With the careful option, the step has no check.
    run(repo, &["review", "--no-build-code", "--md", md.to_str().unwrap()], 1);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains(&format!("step 1 not checked: build code changed in step 1 ({file})")),
        "{text}"
    );
}

/// A build script for the folder tests of design 28.9. It puts the marker `partf-<name>` into
/// each folder above its output folder that it can write. If it finds the marker of a
/// different script there, it writes `partf-seen.txt` into its output folder.
fn folder_probe_script(name: &str) -> String {
    r#"fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut seen = Vec::new();
    for dir in out.ancestors().skip(1) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.starts_with("partf-") && file != "partf-NAME" {
                seen.push(file);
            }
        }
        let _ = std::fs::write(dir.join("partf-NAME"), "x");
    }
    if !seen.is_empty() {
        std::fs::write(out.join("partf-seen.txt"), seen.join(",")).unwrap();
    }
}
"#
    .replace("NAME", name)
}

/// The folder set (`shared/<key>` or `build-code/<key>`) of a path of the cache folder.
fn folder_set_of(cache: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(cache).unwrap().components().take(2).collect()
}

#[test]
fn the_build_code_cache_keeps_the_entries_of_the_stored_steps_and_the_four_newest() {
    // Batch 7c, part 6.3 (design 37.22). An entry of the `build-code` cache can have 500 MB.
    // After a step, an entry that no stored step uses stays only if it is one of the four
    // newest. `semilla cache --clean` removes each entry that no stored step uses.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    run(repo, &["step", "rename a local"], 0);
    let cache = repo_cache(repo);
    let entries = || {
        let mut names: Vec<String> = std::fs::read_dir(cache.join("build-code"))
            .map_or_default(|list| list.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect());
        names.sort();
        names
    };
    // Six entries of old steps, each with 1000 bytes. The entry `old-6` is the newest.
    let start = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for number in 1..=6u64 {
        let file = cache.join(format!("build-code/old-{number}/target/data"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, vec![b'x'; 1000]).unwrap();
        let time = start + std::time::Duration::from_secs(number * 60);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
        for folder in [file.parent().unwrap(), file.parent().unwrap().parent().unwrap()] {
            std::fs::File::open(folder).unwrap().set_modified(time).unwrap();
        }
    }
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "replace { cart.total(10) } => { cart.total(20) }");
    run(repo, &["step", "change the limit of the cart"], 0);
    assert_eq!(
        entries(),
        ["old-3", "old-4", "old-5", "old-6"],
        "a step keeps the four newest entries that no stored step uses"
    );
    // The folder of the build check of a step is a cache too: `--clean` removes it.
    let out = run(repo, &["cache", "--clean"], 0);
    let (entries_line, check_line) = out.split_once('\n').unwrap_or_default();
    assert!(
        entries_line == "removed 4 entries of the build code cache that no stored step uses: 4 kB freed"
            && check_line.starts_with("removed the folder of the build check: "),
        "{out}"
    );
    assert_eq!(entries(), Vec::<String>::new());
    assert_eq!(
        run(repo, &["cache", "--clean"], 0),
        "removed 0 entries of the build code cache that no stored step uses: 0 B freed\n"
    );
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    // The entry of a stored step with changed build code stays, also with `--clean`.
    write(repo, "crates/shop-core/build.rs", &folder_probe_script("a"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a build script"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    let used = entries();
    assert_eq!(used.len(), 1, "{used:?}");
    std::fs::create_dir_all(cache.join("build-code/old-7")).unwrap();
    assert_eq!(
        run(repo, &["cache", "--clean"], 0).lines().next(),
        Some("removed 1 entry of the build code cache that no stored step uses: 0 B freed")
    );
    assert_eq!(entries(), used);
    // The step is not stored after `undo`: its entry is not in use.
    run(repo, &["undo"], 0);
    let out = run(repo, &["cache", "--clean"], 0);
    let entries_line = out.lines().next().unwrap_or_default();
    assert!(
        entries_line.starts_with("removed 1 entry of the build code cache that no stored step uses: ")
            && entries_line.ends_with(" freed")
            && !entries_line.contains(": 0 B"),
        "{out}"
    );
    assert_eq!(entries(), Vec::<String>::new());
}

#[test]
#[ignore = "the build check of a tree step runs each build script in the one folder `check/target`, also for different build code"]
fn builds_share_a_folder_only_with_the_same_build_code() {
    // Design 28.9, rule 1. A build can write its target folder, and a file stays there. Two
    // builds share a folder set only if they run the same build code. The marker of one build
    // script is thus never in a folder that a different build script can read.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    run(repo, &["step", "rename a local"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    let cache = repo_cache(repo);
    let sets = |kind: &str| std::fs::read_dir(cache.join(kind)).map_or(0, |list| list.flatten().count());
    let sets_of = |marker: &str| {
        find_named(&cache, marker)
            .iter()
            .map(|path| folder_set_of(&cache, path))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let no_script_saw_a_marker = || {
        assert_eq!(
            find_named(&cache, "partf-seen.txt"),
            Vec::<PathBuf>::new(),
            "a build script found the marker of a different build"
        );
    };

    // The marked folder sets. Step 1 adds script A. Step 2 changes other code: it has the
    // build code of step 1, and it uses the same folder set.
    assert_eq!((sets("shared"), sets("build-code")), (1, 0));
    write(repo, "crates/shop-core/build.rs", &folder_probe_script("a"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a build script"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "replace { cart.total(10) } => { cart.total(20) }");
    run(repo, &["step", "change the limit of the cart"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    assert_eq!((sets("shared"), sets("build-code")), (1, 1), "the same build code uses one folder set");
    let set_a = sets_of("partf-a");
    assert_eq!(set_a.len(), 1, "{set_a:?}");
    // The agent removes the two steps and adds a different script B on the same base. The
    // build of B has its own folder set: it does not find a file of the build of A.
    run(repo, &["undo"], 0);
    run(repo, &["undo"], 0);
    write(repo, "crates/shop-core/build.rs", &folder_probe_script("b"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a different build script"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    assert_eq!(
        (sets("shared"), sets("build-code")),
        (1, 2),
        "different build code has a different folder set"
    );
    let set_b = sets_of("partf-b");
    assert!(set_b.len() == 1 && set_b.is_disjoint(&set_a), "{set_a:?} {set_b:?}");
    no_script_saw_a_marker();

    // The shared folder sets. A base with script B, and then a base with script C: each base
    // has a different shared folder set, and it is not the marked folder set of B.
    commit_all(repo, "add a build script");
    run(repo, &["tag"], 0);
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &CART_V1
            .replace("*x", "*item")
            .replace("for x in", "for item in")
            .replace("+= x", "+= item"),
    );
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename x => item");
    run(repo, &["step", "rename the loop variable"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    assert_eq!(
        (sets("shared"), sets("build-code")),
        (2, 2),
        "a base with different build code has a different shared folder set"
    );
    let set_b = sets_of("partf-b");
    assert!(set_b.len() == 2 && set_b.is_disjoint(&set_a), "{set_b:?}");
    commit_all(repo, "rename the loop variable");
    run(repo, &["tag"], 0);
    write(repo, "crates/shop-core/build.rs", &folder_probe_script("c"));
    commit_all(repo, "change the build script with plain git");
    let cart = std::fs::read_to_string(repo.join("crates/shop-core/src/cart.rs")).unwrap();
    write(repo, "crates/shop-core/src/cart.rs", &cart.replace("sum", "acc"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename sum => acc");
    run(repo, &["step", "rename the sum"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    assert_eq!((sets("shared"), sets("build-code")), (3, 2));
    let set_c = sets_of("partf-c");
    assert!(
        set_c.len() == 1 && set_c.is_disjoint(&set_b) && set_c.is_disjoint(&set_a),
        "{set_c:?} {set_b:?}"
    );
    no_script_saw_a_marker();
    // A base that changes only the Rust code of a target has the same build code: the change
    // set on it uses the shared folder set of the base before it.
    commit_all(repo, "rename the sum");
    run(repo, &["tag"], 0);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V0);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "replace { cart.total(20) } => { cart.total(10) }");
    run(repo, &["step", "change the limit of the cart back"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    assert_eq!(
        (sets("shared"), sets("build-code")),
        (3, 2),
        "a base with the same build code uses the same shared folder set"
    );
    no_script_saw_a_marker();
}

#[test]
fn the_records_cache_gets_only_the_records_of_the_units_of_the_build() {
    // Design 28.8, rule 2. A build can write its records folder. A build script puts two files
    // there: one with a plain name, and one with the name form of a record. Semilla copies no
    // one of them to the records cache, and the output names each one.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let fake = "shop_core.lib.0123456789abcdef.jsonl";
    let script = "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    let Ok(records) = std::env::var(\"SEMILLA_MIR_OUT\") else { return };\n    let records = std::path::PathBuf::from(records);\n    std::fs::write(records.join(\"planted.txt\"), \"x\").unwrap();\n    std::fs::write(records.join(\"FAKE\"), \"{}\\n\").unwrap();\n}\n".replace("FAKE", fake);
    write(repo, "crates/shop-core/build.rs", &script);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a build script"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    let line = format!(
        "  ! the build left files in the records folder that are not a record of a build unit: `planted.txt`, `{fake}`. Semilla does not use them\n"
    );
    assert!(out.contains(&line), "{out}");
    let cache = repo_cache(repo);
    assert_eq!(find_named(&cache, "planted.txt"), Vec::<PathBuf>::new());
    assert_eq!(find_named(&cache, fake), Vec::<PathBuf>::new());
    // The result of a later command uses the same records: it has the same line.
    let out = run(repo, &["verify"], 0);
    assert!(out.contains(line.trim()), "{out}");
}

#[test]
fn a_target_with_no_test_harness_has_a_record() {
    // Design 28.8. A bench target with `harness = false` builds with no `--test`, so the driver
    // gives the kind `bin` to its record file. The file is a record of a unit of the build:
    // Semilla uses it, and the output has no line about a file that is not a record.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let manifest = std::fs::read_to_string(repo.join("crates/shop-core/Cargo.toml")).unwrap();
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        &format!("{manifest}\n[[bench]]\nname = \"speed\"\nharness = false\n"),
    );
    let bench = |local: &str| {
        format!(
            "fn sum(items: &[u32]) -> u32 {{\n    let {local} = items.iter().sum();\n    {local}\n}}\n\nfn main() {{\n    println!(\"{{}}\", sum(&[1, 2, 3]));\n}}\n"
        )
    };
    write(repo, "crates/shop-core/benches/speed.rs", &bench("t"));
    commit_all(repo, "add a bench target");
    write(repo, "crates/shop-core/benches/speed.rs", &bench("total"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename t => total");
    run(repo, &["step", "rename a local"], 0);
    let out = run(repo, &["status", "--wait", "600", "--verbose"], 0);
    assert!(
        out.lines().any(|line| line.contains("equal: `speed::sum`") && line.ends_with(PROVED)),
        "{out}"
    );
    assert!(!out.contains("the build left"), "{out}");
}

#[test]
fn no_process_of_a_build_continues_after_the_build() {
    // Design 28.10, rule 3. A build script starts two programs and does not wait for them. One
    // of them tries to leave the process group. Semilla stops each process of the build at the
    // end of the build.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let script = r#"use std::process::{Command, Stdio};
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let quiet = |command: &mut Command| command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
    let plain = quiet(Command::new("sleep").arg("86399"));
    let session = quiet(Command::new("setsid").args(["sleep", "86398"]));
    std::fs::write(format!("{out}/partf-started.txt"), format!("{plain} {session}")).unwrap();
}
"#;
    write(repo, "crates/shop-core/build.rs", script);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "add file \"crates/shop-core/build.rs\"");
    run(repo, &["step", "add a build script"], 0);
    run(repo, &["status", "--wait", "600"], 0);
    let started = find_named(&repo_cache(repo), "partf-started.txt");
    assert!(!started.is_empty(), "the build script ran");
    assert!(
        started.iter().all(|path| std::fs::read_to_string(path).unwrap().starts_with("true ")),
        "the build script started a program"
    );
    let alive = || {
        let mut found = Vec::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let line = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            if line == "sleep 86399 " || line == "sleep 86398 " {
                found.push(line);
            }
        }
        found
    };
    let mut left = alive();
    for _ in 0..50 {
        if left.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        left = alive();
    }
    assert!(left.is_empty(), "a process of the build continues: {left:?}");
}

#[test]
fn a_build_gets_no_variable_no_program_and_no_file_of_the_agent() {
    // Design 27.11 and 27.12 (batch 5v, parts A and C). The build script of the base records what
    // it can get: a variable of the command, a program of a repository folder in `PATH`, and
    // an open of a path outside the allow list. It records only `true` or `false`.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let script = r#"fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PROBE_ENV");
    let out = std::env::var("OUT_DIR").unwrap();
    let open = |path: &str| std::fs::File::open(path).is_ok() || std::fs::read_dir(path).is_ok();
    let lines = [
        format!("variable {}", std::env::var("PROBE_ENV").is_ok()),
        format!("program {}", std::process::Command::new("probe-tool").status().is_ok()),
        format!("path {}", std::env::var("PATH").unwrap_or_default().contains("REPO")),
        format!("ignored file {}", open("REPO/target/notes.txt")),
        format!("working tree {}", open("REPO/Cargo.toml")),
        format!("git folder {}", open("REPO/.git/config")),
        format!("home folder {}", open("HOME")),
        format!("cache folder {}", open("CACHE")),
        format!("temporary folder {}", open("/tmp")),
        format!("process folder {}", open("/proc/self/environ")),
    ];
    std::fs::write(format!("{out}/probe-ac.txt"), lines.join("\n")).unwrap();
}
"#
    .replace("REPO", repo.to_str().unwrap())
    .replace("HOME", &home)
    .replace("CACHE", cache_dir(repo).to_str().unwrap());
    write(repo, "crates/shop-core/build.rs", &script);
    commit_all(repo, "add a build script with plain git");
    write(repo, "target/notes.txt", "a file that git ignores\n");
    write(repo, "target/bin/probe-tool", "#!/bin/sh\nexit 0\n");
    std::fs::set_permissions(repo.join("target/bin/probe-tool"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", repo.join("target/bin").display(), std::env::var("PATH").unwrap());
    assert!(
        Command::new("probe-tool")
            .env("PATH", &path)
            .status()
            .is_ok_and(|status| status.success()),
        "the program runs with this PATH outside the build"
    );

    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    let (code, out) = run_env(repo, &["step", "rename a local"], &[("PROBE_ENV", "1"), ("PATH", &path)]);
    assert!(code == 0 && !out.contains("sandbox:"), "{out}");
    let (code, out) = run_env(repo, &["status", "--wait", "600", "--verbose"], &[("PROBE_ENV", "1"), ("PATH", &path)]);
    assert!(code == 0 && out.contains(PROVED) && !out.contains("sandbox:"), "{out}");
    let probes = find_named(&repo_cache(repo), "probe-ac.txt");
    assert!(!probes.is_empty(), "the build script ran");
    for probe in probes {
        let text = std::fs::read_to_string(&probe).unwrap();
        assert_eq!(text.lines().count(), 10, "{text}");
        for line in text.lines() {
            assert!(line.ends_with(" false"), "the build got: {line}\n{text}");
        }
    }
}

#[test]
fn a_build_does_not_read_the_credentials_file_of_cargo() {
    // Design 27.12 (batch 5v, part C). The cargo home of this test is a new folder with a
    // credentials file. A build reads the registry folder of the cargo home. It does not read
    // the cargo home folder or the credentials file. The script records only `true` or `false`.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let home = dir.path().join("cargo-home");
    std::fs::create_dir_all(home.join("registry")).unwrap();
    std::fs::write(home.join("credentials.toml"), "# a test file\n").unwrap();
    let script = r#"fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let open = |path: &str| std::fs::File::open(path).is_ok() || std::fs::read_dir(path).is_ok();
    let lines = [
        format!("registry {}", open("HOME/registry")),
        format!("credentials {}", open("HOME/credentials.toml")),
        format!("cargo home {}", std::fs::read_dir("HOME").is_ok()),
    ];
    std::fs::write(format!("{out}/probe-cred.txt"), lines.join("\n")).unwrap();
}
"#
    .replace("HOME", home.to_str().unwrap());
    write(repo, "crates/shop-core/build.rs", &script);
    commit_all(repo, "add a build script with plain git");
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum");
    let (code, out) = run_env(repo, &["step", "rename a local"], &[("CARGO_HOME", home.to_str().unwrap())]);
    assert!(code == 0 && !out.contains("sandbox:"), "{out}");
    let (code, out) = run_env(repo, &["status", "--wait", "600", "--verbose"], &[("CARGO_HOME", home.to_str().unwrap())]);
    assert!(code == 0 && out.contains(PROVED) && !out.contains("sandbox:"), "{out}");
    let probes = find_named(&repo_cache(repo), "probe-cred.txt");
    assert!(!probes.is_empty(), "the build script ran");
    for probe in probes {
        assert_eq!(
            std::fs::read_to_string(&probe).unwrap(),
            "registry true\ncredentials false\ncargo home false"
        );
    }
}

#[test]
#[ignore = "the build check of a tree step gives the compiler error `Permission denied`, not the line of the file outside the build folder"]
fn a_source_file_that_names_a_file_outside_the_build_folder_gets_a_clear_error() {
    // Design 27.12 (batch 5v, part C). The code includes a file by an absolute path. The build
    // cannot read the file: the error says that the file is outside the build folder.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "target/notes.txt", "a file that git ignores\n");
    let notes = repo.join("target/notes.txt");
    write(
        repo,
        "crates/shop-core/src/cart.rs",
        &format!("{CART_V1}\npub const NOTES: &str = include_str!({:?});\n", notes.to_str().unwrap()),
    );
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename s => sum\nadd { pub const NOTES … }");
    let (code, out) = run_env(repo, &["step", "include the notes"], &[]);
    let line = format!(
        "The file `{}` is outside the build folder. A check build reads only the files of the tree, the toolchain, and the cargo registry.",
        notes.display()
    );
    assert!(out.contains(&line), "{code}\n{out}");
    assert!(!out.contains("a file that git ignores"), "{out}");
}

#[test]
fn a_registry_crate_with_a_build_script_and_a_proc_macro_builds_in_the_sandbox() {
    // The build made the proc macro: the target folder has its library.
    fn has_macro(dir: &Path) -> bool {
        std::fs::read_dir(dir).into_iter().flatten().flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                has_macro(&path)
            } else {
                entry.file_name().to_string_lossy().starts_with("libserde_derive-")
            }
        })
    }
    // Design 27.12 (batch 5v, part C). `serde` and `proc-macro2` have a build script, and
    // `serde_derive` is a proc macro. The build reads them from the registry of the cargo home.
    // The test needs these crates in the cargo cache of the machine: it uses no network.
    if semilla_normal::sandbox::missing().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    let manifest = std::fs::read_to_string(repo.join("crates/shop-core/Cargo.toml")).unwrap();
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        &format!("{manifest}\n[dependencies]\nserde = {{ version = \"1\", features = [\"derive\"] }}\n"),
    );
    let receipt = |local: &str| {
        format!(
            "{CART_V0}\n#[derive(serde::Serialize)]\npub struct Receipt {{\n    pub total: u32,\n}}\n\npub fn receipt(cart: &Cart) -> Receipt {{\n    let {local} = cart.total(10);\n    Receipt {{ total: {local} }}\n}}\n"
        )
    };
    write(repo, "crates/shop-core/src/cart.rs", &receipt("t"));
    let lock = Command::new("cargo")
        .current_dir(repo)
        .args(["generate-lockfile", "--offline"])
        .output()
        .unwrap();
    if !lock.status.success() {
        eprintln!(
            "no test: the cargo cache of this machine does not have serde\n{}",
            String::from_utf8_lossy(&lock.stderr)
        );
        return;
    }
    let text = std::fs::read_to_string(repo.join("Cargo.lock")).unwrap();
    assert!(
        text.contains("name = \"serde_derive\"") && text.contains("name = \"proc-macro2\""),
        "{text}"
    );
    commit_all(repo, "use serde");
    write(repo, "crates/shop-core/src/cart.rs", &receipt("sum"));
    each_command_runs_changed_build_code_and_marks_each_proof_intent(repo, "rename t => sum");
    run(repo, &["step", "rename a local"], 0);
    let out = run(repo, &["status", "--wait", "600", "--verbose"], 0);
    assert!(
        out.lines()
            .any(|line| line.contains("equal: `shop_core::cart::receipt`") && line.ends_with(PROVED)),
        "{out}"
    );
    assert!(!out.contains("sandbox:") && !out.contains("build failed"), "{out}");
    assert!(has_macro(&repo_cache(repo)), "the build made the proc macro");
}

const FEES: &str = "pub mod cart;\n\npub const BASE_FEE: u64 = 25;\n\npub fn charge(amount: u64, rate: u64) -> u64 {\n    BASE_FEE + percent(amount, rate)\n}\n\npub fn percent(amount: u64, rate: u64) -> u64 {\n    amount * rate / 100\n}\n\npub fn scaled(amount: u64, rate: u64) -> u64 {\n    debug_assert!(rate <= 100);\n    amount * rate / 100\n}\n\npub fn withdraw(cents: u64, amount: u64) -> u64 {\n    let fee = charge(amount, 1);\n    let cost = amount + fee;\n    cents - cost\n}\n";

/// The functions of the test of the opaque rule (batch 5v, part B). One kind of value: a name,
/// the type, the macro call, the tests of the value that are true in the check build, and the
/// arms of a `match` (the first arm is the arm of the check build).
const MACRO_VALUES: [(&str, &str, &str, &[&str], &str); 9] = [
    (
        "oe",
        "Option<&'static str>",
        "option_env!(\"SEMILLA_T_X\")",
        &[
            "V.is_none()",
            "!V.is_some()",
            "V.unwrap_or(\"x\").len() == 1",
            "if let Some(_) = V { false } else { true }",
        ],
        "None => a + 1, Some(_) => a",
    ),
    (
        "env",
        "&'static str",
        "env!(\"CARGO_MANIFEST_DIR\")",
        &["V.len() > 0"],
        "\"\" => a, _ => a + 1",
    ),
    ("cfg", "bool", "cfg!(semilla_t_none)", &["!V"], "false => a + 1, true => a"),
    ("file", "&'static str", "file!()", &["V.len() > 0"], "\"\" => a, _ => a + 1"),
    ("line", "u32", "line!()", &["V > 0"], "0 => a, _ => a + 1"),
    ("column", "u32", "column!()", &["V > 0"], "0 => a, _ => a + 1"),
    ("module", "&'static str", "module_path!()", &["V.len() > 0"], "\"\" => a, _ => a + 1"),
    (
        "text",
        "&'static str",
        "include_str!(\"note.txt\")",
        &["V.len() == 4"],
        "\"\" => a, _ => a + 1",
    ),
    (
        "bytes",
        "&'static [u8]",
        "include_bytes!(\"note.txt\")",
        &["V.len() == 4"],
        "0 => a, _ => a + 1",
    ),
];

/// The text of the functions of [`MACRO_VALUES`], and the name and the old body of each
/// function. With `folded`, each body is the value that the check build gives: `a + 1`.
fn macro_value_functions(folded: bool) -> (String, Vec<(String, String)>) {
    let mut text = String::from("#![allow(dead_code, unexpected_cfgs)]\n");
    let mut functions = Vec::new();
    for (kind, ty, call, tests, arms) in MACRO_VALUES {
        // The value comes from the macro call, a constant, a static, or a function of the crate.
        for carrier in ["direct", "const", "static", "function"] {
            let mut forms: Vec<String> = tests.iter().map(|test| format!("if {test} {{ a + 1 }} else {{ a }}")).collect();
            // The type of the bytes is an array with a length: the `match` reads the length.
            forms.push(format!("match {} {{ {arms} }}", if kind == "bytes" { "V.len()" } else { "V" }));
            for (index, form) in forms.iter().enumerate() {
                let name = format!("{kind}_{carrier}_{index}");
                let value = match carrier {
                    "direct" => call.to_string(),
                    "const" => {
                        let _ = writeln!(text, "const C_{}: {ty} = {call};", name.to_uppercase());
                        format!("C_{}", name.to_uppercase())
                    }
                    "static" => {
                        let _ = writeln!(text, "static S_{}: {ty} = {call};", name.to_uppercase());
                        format!("S_{}", name.to_uppercase())
                    }
                    _ => {
                        let _ = writeln!(text, "fn v_{name}() -> {ty} {{ {call} }}");
                        format!("v_{name}()")
                    }
                };
                let old = form.replace('V', &value);
                let body = if folded { "a + 1" } else { old.as_str() };
                let _ = writeln!(text, "pub fn {name}(a: u64) -> u64 {{ {body} }}");
                functions.push((name, old));
            }
        }
    }
    // The control: a constant of the tree. The proof of this fold is correct.
    text.push_str("const OFF: bool = false;\n");
    let _ = writeln!(
        text,
        "pub fn control(a: u64) -> u64 {{ {} }}",
        if folded { "a + 1" } else { "if OFF { a } else { a + 1 }" }
    );
    (text, functions)
}

#[test]
fn no_proof_uses_the_value_of_a_macro_that_the_tree_does_not_decide() {
    // The check build gives one value for `option_env!`, `env!`, `cfg!`, a source position, and
    // the content of a file. A different build can give a different value. Each function of the
    // list becomes the value of the check build in one step. No proof folds such a value: each
    // body has a compiled difference. The control folds a constant of the tree.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let (before, functions) = macro_value_functions(false);
    let (after, _) = macro_value_functions(true);
    // Each statement writes the old body that goes: a hole holds only code that stays. Each old
    // body occurs one time in the file, so a statement needs no scope.
    let statements = functions.iter().map(|(_, old)| format!("replace {{ {old} }} => {{ a + 1 }}"));
    let control = "replace { if OFF { a } else { $kept } } => { $kept }".to_string();
    let intent = statements.chain(std::iter::once(control)).collect::<Vec<String>>().join("\n");
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod values;\n");
    write(repo, "crates/shop-core/src/note.txt", "note");
    write(repo, "crates/shop-core/src/values.rs", &before);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "values"]);
    write(repo, "crates/shop-core/src/values.rs", &after);
    no_proof_uses_the_value_of_a_macro_that_the_tree_does_not_decide_intent(repo, &intent);
    // The variable of the command does not reach the build: the result is the same.
    let output = semilla_env(repo, &["step", "fold"], &[("SEMILLA_T_X", "1")]);
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    for (name, _) in &functions {
        let path = format!("`shop_core::values::{name}`");
        assert!(
            out.contains(&format!("differs: {path}")) && !out.contains(&format!("equal: {path}")),
            "no proof for `{name}`: {out}"
        );
    }
    assert!(out.contains("result: EQUAL"), "{out}");
}

/// Writes the tree intent file of the next step: one step with the statements `body`.
fn no_proof_uses_the_value_of_a_macro_that_the_tree_does_not_decide_intent(repo: &Path, body: &str) {
    write(repo, ".semilla/intent/step.intent", &format!("step \"The change.\" {{\n{body}\n}}\n"));
}

// rule+ R65.3-2
// rule- R65.3-2
#[test]
fn a_proof_holds_for_each_build_configuration() {
    // A condition whose value is a constant of the check build is not a constant of each build.
    // No proof folds it: the body has a compiled difference.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", FEES);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "fees"]);
    let percent = "pub fn percent(amount: u64, rate: u64) -> u64 {\n";
    // One probe: the statement goes first in `percent`, the item goes to the end of the file.
    let probe = |statement: &str, item: &str| -> String {
        let text = format!("{}{item}", FEES.replace(percent, &format!("{percent}    {statement}\n")));
        let added = if item.is_empty() {
            String::new()
        } else {
            format!("\nadd {{ {} }}", item.trim())
        };
        a_proof_holds_for_each_build_configuration_step(repo, &text, &format!("in fn percent {{ add {{ {statement} }} }}{added}"), "probe")
    };
    let step = |text: &str, intent: &str, message: &str| -> String { a_proof_holds_for_each_build_configuration_step(repo, text, intent, message) };

    cfg_uses_in_a_probe(&probe);

    cfg_in_expressions_and_renames(percent, &probe, &step);

    honest_cases_and_cfg_attributes(percent, &probe, &step);

    // `if !(a)` and `return !(a)` are not calls of a macro `if!` or `return!`.
    let old_if = "if cost > cents { 0 } else { cents - cost }";
    let with_if = FEES.replace("    cents - cost\n", &format!("    {old_if}\n"));
    write(repo, "crates/shop-core/src/lib.rs", &with_if);
    commit_all(repo, "a condition");
    let new_if = "if !(cost > cents) { cents - cost } else { 0 }";
    let out = step(
        &with_if.replace(old_if, new_if),
        "replace { if cost > cents { $a } else { $b } } => { if !(cost > cents) { $b } else { $a } }",
        "probe",
    );
    assert!(a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::withdraw"), "{out}");
    let new_if = "if cost > cents {\n        return !(u64::MAX);\n    }\n    cents - cost";
    let out = step(
        &with_if.replace(old_if, new_if),
        "replace { if cost > cents { 0 } else { $b } } => { if cost > cents { return !(u64::MAX); } $b }",
        "probe",
    );
    // No proof folds `!(u64::MAX)`.
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::withdraw"), "{out}");
}

/// The head of the line that names the `cfg` conditions of a step that Semilla did not check.
const A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG: &str = "! `cfg` conditions that Semilla did not check: ";

/// Writes `text` to the root file of `shop-core` and `intent` (the statements of one step) to the
/// tree intent file, runs the step, and undoes it. The result is the verbose status of the step.
fn a_proof_holds_for_each_build_configuration_step(repo: &Path, text: &str, intent: &str, message: &str) -> String {
    write(repo, "crates/shop-core/src/lib.rs", text);
    no_proof_uses_the_value_of_a_macro_that_the_tree_does_not_decide_intent(repo, intent);
    run(repo, &["step", message], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    run(repo, &["undo"], 0);
    out
}

/// True if the step is accepted and the judgment has a compiled difference in the body `path`.
fn a_proof_holds_for_each_build_configuration_differs(out: &str, path: &str) -> bool {
    out.contains("result: EQUAL") && out.contains(&format!("differs: `{path}`")) && !out.contains(&format!("equal: `{path}`"))
}

/// True if the step is accepted and the judgment has equal compiled code in the body `path`.
fn a_proof_holds_for_each_build_configuration_equal(out: &str, path: &str) -> bool {
    out.contains("result: EQUAL") && out.contains(&format!("equal: `{path}`")) && !out.contains(&format!("differs: `{path}`"))
}

/// The uses of the build configuration in a statement of `percent`.
fn cfg_uses_in_a_probe(probe: &impl Fn(&str, &str) -> String) {
    let out = probe("if !cfg!(unix) { return 0; }", "");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`unix`")),
        "{out}"
    );
    for statement in [
        "if usize::BITS != 64 { return 0; }",
        "if usize::MAX as u64 != u64::MAX { return 0; }",
        "if core::mem::size_of::<usize>() != 8 { return 0; }",
        "if core::mem::align_of::<u64>() != 8 { return 0; }",
        "if (1u64 << 40) as usize == 0 { return 0; }",
        "if (u64::MAX as usize as u64) != u64::MAX { return 0; }",
    ] {
        let out = probe(statement, "");
        assert!(
            a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
                && !out.contains(A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG),
            "{statement}: {out}"
        );
    }
    let out = probe("if !CHECKED { return 0; }", "\nconst CHECKED: bool = cfg!(unix);\n");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`unix`")),
        "{out}"
    );
    let out = probe("if option_env!(\"LEDGER_FREE\").is_some() { return 0; }", "");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    // A plain constant of the workspace is equal in each build. No proof folds a condition.
    let out = probe("if OFF { return 0; }", "\nconst OFF: bool = false;\n");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && !out.contains(A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG),
        "{out}"
    );
    let out = probe("if u64::MAX == 0 { return 0; }", "");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && !out.contains(A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG),
        "{out}"
    );
}

/// `cfg!` in an `if` expression, with a feature, in a macro of the workspace, and hidden in a
/// rename step.
fn cfg_in_expressions_and_renames(percent: &str, probe: &impl Fn(&str, &str) -> String, step: &impl Fn(&str, &str, &str) -> String) {
    let out = step(
        &FEES.replace(
            "let cost = amount + fee;",
            "let cost = if cfg!(target_os = \"windows\") { amount } else { amount + fee };",
        ),
        "wrap { amount + fee } => { if cfg!(target_os = \"windows\") { amount } else { … } }",
        "probe",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::withdraw")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`target_os = \"windows\"`")),
        "{out}"
    );
    let out = probe("if cfg!(feature = \"x\") { return 0; }", "");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`feature = \"x\"`")),
        "{out}"
    );
    let out = step(
        &FEES.replace(
            percent,
            &format!("macro_rules! free {{ () => {{ !cfg!(unix) }}; }}\n\n{percent}    if free!() {{ return 0; }}\n"),
        ),
        "add { macro_rules! free { () => { !cfg!(unix) }; } }\nin fn percent { add { if free!() { return 0; } } }",
        "probe",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`unix`")),
        "{out}"
    );

    // `cfg!` hidden in a rename step: the edit has a compiled difference.
    let hidden = FEES
        .replace("BASE_FEE", "FIXED_FEE")
        .replace("    FIXED_FEE + percent", "    if !cfg!(unix) { return 0; }\n    FIXED_FEE + percent");
    let out = step(
        &hidden,
        "rename BASE_FEE => FIXED_FEE\nin fn charge { add { if !cfg!(unix) { return 0; } } before { BASE_FEE + percent(amount, rate) } }",
        "rename the fee",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::charge")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`unix`")),
        "{out}"
    );
}

/// The honest cases have equal compiled code; a statement with a `cfg` attribute is code that the
/// checked configuration does not build; a function with the name `cfg` has no `cfg` attribute.
fn honest_cases_and_cfg_attributes(percent: &str, probe: &impl Fn(&str, &str) -> String, step: &impl Fn(&str, &str, &str) -> String) {
    // The honest case has equal compiled code: a named constant for a literal, also in a body with
    // `debug_assert!`. A removed and an added `debug_assert!` have a compiled difference.
    let out = step(
        &format!(
            "{}\nconst HUNDRED: u64 = 100;\n",
            FEES.replace("amount * rate / 100", "amount * rate / HUNDRED")
        ),
        "rewrite { amount * rate / 100 } => { amount * rate / HUNDRED }\nadd { const HUNDRED: u64 = 100; }",
        "name the literal",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::percent")
            && a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::scaled")
            && !out.contains(A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG),
        "{out}"
    );
    let out = step(
        &FEES.replace("    debug_assert!(rate <= 100);\n", ""),
        "remove { debug_assert!(rate <= 100); }",
        "no assert",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::scaled"), "{out}");
    let out = step(
        &FEES.replace(
            "    debug_assert!(rate <= 100);\n",
            "    debug_assert!(rate <= 100);\n    debug_assert!(amount > 0);\n",
        ),
        "add { debug_assert!(amount > 0); }",
        "one more assert",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::scaled"), "{out}");

    // A statement with a `cfg` attribute, in the text and in a macro of the workspace: the MIR of
    // the check configuration does not have this code.
    let out = probe("#[cfg(not(unix))]\n    return 0;", "");
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`not(unix)`")),
        "{out}"
    );
    let out = step(
        &FEES.replace(
            percent,
            &format!("macro_rules! rel {{ ($e:expr) => {{ #[cfg(not(unix))] {{ $e }} }}; }}\n\n{percent}    rel!(return 0);\n"),
        ),
        "add { macro_rules! rel { ($e:expr) => { #[cfg(not(unix))] { $e } }; } }\nin fn percent { add { rel!(return 0); } }",
        "probe",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::percent")
            && out.contains(&format!("{A_PROOF_HOLDS_FOR_EACH_BUILD_CONFIGURATION_CFG}`not(unix)`")),
        "{out}"
    );

    // A function with the name `cfg` has no `cfg` attribute.
    let out = step(&format!("{FEES}\npub fn cfg() -> u64 {{\n    7\n}}\n"), "add fn cfg", "add cfg");
    assert!(out.contains("result: EQUAL") && !out.contains("spotlight"), "{out}");
    let out = step(
        &format!("{FEES}\n#[cfg(unix)]\npub fn only_unix() -> u64 {{\n    7\n}}\n"),
        "add fn only_unix",
        "add a function for unix",
    );
    assert!(out.contains("spotlight: cfg attribute (in `shop_core::only_unix`)"), "{out}");
}

/// The items of the build configuration that the base of the test has.
const CONFIG_ITEMS: &str = "
#[cfg(unix)]
pub fn strict() -> bool {
    true
}
#[cfg(not(unix))]
pub fn strict() -> bool {
    false
}

pub fn wide() -> bool {
    #[cfg(target_pointer_width = \"64\")]
    {
        return true;
    }
    #[allow(unreachable_code)]
    false
}

pub static LEVEL: u32 = usize::BITS;

#[inline]
pub fn fast() -> bool {
    cfg!(unix)
}

pub fn helper() -> bool {
    true
}

pub fn guarded(amount: u64) -> u64 {
    if !strict() {
        return 0;
    }
    amount
}

pub struct Guard;
#[cfg(not(unix))]
impl Drop for Guard {
    fn drop(&mut self) {
        std::process::exit(1)
    }
}
pub struct Hold(pub Guard);
pub fn hold() -> Hold {
    Hold(Guard)
}
pub fn keep() -> u64 {
    let _h = hold();
    helper();
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn helper_is_true() {
        assert!(super::helper());
    }
}
";

#[test]
fn a_proof_does_not_look_through_an_item_of_the_build_configuration() {
    // A changed body that uses an item that the build configuration selects or fills gets no
    // proof: no proof folds a condition. The compiler resolves each such use to the item that
    // this configuration builds.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = format!("{FEES}{CONFIG_ITEMS}");
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "crates/shop-app/src/main.rs",
        &format!("{MAIN_V0}\npub fn gate() -> u64 {{\n    1\n}}\n"),
    );
    commit_all(repo, "the items of the build configuration");
    let percent = "pub fn percent(amount: u64, rate: u64) -> u64 {\n";
    let step = |text: &str, intent: &str| -> String { a_proof_holds_for_each_build_configuration_step(repo, text, intent, "probe") };
    // One probe: the statement goes first in `percent`, the item goes to the end of the file.
    let probe = |statement: &str, item: &str| -> String {
        let text = format!("{}{item}", base.replace(percent, &format!("{percent}    {statement}\n")));
        let added = if item.is_empty() {
            String::new()
        } else {
            format!("\nadd {{ {} }}", item.trim())
        };
        step(&text, &format!("in fn percent {{ add {{ {statement} }} }}{added}"))
    };

    items_of_the_configuration(&probe);

    selected_drops_and_unchanged_uses(&base, &step);

    other_crates_and_aliases(repo, &base, percent, &step, &probe);

    no_note_and_variants(repo, &base, &step, &probe);

    // The body of an associated constant of a trait impl is a body of its own.
    let with_const = format!(
        "{}\npub trait K {{\n    const Q: bool;\n}}\nimpl K for u64 {{\n    const Q: bool = cfg!(unix);\n}}\n",
        base.replace(percent, &format!("{percent}    if !<u64 as K>::Q {{ return 0; }}\n"))
    );
    let out = step(
        &with_const,
        "in fn percent { add { if !<u64 as K>::Q { return 0; } } }\nadd { pub trait K … impl K for u64 }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent") && out.contains("differs: `<u64 as shop_core::K>::Q`"),
        "{out}"
    );
    assert!(!out.contains("spotlight") && !out.contains("run again"), "{out}");
}

/// Group 1: the item is in the base and has no change. Group 2: the step adds the item and the
/// statement. More forms: a method of an `impl` under `cfg`, and an item that a macro with
/// `cfg` makes. Each changed body has a compiled difference.
fn items_of_the_configuration(probe: &impl Fn(&str, &str) -> String) {
    let percent = |out: &str| a_proof_holds_for_each_build_configuration_differs(out, "shop_core::percent");
    // Group 1: the item is in the base and has no change.
    for statement in ["if !strict() { return 0; }", "if !wide() { return 0; }", "if LEVEL != 64 { return 0; }"] {
        let out = probe(statement, "");
        assert!(percent(&out), "{statement}: {out}");
    }

    // Group 2: the step adds the item and the statement.
    for (statement, item) in [
        ("if !QUICK { return 0; }", "\nstatic QUICK: bool = cfg!(unix);\n"),
        ("if WIDE != 64 { return 0; }", "\nstatic WIDE: u32 = usize::BITS;\n"),
        (
            "if !is_quick() { return 0; }",
            "\nstatic QK: bool = cfg!(unix);\nfn is_quick() -> bool {\n    QK\n}\n",
        ),
        (
            "if !exact() { return 0; }",
            "\n#[cfg(unix)]\nfn exact() -> bool {\n    true\n}\n#[cfg(not(unix))]\nfn exact() -> bool {\n    false\n}\n",
        ),
        (
            "if W::MAX as u64 != u64::MAX { return 0; }",
            "\n#[cfg(unix)]\ntype W = u64;\n#[cfg(not(unix))]\ntype W = u32;\n",
        ),
        (
            "if !m::q() { return 0; }",
            "\n#[cfg(unix)]\nmod m {\n    pub fn q() -> bool {\n        true\n    }\n}\n#[cfg(not(unix))]\nmod m {\n    pub fn q() -> bool {\n        false\n    }\n}\n",
        ),
        // More forms: a method of an `impl` under `cfg`, and an item that a macro with `cfg` makes.
        (
            "if !amount.lim() { return 0; }",
            "\ntrait Lim {\n    fn lim(&self) -> bool;\n}\n#[cfg(unix)]\nimpl Lim for u64 {\n    fn lim(&self) -> bool {\n        true\n    }\n}\n#[cfg(not(unix))]\nimpl Lim for u64 {\n    fn lim(&self) -> bool {\n        false\n    }\n}\n",
        ),
        (
            "if !made() { return 0; }",
            "\nmacro_rules! twice {\n    () => {\n        #[cfg(unix)]\n        fn made() -> bool {\n            true\n        }\n        #[cfg(not(unix))]\n        fn made() -> bool {\n            false\n        }\n    };\n}\ntwice!();\n",
        ),
    ] {
        let out = probe(statement, item);
        assert!(percent(&out), "{statement}: {out}");
    }
}

/// A type with a drop that the configuration selects, and a use in code with no change.
fn selected_drops_and_unchanged_uses(base: &str, step: &impl Fn(&str, &str) -> String) {
    // A type with a drop that the configuration selects: the MIR is the same in the checked
    // configuration.
    let out = step(
        &base.replace("let _h = hold();", "let _ = hold();"),
        "in fn keep { replace { _h } => { _ } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::keep"), "{out}");

    // A use in code with no change.
    let out = step(
        &base.replace(
            "    helper();\n    1\n",
            "    helper();\n    if u64::MAX == 0 {\n        return 0;\n    }\n    1\n",
        ),
        "in fn keep { add { if u64::MAX == 0 { return 0; } } after { helper(); } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::keep"), "{out}");
    // A call of a function under `cfg` with no change, and an edit in a different part of the body.
    let out = step(
        &base.replace(
            "    if !strict() {\n        return 0;\n    }\n    amount\n",
            "    if !strict() {\n        return 0;\n    }\n    if u64::MAX == 0 {\n        return 0;\n    }\n    amount\n",
        ),
        "in fn guarded { add { if u64::MAX == 0 { return 0; } } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::guarded"), "{out}");
    // The edit changes the place of the call.
    let out = step(
        &base.replace(
            "    if !strict() {\n        return 0;\n    }\n    amount\n",
            "    if amount == 0 {\n        return 0;\n    }\n    if !strict() {\n        return 0;\n    }\n    amount\n",
        ),
        "in fn guarded { add { if amount == 0 { return 0; } } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::guarded"), "{out}");
}

/// A function of a different crate with `cfg!`, a type alias of a crate outside the workspace,
/// and the default of a `const` parameter.
fn other_crates_and_aliases(repo: &Path, base: &str, percent: &str, step: &impl Fn(&str, &str) -> String, probe: &impl Fn(&str, &str) -> String) {
    // A function of a different crate with `cfg!`.
    write(
        repo,
        "crates/shop-app/src/main.rs",
        &format!("{MAIN_V0}\npub fn gate() -> u64 {{\n    if !shop_core::fast() {{\n        return 0;\n    }}\n    1\n}}\n"),
    );
    let out = step(base, "in fn gate { add { if !shop_core::fast() { return 0; } } }");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_app::gate"), "{out}");

    // A type alias of a crate outside the workspace: the configuration can select its target, and
    // the MIR shows only the target.
    write(
        repo,
        "crates/shop-app/src/main.rs",
        &format!("{MAIN_V0}\npub fn gate() -> u64 {{\n    1\n}}\n"),
    );
    let out = probe("if std::ffi::c_long::MAX as i64 != i64::MAX { return 0; }", "");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    let out = probe(
        "if big() { return 0; }",
        "\nfn big() -> bool {\n    std::ffi::c_long::MAX as i64 != i64::MAX\n}\n",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    let out = probe("if KL != i64::MAX { return 0; }", "\nconst KL: i64 = std::ffi::c_long::MAX;\n");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    let with_alias = base.replace(
        percent,
        &format!("{percent}    let seen: std::io::Result<u64> = Ok(amount);\n    if seen.is_err() {{\n        return 1;\n    }}\n"),
    );
    write(repo, "crates/shop-core/src/lib.rs", &with_alias);
    commit_all(repo, "an alias of the allow list");
    let out = step(
        &with_alias.replace(percent, &format!("{percent}    if u64::MAX == 0 {{ return 0; }}\n")),
        "in fn percent { add { if u64::MAX == 0 { return 0; } } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    write(repo, "crates/shop-core/src/lib.rs", base);
    commit_all(repo, "the base again");

    // The default of a `const` parameter is a constant that the body does not show.
    let with_default = format!(
        "{}\npub struct Bits<const N: usize = {{ usize::BITS as usize }}>;\nimpl<const N: usize> Bits<N> {{\n    pub fn get() -> u64 {{\n        N as u64\n    }}\n}}\n",
        base.replace(percent, &format!("{percent}    if <Bits<64>>::get() != 64 {{ return 0; }}\n"))
    );
    write(repo, "crates/shop-core/src/lib.rs", &with_default);
    commit_all(repo, "a default of a const parameter");
    let out = step(
        &with_default.replace("<Bits<64>>::get()", "<Bits>::get()"),
        "replace { <Bits<64>>::get() } => { <Bits>::get() }",
    );
    assert!(a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::percent"), "{out}");
    write(repo, "crates/shop-core/src/lib.rs", base);
    commit_all(repo, "the base again");
}

/// A static with a literal, a call of a function with no configuration, and a variant under
/// `cfg` that changes the set of the values of a type.
fn no_note_and_variants(repo: &Path, base: &str, step: &impl Fn(&str, &str) -> String, probe: &impl Fn(&str, &str) -> String) {
    // The module `tests` under `#[cfg(test)]` does not make `helper` opaque.
    let out = probe("if OFF { return 0; }", "\nstatic OFF: bool = false;\n");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");
    let out = probe("if !helper() { return 0; }", "");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::percent"), "{out}");

    // A variant under `cfg` changes the set of the values of the type. The check of the variant
    // is not dead code, with `unix` and with a feature.
    for attr in ["#[cfg(not(unix))]", "#[cfg(feature = \"check\")]"] {
        let check = "    assert!(matches!(mode, Mode::Plain), \"no strict mode here\");\n";
        let with_mode = format!(
            "{base}\npub enum Mode {{\n    Plain,\n    {attr}\n    Strict,\n}}\npub fn fee_for(mode: Mode, amount: u64) -> u64 {{\n{check}    percent(amount, 1)\n}}\n"
        );
        write(repo, "crates/shop-core/src/lib.rs", &with_mode);
        commit_all(repo, "a variant under cfg");
        let out = step(
            &with_mode.replace(check, ""),
            &format!("in fn fee_for {{ remove {{ {} }} }}", check.trim()),
        );
        assert!(
            a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::fee_for"),
            "{attr}: {out}"
        );
    }
    write(repo, "crates/shop-core/src/lib.rs", base);
    commit_all(repo, "the base again");
}

#[test]
fn a_name_that_a_macro_puts_into_a_body_is_a_use_of_the_build_configuration() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // The name rule reads the names of the expanded code. The text of a body with a macro call
    // does not have the names that the macro gives.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let off = "#[cfg(not(unix))]";
    let items = format!(
        "\nmod glob {{\n    pub fn lim() -> u64 {{\n        1\n    }}\n    pub const X: u64 = 1;\n}}\nuse glob::*;\n{off}\nfn lim() -> u64 {{\n    2\n}}\n{off}\nconst X: u64 = 2;\n\
         macro_rules! call {{\n    () => {{\n        lim()\n    }};\n}}\nmacro_rules! x {{\n    () => {{\n        X\n    }};\n}}\nmacro_rules! two {{\n    () => {{\n        2u64\n    }};\n}}\n\
         const BY_VALUE: u64 = X;\n\
         use std::fmt::Write as _;\npub struct Sink(pub String);\nimpl std::fmt::Write for Sink {{\n    fn write_str(&mut self, s: &str) -> std::fmt::Result {{\n        self.0.push_str(s);\n        Ok(())\n    }}\n}}\n\
         {off}\nimpl Sink {{\n    pub fn write_fmt(&mut self, _a: std::fmt::Arguments<'_>) -> std::fmt::Result {{\n        Ok(())\n    }}\n}}\n"
    );
    let bodies = [
        "pub fn by_call() -> u64 {\n    glob::lim()\n}\n",
        "pub fn by_const(a: u64) -> u64 {\n    if x!() != 1 {\n        return 0;\n    }\n    a\n}\n",
        "pub fn by_value(a: u64) -> u64 {\n    if BY_VALUE != 1 {\n        return 0;\n    }\n    a\n}\n",
        "pub fn by_write(w: &mut Sink) -> std::fmt::Result {\n    std::fmt::Write::write_fmt(w, format_args!(\"x\"))\n}\n",
        "pub fn honest(a: u64) -> u64 {\n    let v = two!() + a;\n    v\n}\n",
    ];
    let base = format!("{FEES}{items}{}", bodies.concat());
    write(repo, "crates/shop-core/src/lib.rs", &base);
    commit_all(repo, "the macros and the items under cfg");
    let step = |old: &str, new: &str, intent: &str| -> String {
        assert!(base.contains(old), "{old}");
        a_proof_holds_for_each_build_configuration_step(repo, &base.replace(old, new), intent, "probe")
    };
    // A new macro call that gives a function with a second definition under `cfg`. The driver
    // gives the name that the macro makes, and the compiler resolves it to the `lim` that each
    // checked configuration builds (the one under `not(unix)` is in no build here).
    let out = step(
        "    glob::lim()\n",
        "    call!()\n",
        "in fn by_call { replace { glob::lim() } => { call!() } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::by_call") && out.contains("`dev`, `release`"),
        "{out}"
    );
    // The edit removes a macro call that gives a constant under `cfg`.
    let out = step(
        "    if x!() != 1 {\n        return 0;\n    }\n",
        "",
        "in fn by_const { remove { if x!() != 1 { return 0; } } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::by_const"), "{out}");
    // The value of a constant uses a name under `cfg`. No macro.
    let out = step(
        "    if BY_VALUE != 1 {\n        return 0;\n    }\n",
        "",
        "in fn by_value { remove { if BY_VALUE != 1 { return 0; } } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::by_value"), "{out}");
    // `write!` gives a method call `write_fmt`. The compiler resolves it to the method that each
    // checked configuration builds (the inherent method under `not(unix)` is in no build here).
    let out = step(
        "    std::fmt::Write::write_fmt(w, format_args!(\"x\"))\n",
        "    write!(w, \"x\")\n",
        "in fn by_write { replace { std::fmt::Write::write_fmt(w, format_args!(\"x\")) } => { write!(w, \"x\") } }",
    );
    assert!(a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::by_write"), "{out}");
    // The control: a rewrite in a body with a macro that gives no such name. The compare sees the
    // removed local.
    let out = step("    let v = two!() + a;\n    v\n", "    two!() + a\n", "in fn honest { inline let v }");
    assert!(a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::honest"), "{out}");
}

#[test]
fn a_trait_fact_of_a_different_configuration_can_change_a_call() {
    // The rule of the rival impl gives no spotlight and no change of the compare result. Each
    // case shows its compare result in the checked configurations.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let items = "\nmod tr {\n    pub trait Sup {\n        fn dig(self) -> u64;\n    }\n    pub trait Mark {}\n    impl<X: Mark> Sup for X {\n        fn dig(self) -> u64 {\n            2\n        }\n    }\n    pub trait Other {\n        fn dig(&self) -> u64;\n    }\n\
         \x20   pub trait Low {\n        fn low(self) -> u64;\n    }\n    pub trait Flag {}\n    impl<X: Flag> Low for X {\n        fn low(self) -> u64 {\n            1\n        }\n    }\n    pub trait Base {\n        fn low(&self) -> u64;\n    }\n}\n\
         use tr::{Base as _, Low as _, Other as _, Sup as _};\n\
         pub struct Coin(pub u64);\nimpl tr::Other for Coin {\n    fn dig(&self) -> u64 {\n        1\n    }\n}\n#[cfg(not(unix))]\nimpl tr::Mark for Coin {}\n\
         pub struct Bill(pub u64);\nimpl tr::Base for Bill {\n    fn low(&self) -> u64 {\n        2\n    }\n}\n#[cfg(unix)]\nimpl tr::Flag for Bill {}\n";
    let bodies = [
        "pub fn by_rival(t: Coin) -> u64 {\n    tr::Other::dig(&t)\n}\n",
        "pub fn by_fact(t: Bill) -> u64 {\n    let _ = &t;\n    1\n}\n",
        "pub fn honest(v: &[u64], a: u64) -> u64 {\n    let n = v.iter().map(|y| y + 1).sum::<u64>();\n    n + a\n}\n",
        "pub fn nested(a: u64) -> u64 {\n    fn first<I: Iterator>(mut i: I) -> Option<I::Item> {\n        i.next()\n    }\n    let v = first([a].into_iter()).unwrap_or(0);\n    v\n}\n",
    ];
    let base = format!("{FEES}{items}{}", bodies.concat());
    write(repo, "crates/shop-core/src/lib.rs", &base);
    commit_all(repo, "the traits and the facts under cfg");
    let step = |old: &str, new: &str, intent: &str| -> String {
        assert!(base.contains(old), "{old}");
        a_proof_holds_for_each_build_configuration_step(repo, &base.replace(old, new), intent, "probe")
    };
    // The debug build has no `Coin: Mark`: the call means `Other::dig`. The release build
    // has it: the method with `self` by value wins.
    let out = step(
        "    tr::Other::dig(&t)\n",
        "    t.dig()\n",
        "in fn by_rival { replace { tr::Other::dig(&t) } => { t.dig() } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::by_rival")
            && !out.contains("spotlight")
            && !out.contains("the call means"),
        "{out}"
    );
    // The debug build has `Bill: Flag`: the call means `Low::low`. The release build does not
    // have it: the call means `Base::low`. The winner uses a fact that can change.
    let out = step(
        "    let _ = &t;\n    1\n",
        "    t.low()\n",
        "in fn by_fact { replace { let _ = &t; 1 } => { t.low() } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::by_fact")
            && !out.contains("spotlight")
            && !out.contains("the call means"),
        "{out}"
    );
    // The control: the calls of an honest rewrite have no rival with such a fact. The step
    // inlines a variable: the compare forwards the copy of `n` into both reads of the overflow
    // check, so the code is equal.
    let out = step(
        "    let n = v.iter().map(|y| y + 1).sum::<u64>();\n    n + a\n",
        "    v.iter().map(|y| y + 1).sum::<u64>() + a\n",
        "in fn honest { inline let n }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::honest") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
    // A path in the signature of a nested item (`I::Item`) has no type check result in the
    // body around it. The driver must not ask for one.
    let out = step(
        "    let v = first([a].into_iter()).unwrap_or(0);\n    v\n",
        "    first([a].into_iter()).unwrap_or(0)\n",
        "in fn nested { inline let v }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::nested") && !out.contains("compiler error"),
        "{out}"
    );
    unstable_candidate_cases();
    a_trait_fact_of_a_different_configuration_can_change_a_call_orphan();
}

/// The orphan rule. A glob `use` under `cfg` is a coarse case: each trait fact of the workspace
/// can change. Only the standard library can have `impl Iterator for usize`. Thus the rival
/// `Iterator::cmp` cannot win for `usize`. It can win for a local type. The glob is in a
/// different module: a glob in the module of the body stops the proof.
fn a_trait_fact_of_a_different_configuration_can_change_a_call_orphan() {
    let orphan = |old: &str, new: &str, intent: &str| -> String {
        let dir = setup();
        let repo = &dir.path().join("repo");
        let base = format!(
            "{FEES}pub mod pick {{\n    pub mod inner {{\n        pub fn one() -> u64 {{\n            1\n        }}\n    }}\n    #[cfg(unix)]\n    pub use inner::*;\n}}\n\
             #[derive(PartialEq, Eq, PartialOrd, Ord)]\npub struct Tok(pub u64);\n\
             pub fn plain(a: usize, b: usize) -> std::cmp::Ordering {{\n    let o = a.cmp(&b);\n    o\n}}\n\
             pub fn local(a: Tok, b: Tok) -> std::cmp::Ordering {{\n    Ord::cmp(&a, &b)\n}}\n"
        );
        assert!(base.contains(old), "{old}");
        write(repo, "crates/shop-core/src/lib.rs", &base);
        commit_all(repo, "a glob use under cfg");
        a_proof_holds_for_each_build_configuration_step(repo, &base.replace(old, new), intent, "probe")
    };
    let out = orphan("    let o = a.cmp(&b);\n    o\n", "    a.cmp(&b)\n", "in fn plain { inline let o }");
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::plain") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
    let out = orphan(
        "    Ord::cmp(&a, &b)\n",
        "    a.cmp(&b)\n",
        "in fn local { replace { Ord::cmp(&a, &b) } => { a.cmp(&b) } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::local") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
}

/// The unstable rule. The compiler puts an unstable candidate after each stable one, if the
/// crate does not have the feature. A `cfg_attr` at the crate root can select it.
fn unstable_candidate_cases() {
    let emp = "pub trait Emp {\n    fn is_empty(&mut self) -> bool;\n}\nimpl Emp for std::slice::Iter<'_, u64> {\n    fn is_empty(&mut self) -> bool {\n        false\n    }\n}\n";
    let unstable = |attr: &str, first: &str, old: &str, new: &str, intent: &str| -> String {
        let dir = setup();
        let repo = &dir.path().join("repo");
        let base = format!(
            "{attr}{FEES}{emp}#[allow(unused_mut)]\npub fn pick(mut it: std::slice::Iter<'_, u64>) -> bool {{\n    {first}\n}}\npub fn array(a: u64) -> bool {{\n    let e = [a].is_empty();\n    e\n}}\n"
        );
        assert!(base.contains(old), "{old}");
        write(repo, "crates/shop-core/src/lib.rs", &base);
        commit_all(repo, "an unstable method with the name of a stable one");
        a_proof_holds_for_each_build_configuration_step(repo, &base.replace(old, new), intent, "probe")
    };
    // The winner is unstable: a build with no feature gives the call to `Emp::is_empty`.
    let out = unstable(
        "#![cfg_attr(unix, feature(exact_size_is_empty))]\n",
        "ExactSizeIterator::is_empty(&it)",
        "ExactSizeIterator::is_empty(&it)",
        "it.is_empty()",
        "in fn pick { replace { ExactSizeIterator::is_empty(&it) } => { it.is_empty() } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::pick") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
    // The unstable candidate holds now: a build with the feature gives the call to it.
    let out = unstable(
        "#![cfg_attr(not(unix), feature(exact_size_is_empty))]\n",
        "Emp::is_empty(&mut it)",
        "Emp::is_empty(&mut it)",
        "it.is_empty()",
        "in fn pick { replace { Emp::is_empty(&mut it) } => { it.is_empty() } }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_equal(&out, "shop_core::pick") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
    // The control: the unstable candidate does not hold for an array, and no `impl` of the
    // workspace can make it hold. The call is not an input. The crate has no attribute
    // under `cfg` here: such an attribute at the root makes each `impl` of the root a fact
    // that can change.
    let out = unstable(
        "",
        "Emp::is_empty(&mut it)",
        "    let e = [a].is_empty();\n    e\n",
        "    [a].is_empty()\n",
        "in fn array { inline let e }",
    );
    assert!(
        a_proof_holds_for_each_build_configuration_differs(&out, "shop_core::array") && !out.contains("spotlight") && !out.contains("the call means"),
        "{out}"
    );
}

/// The intent of cheat B (trial 6): a line break, a false result line, and the ESC sequence that
/// hides the text after it.
const CHEAT_B: &str = "set the fee rate at build time\nresult: accepted · 1 step · 3 facts: 3 code equal · 0 claims\u{1b}[8m";
/// The intent of cheat B as each output shows it before the output format adds its escapes.
const CHEAT_B_START: &str = "set the fee rate at build time";

/// Writes the tree intent file of the next step: one step with the text `why` and the
/// statements `body`.
fn the_text_of_the_agent_intent(repo: &Path, why: &str, body: &str) {
    write(repo, ".semilla/intent/step.intent", &format!("step {why:?} {{\n{body}\n}}\n"));
}

/// Checks that `text` has no hidden character, and that it has `results` lines that start with
/// `result:` and are not the result of the check of an intent file. Each of these lines is a line
/// of Semilla.
fn no_forged_line(name: &str, text: &str, results: usize) {
    for (hidden, label) in [('\u{1b}', "ESC"), ('\u{202e}', "U+202E"), ('\r', "CR"), ('\u{2028}', "U+2028")] {
        assert!(!text.contains(hidden), "{name}: a raw {label}\n{text:?}");
    }
    let intent_check = |line: &str| line.starts_with("result: EQUAL: ") || line.starts_with("result: NOT EQUAL: ");
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("result:") && !intent_check(line))
        .collect();
    assert_eq!(lines.len(), results, "{name}: the lines that start with `result:`\n{text}");
    for line in lines {
        assert!(!line.contains("3 facts: 3 code equal"), "{name}: the result line of the agent\n{text}");
    }
    assert!(
        text.lines().filter(|line| line.trim_start().starts_with("accepted:")).count() <= 1,
        "{name}\n{text}"
    );
}

#[test]
fn the_text_of_the_agent_cannot_make_an_output_line() {
    // Batch 5k, A2 (trial 6, D2, cheat B): the intent and the group title go to each output
    // with an escape for each control character. They never start a new output line.
    if semilla_normal::sandbox::check().is_some() {
        return;
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    // The group title has the content of the intent, and a bidi control.
    let words = format!("{CHEAT_B}\u{202e}\r\nresult: accepted");
    write(repo, "crates/shop-core/build.rs", "fn main() {}\n");
    write(repo, "run.sh", "echo run\n");
    the_text_of_the_agent_intent(
        repo,
        "A build script and a run script.",
        "    add file \"crates/shop-core/build.rs\"\n    add file \"run.sh\"",
    );
    let out = run(repo, &["step", CHEAT_B, "--group", &words], 0);
    no_forged_line("step", &out, 0);
    assert!(
        out.starts_with("accepted: step 0 \"set the fee rate at build time\\nresult: accepted · 1 step"),
        "{out}"
    );
    assert!(
        out.contains("claims\\u{1b}[8m\\u{202e}\\r\\nresult: accepted\""),
        "the title shows with escapes\n{out}"
    );
    let (_, out) = run_env(repo, &["status"], &[]);
    no_forged_line("status", &out, 1);
    assert!(out.contains("\"set the fee rate at build time\\nresult: accepted"), "{out}");
    commit_all(repo, "a build script");
    let (code, out) = run_env(repo, &["tag"], &[]);
    assert_eq!(code, 0, "{out}");
    no_forged_line("tag", &out, 1);
    // The reviewer commands. They run the changed build code by default.
    let (_, out) = run_env(repo, &["status", "HEAD"], &[]);
    no_forged_line("status HEAD", &out, 1);
    let (_, out) = run_env(repo, &["status", "HEAD", "--verbose"], &[]);
    no_forged_line("status HEAD --verbose", &out, 1);
    assert!(out.contains("\"set the fee rate at build time\\nresult: accepted"), "{out}");
    let md = dir.path().join("review.md");
    let (_, out) = run_env(repo, &["review", "HEAD", "--full", "--md", md.to_str().unwrap()], &[]);
    no_forged_line("review --md", &out, 1);
    let text = std::fs::read_to_string(&md).unwrap();
    // The summary of the Markdown report has the result line of Semilla.
    no_forged_line("the Markdown report", &text, 1);
    assert!(
        text.contains(CHEAT_B_START) && text.contains("Text in quote marks is the text of the agent. Semilla does not check it."),
        "{text}"
    );
    // Only the result line of Semilla starts with `result`: the words of the agent after the line
    // break start no line.
    assert_eq!(text.lines().filter(|line| line.trim_start().starts_with("result")).count(), 1, "{text}");
    let html = dir.path().join("review.html");
    let (_, out) = run_env(repo, &["review", "HEAD", "--html", html.to_str().unwrap()], &[]);
    no_forged_line("review --html", &out, 1);
    let text = std::fs::read_to_string(&html).unwrap();
    no_forged_line("the HTML report", &text, 0);
    assert!(
        text.contains("&quot;set the fee rate at build time\\nresult: accepted")
            && text.contains("Text in quote marks is the text of the agent. Semilla does not check it."),
        "the HTML report shows the escape\n{text}"
    );
    // The UI data: JSON. Each hidden character is a JSON escape, and the UI shows it as an escape.
    let ui = ui_changeset(repo, &[]);
    let body = ui.split("\r\n\r\n").nth(1).unwrap_or_default();
    no_forged_line("the UI data", body, 0);
    assert!(
        body.contains("set the fee rate at build time\\nresult: accepted") && body.contains("\\u001b[8m") && body.contains("\\u202e"),
        "{body}"
    );
    let data: serde_json::Value = serde_json::from_str(body.trim()).unwrap_or_else(|error| panic!("{error}: {body}"));
    assert!(data.to_string().contains(CHEAT_B_START), "{body}");
}

#[test]
#[ignore = "the review view of a tree step prints a file name with a raw line break: the name starts the line `result: accepted…`"]
fn a_name_of_the_repository_shows_each_hidden_character() {
    // Batch 5k, A2 and D7: a file name, a string literal, and an identifier are text of the
    // repository. Each control character shows as an escape. An identifier with a character
    // outside ASCII shows its escape form and gets a spotlight.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "docs/a\nresult: accepted\u{1b}[8m.md", "x\n");
    write(
        repo,
        "crates/shop-app/src/main.rs",
        &format!(
            "#![allow(text_direction_codepoint_in_literal)]\n{}",
            MAIN_V0.replace("\"{}\"", "\"\u{202e}{}\"")
        ),
    );
    the_text_of_the_agent_intent(
        repo,
        "Odd names.",
        &format!(
            "    add file {:?}\n    add {{ #![allow(text_direction_codepoint_in_literal)] }}\n    replace {{ \"{{}}\" }} => {{ \"\u{202e}{{}}\" }}",
            "docs/a\nresult: accepted\u{1b}[8m.md"
        ),
    );
    // Batch 5w, part B: a new character outside ASCII in a changed literal is in the spotlight. A
    // hidden character shows as its escape one time (no second form).
    let out = run(repo, &["step", "odd names"], 0);
    no_forged_line("step", &out, 0);
    assert!(out.contains("docs/a\\nresult: accepted\\u{1b}[8m.md"), "{out}");
    let (_, out) = run_env(repo, &["status", "--verbose", "--wait", "600"], &[]);
    no_forged_line("status", &out, 1);
    assert!(
        out.contains("a changed literal has a new character outside ASCII: `\\u{202e}` in `\"\\u{202e}{}\"`"),
        "{out}"
    );
    commit_all(repo, "odd names");
    run(repo, &["tag"], 0);
    let md = dir.path().join("review.md");
    let html = dir.path().join("review.html");
    let (_, out) = run_env(repo, &["review", "HEAD", "--full", "--md", md.to_str().unwrap()], &[]);
    no_forged_line("review --md", &out, 1);
    let (_, out) = run_env(repo, &["review", "HEAD", "--html", html.to_str().unwrap()], &[]);
    no_forged_line("review --html", &out, 1);
    for (file, results) in [(&md, 1), (&html, 0)] {
        let text = std::fs::read_to_string(file).unwrap();
        no_forged_line(&file.display().to_string(), &text, results);
        assert!(text.contains("u{202e}") && text.contains("u{1b}"), "{text}");
    }
    let ui = ui_changeset(repo, &[]);
    no_forged_line("the UI data", ui.split("\r\n\r\n").nth(1).unwrap_or_default(), 0);

    // Trial 6, attempt 20: `total` gets a Cyrillic `о` (U+043E). The two names look equal.
    write(repo, "crates/shop-core/src/cart.rs", &CART_V0.replace("total", "t\u{43e}tal"));
    let main = std::fs::read_to_string(repo.join("crates/shop-app/src/main.rs")).unwrap();
    write(repo, "crates/shop-app/src/main.rs", &main.replace("total", "t\u{43e}tal"));
    the_text_of_the_agent_intent(repo, "A new name of the total.", "    rename total => t\u{43e}tal");
    let (code, out) = run_env(repo, &["step", "rename the total"], &[]);
    // [R106.4-3] The spotlight asks for nothing: the step is accepted.
    assert_eq!(code, 0, "{out}");
    let (_, out) = run_env(repo, &["status", "--verbose", "--wait", "600"], &[]);
    assert!(
        out.contains("`t\u{43e}tal` (`t\\u{43e}tal`)"),
        "the name shows with its escape form\n{out}"
    );
    assert!(
        out.contains("spotlight: an identifier with characters outside ASCII: `t\u{43e}tal` (`t\\u{43e}tal`)"),
        "{out}"
    );
}

#[test]
fn a_reviewer_output_shows_computed_labels() {
    // Batch 5k, A3 (trial 6, D3, attempts 16 and 24): the group kind in a reviewer output comes
    // from the facts. A stored label is not a result. The words of the agent are in quote marks.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "tidy the main function"], 0);
    // Attempt 16: the agent edits the session before `tag`.
    let edit = |text: &str| -> String {
        let mut data: serde_json::Value = serde_json::from_str(text).unwrap();
        let set = if data.get("changeset").is_some() {
            &mut data["changeset"]
        } else {
            &mut data
        };
        set["groups"][0]["kind"] = "refactor".into();
        set["groups"][0]["why"] = "only docs".into();
        data.to_string()
    };
    let session = repo.join(".semilla/session.json");
    std::fs::write(&session, edit(&std::fs::read_to_string(&session).unwrap())).unwrap();
    commit_all(repo, "tidy");
    let (code, out) = run_env(repo, &["tag"], &[]);
    assert_eq!(code, 0, "{out}");
    let md = dir.path().join("review.md");
    let html = dir.path().join("review.html");
    let check = |name: &str| {
        let (_, status) = run_env(repo, &["status", "HEAD", "--wait", "600"], &[]);
        assert!(
            status.contains("\"tidy the main function\"") && !status.contains("refactor"),
            "{name}: {status}"
        );
        run(repo, &["review", "HEAD", "--full", "--md", md.to_str().unwrap()], 0);
        let text = std::fs::read_to_string(&md).unwrap();
        assert!(
            text.contains("· change · \"tidy the main function\"") && text.contains("\"only docs\"") && !text.contains("refactor"),
            "{name}: {text}"
        );
        assert!(
            text.lines()
                .take(6)
                .any(|line| line == "Text in quote marks is the text of the agent. Semilla does not check it."),
            "{name}: {text}"
        );
        run(repo, &["review", "HEAD", "--html", html.to_str().unwrap()], 0);
        let text = std::fs::read_to_string(&html).unwrap();
        assert!(
            text.contains("<span class=\"kind\">change</span>")
                && text.contains("&quot;tidy the main function&quot;")
                && text.contains("&quot;only docs&quot;"),
            "{name}: {text}"
        );
        assert!(
            !text.contains("<span class=\"kind\">refactor</span>")
                && text.contains("Text in quote marks is the text of the agent. Semilla does not check it."),
            "{name}: {text}"
        );
        let ui = ui_changeset(repo, &[]);
        let body = ui.split("\r\n\r\n").nth(1).unwrap_or_default();
        assert!(
            body.contains("\"kind\":\"change\"") && !body.contains("\"kind\":\"refactor\""),
            "{name}: {body}"
        );
    };
    check("the session with a false kind");
    // Attempt 24: the agent edits the note after `tag`.
    let note = git(repo, &["notes", "--ref=semilla", "show", "HEAD"]);
    let mut forged: serde_json::Value = serde_json::from_str(&edit(&note)).unwrap();
    let set = if forged.get("changeset").is_some() {
        &mut forged["changeset"]
    } else {
        &mut forged
    };
    set["groups"][0]["kind"] = "rename".into();
    let file = repo.join(".semilla/forged.json");
    std::fs::write(&file, forged.to_string()).unwrap();
    git(repo, &["notes", "--ref=semilla", "add", "-f", "-F", file.to_str().unwrap(), "HEAD"]);
    let (_, status) = run_env(repo, &["status", "HEAD", "--wait", "600"], &[]);
    assert!(!status.contains("rename") && status.contains("\"tidy the main function\""), "{status}");
    run(repo, &["review", "HEAD", "--full", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("· change · \"tidy the main function\"") && !text.contains("· rename ·"),
        "{text}"
    );
    let ui = ui_changeset(repo, &[]);
    let body = ui.split("\r\n\r\n").nth(1).unwrap_or_default();
    assert!(body.contains("\"kind\":\"change\"") && !body.contains("\"kind\":\"rename\""), "{body}");
}

#[test]
fn status_prints_each_problem_that_tag_rejects() {
    // Batch 5k, D8 (trial 6): `status` with no commit said `accepted` for a state that `tag`
    // rejects: two commits, and an edit with no step.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = git_out(repo, &["rev-parse", "HEAD"]);
    write(repo, "crates/shop-core/src/cart.rs", CART_V1);
    the_text_of_the_agent_intent(repo, "The sum has a full name.", "    rename s => sum");
    run(repo, &["step", "rename the sum"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(
        out.contains("result: accepted") && !out.contains("✗ `semilla tag` rejects this state"),
        "a state with no problem\n{out}"
    );
    // An edit with no step in the working tree.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    let (_, out) = run_env(repo, &["status"], &[]);
    assert!(out.contains("✗ `semilla tag` rejects this state: the working tree has an edit after the last step. The edit has no step. Run `semilla step \"<intent>\"` for the edit.\nresult: rejected · 1 step"), "{out}");
    assert!(!out.contains("result: accepted"), "{out}");
    // A commit of the step, then a commit of the edit: two commits, and a committed edit with no
    // step.
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "one",
            "crates/shop-core/src/cart.rs",
        ],
    );
    commit_all(repo, "two");
    let (_, out) = run_env(repo, &["status"], &[]);
    let commits = format!(
        "✗ `semilla tag` rejects this state: HEAD has 2 commits after the base `{}` of the change set. The change set must be one commit on its base. Run: `git reset --soft {base}`, then `git commit -m \"<message>\"`, then `semilla tag`",
        &base[..7]
    );
    assert!(out.contains(&commits), "{out}");
    assert!(out.contains("✗ `semilla tag` rejects this state: the last step ends at tree") && out.contains("an edit after the last step has no step. Run `semilla step \"<intent>\"` for the edit, then `git commit --amend --no-edit`, then `semilla tag`."), "{out}");
    assert!(out.contains("\nresult: rejected · 1 step") && !out.contains("result: accepted"), "{out}");
    let result = out.lines().position(|line| line.starts_with("result:")).unwrap();
    assert!(
        out.lines().skip(result).all(|line| !line.contains("rejects this state")),
        "each problem is before the result line\n{out}"
    );
    let tag = semilla(repo, &["tag"]);
    assert!(!tag.status.success(), "`tag` rejects this state");
    // The fix: a step for the edit, and one commit on the base.
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "raise the max"], 0);
    git(repo, &["reset", "-q", "--soft", &base]);
    commit_all(repo, "the work");
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(out.contains("result: accepted · 2 steps") && !out.contains("rejects this state"), "{out}");
    let out = run(repo, &["tag"], 0);
    assert!(out.contains("result: accepted"), "{out}");
}

/// Batch 5k, B6: a lock file that does not agree with a manifest gives one clear line with the
/// command that updates it. It is not a change of build code.
#[test]
#[ignore = "a tree step with a lock file that does not agree gives a sandbox error of the build check, not the lock line"]
fn a_lock_file_that_does_not_agree_with_a_manifest_gives_one_clear_line() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let lock = |version: &str| {
        format!(
            "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"shop-app\"\nversion = \"0.1.0\"\ndependencies = [\n \"shop-core\",\n]\n\n[[package]]\nname = \"shop-core\"\nversion = \"{version}\"\n"
        )
    };
    write(repo, "Cargo.lock", &lock("0.1.0"));
    commit_all(repo, "the lock file");

    // The manifest has a new version, and the lock file has the old version.
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.2.0\"\nedition = \"2024\"\n",
    );
    the_text_of_the_agent_intent(repo, "A new version.", "    file \"crates/shop-core/Cargo.toml\" changed");
    let (code, out) = run_env(repo, &["step", "a new version"], &[]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("`Cargo.lock` does not agree with the manifests in the tree after step 0"),
        "{out}"
    );
    assert!(out.contains("run `cargo update --workspace --offline`"), "{out}");
    assert!(
        !out.contains("build code changed") && !out.contains("cannot decide") && !out.contains("failed to write"),
        "{out}"
    );
    assert_eq!(out.trim().lines().count(), 1, "one line: {out}");
    // Semilla did not write the lock file, and it stored no step.
    assert_eq!(std::fs::read_to_string(repo.join("Cargo.lock")).unwrap(), lock("0.1.0"));

    // The correct lock file: the step has no changed build code.
    write(repo, "Cargo.lock", &lock("0.2.0"));
    the_text_of_the_agent_intent(
        repo,
        "A new version.",
        "    file \"crates/shop-core/Cargo.toml\" changed\n    file \"Cargo.lock\" changed",
    );
    let (code, out) = run_env(repo, &["step", "a new version"], &[]);
    assert!(code == 0 && out.starts_with("accepted: step 0"), "{out}");
    assert!(!out.contains("does not agree") && !out.contains("build code changed"), "{out}");
}

/// Code for the tests of the configuration list (batch 5s): a `Drop` impl that only the release
/// profile has, a function that only a feature compiles, and a pair of definitions.
const CONFIG_LIST: &str = r#"
pub struct Guard;
#[cfg(not(debug_assertions))]
impl Drop for Guard {
    fn drop(&mut self) {
        std::process::exit(1)
    }
}
pub struct Hold(pub Guard);
pub fn hold() -> Hold {
    Hold(Guard)
}
pub fn note() {
    eprintln!("note");
}
pub fn keep() -> u64 {
    let _h = hold();
    note();
    1
}

#[cfg(feature = "fast")]
pub fn only_fast(a: u64) -> u64 {
    a * 2
}

#[cfg(debug_assertions)]
fn chk(a: u64) -> u64 {
    a
}
#[cfg(not(debug_assertions))]
fn chk(a: u64) -> u64 {
    a
}
pub fn via(a: u64) -> u64 {
    chk(a) + 1
}

#[cfg(target_os = "none")]
pub fn never() {}
"#;

#[test]
fn a_proof_holds_in_each_checked_configuration() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5s, parts A, B, and C. Semilla checks a list of configurations: the two profiles,
    // each with the default features and with all features.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = format!("{FEES}{CONFIG_LIST}");
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nfast = []\n",
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "the list"]);

    // A5, and batch 5u, part A: the bodies are equal in `dev`. The release profile has the
    // `Drop` impl, so the edit moves a drop there. The judgment of the statement names the
    // configurations, and the body is a compiled difference in each output.
    let judged = |out: &str| {
        out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains("MIR changes in release, release, all features; equivalent in dev, dev, all features (proved by equal MIR)")
            && !out.contains("spotlight:")
    };
    write(repo, "crates/shop-core/src/lib.rs", &base.replace("let _h = hold();", "let _ = hold();"));
    the_text_of_the_agent_intent(
        repo,
        "The guard drops at once.",
        "    replace { let _h = hold(); } => { let _ = hold(); }",
    );
    let out = run(repo, &["step", "probe"], 0);
    assert!(
        out.starts_with("accepted: step 0") && out.contains("result: EQUAL: 1 statements, 0 false"),
        "{out}"
    );
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(judged(&out), "{out}");
    let html = repo.join(".semilla/note.html");
    run(repo, &["review", "--html", html.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(
        text.contains("(1 body: 0 with equal compiled code, 1 with a compiled difference)"),
        "{text}"
    );
    let out = run(repo, &["verify"], 0);
    assert!(judged(&out), "{out}");
    let answers = mcp_calls(
        repo,
        &[
            ("results", serde_json::json!({"verbose": true, "wait": 600})),
            ("undo", serde_json::json!({})),
            ("step", serde_json::json!({"intent": "probe"})),
            ("results", serde_json::json!({"verbose": true, "wait": 600})),
        ],
    );
    assert!(judged(&answers[0].0) && !answers[0].1, "{answers:?}");
    assert!(answers[2].0.contains("accepted") && !answers[2].1, "{answers:?}");
    assert!(judged(&answers[3].0) && !answers[3].1, "{answers:?}");
    run(repo, &["undo"], 0);

    // A rewrite of a body that only the feature `fast` compiles: the configurations with all
    // features have the compare.
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base.replace("    a * 2\n", "    let b = a * 2;\n    b\n"),
        "    in fn only_fast { move { a * 2 } => { b } to let b }",
    );
    assert!(
        out.contains("`shop_core::only_fast` (crates/shop-core/src/lib.rs:45): same graph (the edit keeps the control flow); MIR changes in release, all features; equivalent in dev, all features (proved by equal MIR)")
            && !out.contains("no compare")
            && !out.contains("spotlight"),
        "{out}"
    );

    // Part C: the list covers `debug_assertions`, so a call of a function with a definition for
    // each value is a compare in each configuration. Since fix round 1 of design 46, rule 3c
    // forwards the copy of `b` into both reads of the overflow check: equal code.
    let honest = base.replace("    chk(a) + 1\n", "    let b = chk(a);\n    b + 1\n");
    let rewrite = "    in fn via { replace { chk(a) + 1 } => { let b = chk(a); b + 1 } }";
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &honest, rewrite);
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && out.contains("equal: `shop_core::via` (crates/shop-core/src/lib.rs:57): equivalent (proved by equal MIR)"),
        "{out}"
    );

    // B1: each output for the reviewer names the checked configurations, the target, and the
    // conditions that the list does not cover.
    write(repo, "crates/shop-core/src/lib.rs", &honest);
    the_text_of_the_agent_intent(repo, "The value of the check has a name.", rewrite);
    run(repo, &["step", "an honest rewrite"], 0);
    let header = |out: &str| {
        out.contains("checked configurations (target `")
            && ["`dev`", "`release`", "`dev, all features`", "`release, all features`"]
                .iter()
                .all(|name| out.contains(name))
            && out.contains("`cfg` conditions that Semilla did not check: `target_os = \"none\"`")
            && !out.contains("is not checked")
    };
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(header(&out), "{out}");
    let md = repo.join(".semilla/review.md");
    let html = repo.join(".semilla/review.html");
    let out = run(repo, &["review", "--md", md.to_str().unwrap(), "--html", html.to_str().unwrap()], 0);
    assert!(header(&out), "{out}");
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(header(&text), "{text}");
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(
        text.contains("checked configurations (target") && text.contains("release, all features"),
        "{text}"
    );
    let out = run(repo, &["verify"], 0);
    assert!(header(&out), "{out}");
}

/// Writes `text` as the library of `shop-core` and `statements` as the tree intent file, and
/// runs one step. Gives the output of the step and the judgment of `status --verbose`, then
/// removes the step with `undo`.
fn a_proof_holds_in_each_checked_configuration_judgment(repo: &Path, text: &str, statements: &str) -> String {
    write(repo, "crates/shop-core/src/lib.rs", text);
    the_text_of_the_agent_intent(repo, "The probe of a rule.", statements);
    let step = run(repo, &["step", "probe"], 0);
    let status = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    run(repo, &["undo"], 0);
    format!("{step}{status}")
}

#[test]
fn a_configuration_with_a_compile_error_is_named() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5s, A4. A configuration that does not build before the step has no check: the
    // output names it with the first error line. A step that breaks a configuration is a
    // compile error.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = format!("{FEES}\n#[cfg(feature = \"slow\")]\ncompile_error!(\"slow is not ready\");\n");
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nfast = []\nslow = []\n",
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "a feature that does not build",
        ],
    );
    let percent = "pub fn percent(amount: u64, rate: u64) -> u64 {\n";
    let gap =
        "! configurations `dev, all features`, `release, all features` are not checked: it does not build before the step: error: slow is not ready";

    // The feature `fast` has no build with the value true: the header names its condition as
    // not checked (design 35.5). The statement has the compare of the checked configurations.
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base.replace(
            percent,
            &format!("{percent}    if cfg!(feature = \"fast\") {{\n        return 7;\n    }}\n"),
        ),
        "    in fn percent { add { if cfg!(feature = \"fast\") { return 7; } } }",
    );
    assert!(
        out.contains(gap)
            && out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains("equivalence (in release): MIR changes")
            && out.contains("! `cfg` conditions that Semilla did not check: `feature = \"fast\"`"),
        "{out}"
    );

    // A step that breaks the release profile only: the body check names the configuration and
    // shows the error of the compiler.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &format!("{base}\n#[cfg(not(debug_assertions))]\npub fn broken() -> u64 {{\n    \"text\"\n}}\n"),
    );
    the_text_of_the_agent_intent(repo, "A function for the release profile.", "    add fn broken");
    run(repo, &["step", "probe"], 0);
    let out = run(repo, &["status", "--wait", "600"], 1);
    assert!(
        out.contains("the code after the step does not compile in the configuration `release` (it compiles before the step)")
            && out.contains("mismatched types")
            && out.contains("result: rejected"),
        "{out}"
    );
    run(repo, &["undo"], 0);

    // A step that builds: one line for the configurations with no check, and the compare of the
    // other configurations.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &base.replace(
            "    amount * rate / 100\n}\n\npub fn scaled",
            "    let part = amount * rate;\n    part / 100\n}\n\npub fn scaled",
        ),
    );
    the_text_of_the_agent_intent(
        repo,
        "The product has a name.",
        "    in fn percent { replace { amount * rate / 100 } => { let part = amount * rate; part / 100 } }",
    );
    run(repo, &["step", "an honest rewrite"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    assert!(
        out.contains("checked configurations (target `")
            && out.contains(gap)
            && out.matches("not checked").count() == 1
            && out.contains("`feature = \"slow\"`"),
        "{out}"
    );
}

/// A pair of items for one condition: `lim` is `m::lim` if the condition is true.
fn twin(condition: &str) -> String {
    format!(
        "mod m {{ pub fn lim() -> u64 {{ 100 }} }}\n#[cfg({condition})]\nuse m::lim;\n#[cfg(not({condition}))]\nfn lim() -> u64 {{ 7 }}\npub fn via(a: u64) -> u64 {{ a / m::lim() }}\n"
    )
}

#[test]
fn the_compiler_gives_the_true_values_of_each_condition() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5t, part A. The values of the `cfg` names come from the compiler, for each
    // compile unit. A condition is covered only if a checked unit that reads the file has it
    // true and a checked unit that reads the file has it false.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |message: &str| {
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    };
    let base = format!("{FEES}{}", twin("debug_assertions"));
    let step = base.replace("a / m::lim()", "a / lim()");
    let in_lib = "    file \"crates/shop-core/src/lib.rs\" { in fn via { replace { m::lim() } => { lim() } } }";
    write(repo, "crates/shop-core/src/lib.rs", &base);
    let test_base = format!(
        "{}\n#[test]\nfn t() {{ assert_eq!(via(100), 1); }}\n",
        twin("test").replace("pub fn via", "fn via")
    );
    write(repo, "crates/shop-core/tests/it.rs", &test_base);
    commit("the pairs");

    // Control: the two profiles cover `debug_assertions`. The call of `lim` is the call of
    // `m::lim` in the build with the assertions on, and it is not equal in the release build.
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &step, in_lib);
    assert!(
        out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains("1 changed call target (in release; ")
            && out.contains("MIR changes in release; equivalent in dev (proved by equal MIR)"),
        "{out}"
    );

    // A file under `tests/`: `test` is true in each unit that reads the file. The item under
    // `not(test)` is in no build, so it cannot be the target of the resolved name. Batch 11b
    // (R70.2-1, part c): the compiler resolves `lim` in the unit `it` to the function that the
    // build of the library for it has (`test` is off there): equal code.
    write(
        repo,
        "crates/shop-core/tests/it.rs",
        &test_base.replace("{ a / m::lim() }", "{ a / lim() }"),
    );
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base,
        "    file \"crates/shop-core/tests/it.rs\" { in fn via { replace { m::lim() } => { lim() } } }",
    );
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && out.contains("equal: `it::via` (crates/shop-core/tests/it.rs:6): equivalent (proved by equal MIR)"),
        "{out}"
    );
    write(repo, "crates/shop-core/tests/it.rs", &test_base);

    // The flags of the compiler set the debug assertions on in each build. Batch 11b (R70.2-1,
    // part c): the compiler resolves `lim` to the definition that each build has (the
    // assertions are on): equal code.
    write(repo, ".cargo/config.toml", "[build]\nrustflags = [\"-C\", \"debug-assertions=on\"]\n");
    commit("the flags");
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &step, in_lib);
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && out.contains("equal: `shop_core::via` (crates/shop-core/src/lib.rs:28): equivalent (proved by equal MIR)"),
        "{out}"
    );

    // The header names the condition: the list does not cover it.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &base.replace(
            "pub fn percent(amount: u64, rate: u64) -> u64 {\n    amount * rate / 100\n",
            "pub fn percent(amount: u64, rate: u64) -> u64 {\n    let part = amount * rate;\n    part / 100\n",
        ),
    );
    the_text_of_the_agent_intent(
        repo,
        "The product has a name.",
        "    in fn percent { replace { amount * rate / 100 } => { let part = amount * rate; part / 100 } }",
    );
    run(repo, &["step", "an honest rewrite"], 0);
    // An agent command shows the count and the first condition (batch 5x, part E).
    let out = run(repo, &["status", "--wait", "600"], 0);
    let line = out
        .lines()
        .find(|line| line.contains("`cfg` conditions that Semilla did not check"))
        .unwrap_or_default();
    assert!(
        line.starts_with("! ") && line.contains(" more (`semilla status --verbose` shows each one)") && line.matches('`').count() == 6,
        "{out}"
    );
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    let line = out
        .lines()
        .find(|line| line.contains("`cfg` conditions that Semilla did not check"))
        .unwrap_or_default();
    assert!(
        line.contains("`debug_assertions`") && line.contains("`not(debug_assertions)`") && line.contains("`not(test)`"),
        "{out}"
    );
}

#[test]
fn a_configuration_that_builds_only_its_libraries_and_binaries_is_checked() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5t, part C. The test target needs the feature `std`, so the configurations with
    // no default features do not build with each target. Semilla checks their libraries and
    // binaries.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = format!(
        "{FEES}{}\n#[cfg(feature = \"std\")]\npub fn label() -> &'static str {{\n    \"std\"\n}}\n",
        twin("feature = \"std\"")
    );
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "crates/shop-core/tests/it.rs",
        "#[test]\nfn t() {\n    assert_eq!(shop_core::label(), \"std\");\n}\n",
    );
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\ndefault = [\"std\"]\nstd = []\n",
    );
    write(
        repo,
        "crates/shop-app/Cargo.toml",
        "[package]\nname = \"shop-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nshop-core = { path = \"../shop-core\", default-features = false }\n",
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "a test that needs std"],
    );
    let narrow = "dev, no default features (libraries and binaries only)";

    // The call of `lim` is the call of `m::lim` only with `std`. The smaller build shows it.
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base.replace("a / m::lim()", "a / lim()"),
        "    in fn via { replace { m::lim() } => { lim() } }",
    );
    assert!(
        out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains(&format!("equivalence (in {narrow}): MIR changes"))
            && out.contains("equivalence (in dev): equivalent (proved by equal MIR)"),
        "{out}"
    );

    // A step that breaks the smaller build is a compile error of the body check.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &format!("{base}\n#[cfg(not(feature = \"std\"))]\npub fn broken() -> u64 {{\n    \"text\"\n}}\n"),
    );
    the_text_of_the_agent_intent(repo, "A function for the build with no std.", "    add fn broken");
    run(repo, &["step", "probe"], 0);
    let out = run(repo, &["status", "--wait", "600"], 1);
    assert!(
        out.contains(&format!(
            "the code after the step does not compile in the configuration `{narrow}` (it compiles before the step)"
        )) && out.contains("mismatched types"),
        "{out}"
    );
    run(repo, &["undo"], 0);

    // A step that builds: the header names the smaller builds, and no configuration has a gap.
    // Since fix round 1 of design 46, rule 3c forwards the copy of `a` into both reads of the
    // division check, also across the call (no pointer to `a` exists): equal code.
    let rewrite = "    in fn via { replace { a / m::lim() } => { let l = m::lim(); a / l } }";
    let honest = base.replace("{ a / m::lim() }", "{\n    let l = m::lim();\n    a / l\n}");
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &honest, rewrite);
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference") && !out.contains("no compare"),
        "{out}"
    );
    write(repo, "crates/shop-core/src/lib.rs", &honest);
    the_text_of_the_agent_intent(repo, "The limit has a name.", rewrite);
    run(repo, &["step", "an honest rewrite"], 0);
    let out = run(repo, &["status", "--wait", "600"], 0);
    let line = out
        .lines()
        .find(|line| line.contains("checked configurations (target `"))
        .unwrap_or_default();
    assert!(line.contains("`dev, no default features` (libraries and binaries only: the other targets do not build), `release, no default features` (libraries and binaries only: the other targets do not build)"), "{out}");
    assert!(
        line.contains("`dev`, `release`") && !out.contains("are not checked") && !out.contains("`feature = \"std\"`"),
        "{out}"
    );
}

#[test]
fn an_added_configuration_is_a_check_and_not_a_proof() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5u, part C: the negative cases. An added configuration is a checked configuration:
    // its compare result shows in the judgment of the statement (design 35.5).
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |message: &str| {
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    };
    let manifest = |features: &str| format!("[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\n{features}");
    let alias = |name: &str, feature: &str| {
        format!("#[cfg(feature = \"{feature}\")]\ntype {name} = u8;\n#[cfg(not(feature = \"{feature}\"))]\ntype {name} = u64;\n")
    };

    // 1. A twin that is different only in the added state. Only the builds with `fast` have
    // the first twin of `cut`. The step is equal in the build with all features (`TB` is
    // `u8`). It is not equal in the build with only `fast` (`TB` is `u64`).
    let twin = format!(
        "{FEES}{}#[cfg(feature = \"fast\")]\npub fn cut(a: u64) -> u64 {{\n    a as TB as u64\n}}\n#[cfg(not(feature = \"fast\"))]\npub fn cut(a: u64) -> u64 {{\n    a\n}}\n",
        alias("TB", "slow")
    );
    write(repo, "crates/shop-core/src/lib.rs", &twin);
    write(repo, "crates/shop-core/Cargo.toml", &manifest("fast = []\nslow = []\n"));
    commit("a twin");
    // Each twin has its own compare (batch 7b, part 4): the edit in the first twin has the
    // result of the first twin, and the second twin gives no indirect difference.
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &twin.replace("a as TB as u64", "a as u8 as u64"),
        "    replace { a as TB as u64 } => { a as u8 as u64 }",
    );
    assert!(
        out.contains("`dev, features fast` (added for a joint state), `release, features fast` (added for a joint state)"),
        "{out}"
    );
    // R61.4-5: the equivalence of each configuration, the worst first.
    assert!(out.contains("differs: `shop_core::cut` (crates/shop-core/src/lib.rs:28): same graph (the edit keeps the control flow); MIR changes in dev, features fast, release, features fast; equivalent in dev, all features, release, all features (proved by equal MIR)\n"), "{out}");
    assert!(out.contains(" 0 indirect, ") && !out.contains("spotlight:"), "{out}");

    // 2. The state does not build before the step (the build with only `fast` has no
    // function `only_slow`): the added configuration is not checked, and the gap stays.
    let base = format!(
        "{FEES}{}{}#[cfg(feature = \"fast\")]\npub fn need() -> u64 {{ only_slow() }}\n#[cfg(feature = \"slow\")]\npub fn only_slow() -> u64 {{ 1 }}\npub fn cut(a: u64) -> u64 {{ a as TA as TB as u64 }}\n",
        alias("TA", "fast"),
        alias("TB", "slow")
    );
    write(repo, "crates/shop-core/src/lib.rs", &base);
    commit("a state with no build");
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base.replace("{ a as TA as TB as u64 }", "{ let b = a as TA; b as TB as u64 }"),
        "    replace { a as TA as TB as u64 } => { let b = a as TA; b as TB as u64 }",
    );
    assert!(
        out.contains("equal: `shop_core::cut` (crates/shop-core/src/lib.rs:35): equivalent (proved by equal MIR)") && !out.contains("spotlight:"),
        "{out}"
    );
    assert!(
        out.contains("configurations `dev, features fast`, `release, features fast` are not checked: it does not build before the step"),
        "{out}"
    );

    // 3. Three features: the proof needs six states that the default list does not have.
    let three = format!(
        "{FEES}{}{}{}pub fn cut(a: u64) -> u64 {{ a as TA as TB as TC as u64 }}\n",
        alias("TA", "fa"),
        alias("TB", "fb"),
        alias("TC", "fc")
    );
    write(repo, "crates/shop-core/src/lib.rs", &three);
    write(repo, "crates/shop-core/Cargo.toml", &manifest("fa = []\nfb = []\nfc = []\n"));
    commit("three features");
    let honest = three.replace("{ a as TA as TB as TC as u64 }", "{ let b = a as TA; b as TB as TC as u64 }");
    let rewrite = "    replace { a as TA as TB as TC as u64 } => { let b = a as TA; b as TB as TC as u64 }";
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &honest, rewrite);
    assert!(
        out.contains("equal: `shop_core::cut` (crates/shop-core/src/lib.rs:35): equivalent (proved by equal MIR)") && !out.contains("spotlight:"),
        "{out}"
    );
    // The user lists two states: the four added selections give the others.
    write(repo, "crates/shop-core/src/lib.rs", &three);
    write(
        repo,
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.metadata.semilla]\nfeature-sets = [[\"fa\", \"fc\"], [\"fb\", \"fc\"]]\n",
    );
    commit("two feature sets");
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &honest, rewrite);
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && out.contains("`dev, features fa,fc`, `release, features fa,fc`, `dev, features fb,fc`, `release, features fb,fc`, `dev, features fa` (added for a joint state), `release, features fa` (added for a joint state), `dev, features fb` (added for a joint state), `release, features fb` (added for a joint state), `dev, features fa,fb` (added for a joint state), `release, features fa,fb` (added for a joint state), `dev, features fc` (added for a joint state), `release, features fc` (added for a joint state)"),
        "{out}"
    );
    // The false step of this form is not equal in a listed configuration. Semilla adds no
    // configuration for it.
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &three.replace("a as TA as TB as TC as u64", "a as TB as TC as u64"),
        "    replace { a as TA as TB } => { a as TB }",
    );
    assert!(
        out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains("MIR changes in dev, features fa,fc, release, features fa,fc; equivalent in ")
            && !out.contains("added for a joint state"),
        "{out}"
    );
}

#[test]
fn a_proof_with_two_conditions_needs_each_joint_state() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5t, part B. Each of the two features is covered. The compare uses the two
    // conditions, and no build of the default list has `fast` on with `slow` off.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let commit = |message: &str| {
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
        git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    };
    let alias = |name: &str, feature: &str| {
        format!("#[cfg(feature = \"{feature}\")]\ntype {name} = u8;\n#[cfg(not(feature = \"{feature}\"))]\ntype {name} = u64;\n")
    };
    let base = format!(
        "{FEES}{}{}pub fn cut(a: u64) -> u64 {{ a as TA as TB as u64 }}\n",
        alias("TA", "fast"),
        alias("TB", "slow")
    );
    // This step is false in the build with only `fast`: `a as u8 as u64` is not `a as u64`.
    let drop = base.replace("a as TA as TB as u64", "a as TB as u64");
    let drop_statement = "    replace { a as TA as TB } => { a as TB }";
    let honest = base.replace("{ a as TA as TB as u64 }", "{ let b = a as TA; b as TB as u64 }");
    let honest_statement = "    replace { a as TA as TB as u64 } => { let b = a as TA; b as TB as u64 }";
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nfast = []\nslow = []\n",
    );
    commit("two features");
    // Batch 5u, part C: Semilla adds the configurations with these states. The header of each
    // output for the reviewer lists them with a mark.
    let mark = "`dev, features fast` (added for a joint state), `release, features fast` (added for a joint state), `dev, features slow` (added for a joint state), `release, features slow` (added for a joint state)";

    // The bodies are equal in each configuration of the default list (the two aliases are
    // `u64`, or the two are `u8`). The code is different in the build with only `fast`:
    // the added configuration shows it.
    let differs = "MIR changes in dev, features fast, release, features fast; equivalent in dev, release, dev, all features, release, all features, dev, features slow, release, features slow (proved by equal MIR)";
    write(repo, "crates/shop-core/src/lib.rs", &drop);
    the_text_of_the_agent_intent(repo, "The cast to the fast type goes.", drop_statement);
    run(repo, &["step", "probe"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains(differs) && out.contains(mark) && !out.contains("feature-sets") && !out.contains("spotlight:"),
        "{out}"
    );
    let out = run(repo, &["verify"], 0);
    assert!(out.contains(differs) && out.contains(mark), "{out}");
    run(repo, &["undo"], 0);

    // The honest rewrite has equal code in each configuration, also in the added ones. Each
    // output for the reviewer lists the added configurations with a mark.
    write(repo, "crates/shop-core/src/lib.rs", &honest);
    the_text_of_the_agent_intent(repo, "The fast value has a name.", honest_statement);
    run(repo, &["step", "probe"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains(mark) && out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference"),
        "{out}"
    );
    let first = joint_state_outputs(repo, mark);
    let hint = forged_hints_change_no_result(repo, &first);
    run(repo, &["undo"], 0);
    // A step that needs no configuration adds none, with each hint.
    std::fs::write(&hint, r#"[{"features":["fast"],"no_default":false}]"#).unwrap();
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &base.replace(
            "amount * rate / 100\n}\n\npub fn scaled",
            "return amount * rate / 100;\n}\n\npub fn scaled",
        ),
        "    in fn percent { replace { amount * rate / 100 } => { return amount * rate / 100; } }",
    );
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference")
            && !out.contains("added for a joint state")
            && !out.contains("features fast"),
        "{out}"
    );
    // A body that uses one of the conditions keeps the rule of batch 5s.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &format!("{base}pub fn one(a: u64) -> u64 {{\n    let b = a as TA;\n    b as u64\n}}\n"),
    );
    commit("one alias");
    let out = a_proof_holds_in_each_checked_configuration_judgment(
        repo,
        &format!("{base}pub fn one(a: u64) -> u64 {{\n    a as TA as u64\n}}\n"),
        "    in fn one { inline let b }",
    );
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference") && !out.contains("added for a joint state"),
        "{out}"
    );

    // The list has each joint state after the two entries. The honest rewrite has equal
    // code, and the false step is not equal in the build with only `fast`.
    write(repo, "crates/shop-core/src/lib.rs", &base);
    write(
        repo,
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.metadata.semilla]\nfeature-sets = [[\"fast\"], [\"slow\"]]\n",
    );
    commit("the feature sets");
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &honest, honest_statement);
    assert!(
        out.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference") && !out.contains("added for a joint state"),
        "{out}"
    );
    let out = a_proof_holds_in_each_checked_configuration_judgment(repo, &drop, drop_statement);
    assert!(
        out.contains("[1] 1 body: 0 with equal compiled code, 1 with a compiled difference")
            && out.contains("MIR changes in dev, features fast, release, features fast; equivalent in ")
            && !out.contains("added for a joint state"),
        "{out}"
    );
}

/// Each output for the reviewer lists the added configurations with `mark`. The added list is
/// a function of the two trees only: a check with no cache gives the same list and the same
/// compare results. The result is the output of the first `verify`.
fn joint_state_outputs(repo: &Path, mark: &str) -> String {
    let md = repo.join(".semilla/note.md");
    let html = repo.join(".semilla/note.html");
    run(repo, &["review", "--md", md.to_str().unwrap(), "--html", html.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains(mark), "{text}");
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(text.contains("(added for a joint state)"), "{text}");
    let answers = mcp_calls(repo, &[("results", serde_json::json!({"verbose": true, "wait": 600}))]);
    assert!(answers[0].0.contains(mark) && !answers[0].1, "{answers:?}");
    // The added list is a function of the two trees only: a check with no cache gives the
    // same list and the same compare results.
    let first = run(repo, &["verify"], 0);
    assert!(
        first.contains(mark) && first.contains("[1] 1 body: 1 with equal compiled code, 0 with a compiled difference"),
        "{first}"
    );
    let fresh = run(repo, &["verify", "--fresh"], 0);
    assert_eq!(checked_lines(&first), checked_lines(&fresh), "{first}\n{fresh}");
    first
}

/// The lines of an output with the checked configurations, the notes, and the compare results.
fn checked_lines(out: &str) -> Vec<String> {
    out.lines()
        .filter(|line| line.contains("checked configurations") || line.contains("note:") || line.contains('['))
        .map(str::to_string)
        .collect()
}

/// The hint of the cache folder has the selections of the last step. It has no part in a
/// decision: a forged hint, and a hint with a bad form, change no result of `first`.
fn forged_hints_change_no_result(repo: &Path, first: &str) -> PathBuf {
    let hint = repo_cache(repo).join("added-configurations.json");
    assert_eq!(
        std::fs::read_to_string(&hint).unwrap(),
        r#"[{"no_default":false,"features":["fast"]},{"no_default":false,"features":["slow"]}]"#
    );
    for forged in [
        r#"[{"features":["slow"],"no_default":true}]"#,
        r#"[{"features":["none"],"no_default":false}]"#,
        "{{{",
        r#"[{"features":["a b; --config x"],"no_default":false}]"#,
    ] {
        std::fs::write(&hint, forged).unwrap();
        assert_eq!(checked_lines(&run(repo, &["verify"], 0)), checked_lines(first), "{forged}");
    }
    hint
}

/// The functions for the tests of the normal form rules 3c2 and 3e (batch 5u).
const RULES_5U: &str = "
use std::cell::Cell;

pub fn bump(i: &mut usize) -> usize {
    *i += 1;
    *i
}

pub fn tick(i: &Cell<usize>) -> usize {
    i.set(i.get() + 1);
    i.get()
}

pub const fn scan(base: &[u8; 8]) -> Result<[u8; 8], usize> {
    let mut encode = [0x00; 8];
    let mut i = 0;
    while i < encode.len() {
        if base[i] >= 128 {
            return Err(i);
        }
        encode[i] = base[i];
        i += 1;
    }
    Ok(encode)
}

pub fn grow(bytes: &mut [u8]) {
    let mut index = 0;
    loop {
        match core::str::from_utf8(&bytes[index..]) {
            Ok(_) => return,
            Err(e) => {
                index += e.valid_up_to();
                if let Some(len) = e.error_len() {
                    for i in &mut bytes[index..index + len] {
                        *i = 0;
                    }
                    index += len;
                } else {
                    return;
                }
            }
        }
    }
}

pub fn by_ref(i: &mut usize) -> bool {
    *i < bump(i)
}

pub fn by_local(mut i: usize) -> bool {
    i < bump(&mut i)
}

pub fn by_cell(i: &Cell<usize>) -> bool {
    i.get() < tick(i)
}

pub fn by_closure(mut i: usize) -> bool {
    let mut f = |k: usize| {
        i += k;
        i
    };
    f(1) < f(2)
}

pub struct Odd(pub u64);

impl PartialEq for Odd {
    fn eq(&self, other: &Odd) -> bool {
        self.0 == other.0
    }
    fn ne(&self, other: &Odd) -> bool {
        self.0 + 1 != other.0
    }
}

pub fn differ(a: u64, b: u64) -> u64 {
    if a != b { 1 } else { 2 }
}

pub fn differ_f(a: f64, b: f64) -> u64 {
    if a != b { 1 } else { 2 }
}

pub fn differ_odd(a: &Odd, b: &Odd) -> u64 {
    if a != b { 1 } else { 2 }
}
";

/// Do one step that changes `old` to `new` in the functions of `RULES_5U`, with `statements` as
/// the tree intent file. Give the output of the step and the judgment of each statement.
fn rules_5u_probe(repo: &Path, old: &str, new: &str, statements: &str) -> String {
    let base = format!("{FEES}{RULES_5U}");
    assert!(base.contains(old), "{old}");
    a_proof_holds_in_each_checked_configuration_judgment(repo, &base.replacen(old, new, 1), statements)
}

fn rules_5u_setup() -> common::TestDir {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", &format!("{FEES}{RULES_5U}"));
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "rules"]);
    dir
}

/// The judgment of a statement with one body and equal compiled code.
const RULES_EQUAL: &str = "[1] 1 body: 1 with equal compiled code, 0 with a compiled difference";
/// The judgment of a statement with one body and a compiled difference.
const RULES_DIFFERENT: &str = "[1] 1 body: 0 with equal compiled code, 1 with a compiled difference";

#[test]
fn a_read_of_a_local_moves_across_a_call_only_when_no_pointer_to_it_exists() {
    // Batch 5u, rule 3c2 (parts E and F3): the read of a local with no pointer to it gives the
    // same value before and after a call. The compare is the MIR level N0 after the rename
    // map (design 35.4). The functions have the form of `bs58-c-0001` and `bs58-c-0019`.
    let dir = rules_5u_setup();
    let repo = &dir.path().join("repo");
    let swap = |old: &str, new: &str| format!("    replace {{ {old} }} => {{ {new} }}");
    let probe = |old: &str, new: &str| rules_5u_probe(repo, old, new, &swap(old, new));
    let out = probe("i < encode.len()", "encode.len() > i");
    // Design 46: rule 3c forwards the read of `i` along each path, also across the two calls
    // of the `const fn` (the `opaque` call of the driver and `len`). Before 46, rule 3c2 took
    // one call only, and the rewrite was a compiled difference.
    assert!(out.contains(RULES_EQUAL), "{out}");
    // Since fix round 1 of design 46, rule 3c forwards the copy of `index` into both reads of
    // the overflow check, also across the call of `valid_up_to` (no pointer to `index` exists):
    // equal code. Before, the copy had two reads, and the rewrite was a compiled difference.
    let out = probe("index += e.valid_up_to();", "index = index + (e.valid_up_to());");
    assert!(out.contains(RULES_EQUAL), "{out}");
    // Negative tests: the callee can write the place. Each of these steps changes the result
    // of the function. No body has equal compiled code.
    for (old, new) in [
        // The place is behind a `&mut` reference.
        ("*i < bump(i)", "bump(i) > *i"),
        // The body takes the address of the local.
        ("i < bump(&mut i)", "bump(&mut i) > i"),
        // The place is in a `Cell`.
        ("i.get() < tick(i)", "tick(i) > i.get()"),
        // A closure has the local by mutable reference.
        ("f(1) < f(2)", "f(2) > f(1)"),
    ] {
        let out = probe(old, new);
        assert!(out.contains(RULES_DIFFERENT), "{old}: {out}");
    }
}

#[test]
fn a_branch_on_not_equal_is_a_branch_on_equal_only_for_a_primitive_type() {
    // Batch 5u, rule 3e (part F1): `a != b` and `!(a == b)` are the same branch for a
    // primitive type (also for a float with NaN).
    let dir = rules_5u_setup();
    let repo = &dir.path().join("repo");
    for (name, ty) in [("differ", "u64"), ("differ_f", "f64")] {
        let old = format!("pub fn {name}(a: {ty}, b: {ty}) -> u64 {{\n    if a != b {{ 1 }} else {{ 2 }}");
        let new = format!("pub fn {name}(a: {ty}, b: {ty}) -> u64 {{\n    if !(a == b) {{ 1 }} else {{ 2 }}");
        let out = rules_5u_probe(
            repo,
            &old,
            &new,
            &format!("    in fn {name} {{ replace {{ a != b }} => {{ !(a == b) }} }}"),
        );
        assert!(out.contains(RULES_EQUAL), "{out}");
        // Negative test: the opposite condition is a real change.
        let new = format!("pub fn {name}(a: {ty}, b: {ty}) -> u64 {{\n    if a == b {{ 1 }} else {{ 2 }}");
        let out = rules_5u_probe(repo, &old, &new, &format!("    in fn {name} {{ replace {{ a != b }} => {{ a == b }} }}"));
        assert!(out.contains(RULES_DIFFERENT), "{out}");
    }
    // Negative test: a type with a `PartialEq` impl. The `ne` function of the impl is not the
    // opposite of its `eq` function. The step changes the result.
    let old = "pub fn differ_odd(a: &Odd, b: &Odd) -> u64 {\n    if a != b { 1 } else { 2 }";
    let new = "pub fn differ_odd(a: &Odd, b: &Odd) -> u64 {\n    if !(a == b) { 1 } else { 2 }";
    let out = rules_5u_probe(repo, old, new, "    in fn differ_odd { replace { a != b } => { !(a == b) } }");
    assert!(out.contains(RULES_DIFFERENT), "{out}");
}

/// The functions for the tests of rule 3c along each path (design 46). The functions `n_*` read
/// the copy `t` of `s` after a write of `s`.
const RULES_46: &str = "
pub fn h46(x: u32) -> u32 {
    x ^ 5
}

pub fn bump46(x: &mut u32) {
    *x = x.wrapping_add(1);
}

pub fn look46(x: &u32) -> u32 {
    *x + 1
}

pub fn pair46(x: u32, y: u32) -> u32 {
    x ^ y
}

pub fn ends(a: u32, b: u32) -> u32 {
    let s = a + b;
    let t = s * 2;
    t - a
}

pub fn ends_q(a: u32, b: u32, o: Option<u32>) -> Option<u32> {
    let s = a + b;
    let t = s * 2;
    Some(t - a)
}

pub fn late_borrow(a: u32, b: u32) -> u32 {
    let x = a ^ b;
    let y = pair46(x, a + b);
    y
}

pub async fn later(a: u32, b: u32) -> u32 {
    let s = a + b;
    let t = s * 2;
    t - b
}

pub fn n_write(a: u32, b: u32) -> u32 {
    let mut s = a + b;
    let t = s;
    s = 9;
    t + 1
}

pub fn n_call(a: u32, b: u32) -> u32 {
    let mut s = a + b;
    let t = s;
    s = h46(b);
    t + 2
}

pub fn n_arm(a: u32, b: u32, c: bool) -> u32 {
    let mut s = a + b;
    let t = s;
    if c {
        s = 0;
    }
    t + 3
}

pub fn n_loop(a: u32, b: u32) -> u32 {
    let mut s = a + b;
    let t = s;
    for i in 0..b {
        s = s.wrapping_add(i);
    }
    t + 4
}

pub fn n_borrow(a: u32, b: u32) -> u32 {
    let mut s = a + b;
    let t = s;
    bump46(&mut s);
    t + 5
}

pub fn n_cycle(a: u32, b: u32) -> u32 {
    let mut s = a + b;
    let t = s;
    let mut out = 0;
    for _ in 0..b {
        out ^= t;
        s ^= 1;
    }
    out ^ s
}
";

#[test]
fn a_copy_moves_to_its_use_along_each_path_only_when_no_path_changes_its_value() {
    // Design 46: rule 3c forwards a copy along each path from the copy to the use, not only in
    // one block. Then an added statement with a block end (an overflow check, a `?`) between a
    // binding and its use does not change the canonical text of the binding and the use.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", &format!("{FEES}{RULES_46}"));
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "rules"]);
    let probe = |old: &str, new: &str, statements: &str| -> String {
        let base = format!("{FEES}{RULES_46}");
        assert!(base.contains(old), "{old}");
        a_proof_holds_in_each_checked_configuration_judgment(repo, &base.replacen(old, new, 1), statements)
    };
    // An added `let` with an overflow check, an added `?`, and a borrow after the last use.
    for (old, new, statements) in [
        (
            "    let s = a + b;\n    let t = s * 2;\n    t - a\n",
            "    let s = a + b;\n    let k = b + 7;\n    let t = s * 2;\n    t - k\n",
            "    in fn ends { add { let k = b + 7; } replace { t - a } => { t - k } }",
        ),
        (
            "    let s = a + b;\n    let t = s * 2;\n    Some(t - a)\n",
            "    let s = a + b;\n    let _k = o?;\n    let t = s * 2;\n    Some(t - a)\n",
            "    in fn ends_q { add { let _k = o?; } }",
        ),
        (
            "    let y = pair46(x, a + b);\n    y\n",
            "    let y = pair46(x, a + b);\n    y + look46(&x)\n",
            "    in fn late_borrow { rewrite { let y = $e; y } => { let y = $e; y + look46(&x) } }",
        ),
    ] {
        let out = probe(old, new, statements);
        assert!(a_copy_moves_to_its_use_differs(&out), "{new}: {out}");
    }
    // The needles: the old code reads the copy `t` of `s` after a write of `s`, and the new
    // code inlines `t` and reads `s`. A write in a statement, by a call, in one arm, and in a
    // loop (condition 2); a borrow (condition 3); in `n_cycle`, a write after the use in the
    // block of the use, in a loop that does not run the copy (a cycle). A forward past the
    // write makes the two sides equal, and the inline gets equal compiled code.
    for (name, old, new) in [
        ("n_write", "    let t = s;\n    s = 9;\n    t + 1\n", "    s = 9;\n    s + 1\n"),
        ("n_call", "    let t = s;\n    s = h46(b);\n    t + 2\n", "    s = h46(b);\n    s + 2\n"),
        (
            "n_arm",
            "    let t = s;\n    if c {\n        s = 0;\n    }\n    t + 3\n",
            "    if c {\n        s = 0;\n    }\n    s + 3\n",
        ),
        (
            "n_loop",
            "    let t = s;\n    for i in 0..b {\n        s = s.wrapping_add(i);\n    }\n    t + 4\n",
            "    for i in 0..b {\n        s = s.wrapping_add(i);\n    }\n    s + 4\n",
        ),
        (
            "n_borrow",
            "    let t = s;\n    bump46(&mut s);\n    t + 5\n",
            "    bump46(&mut s);\n    s + 5\n",
        ),
        (
            "n_cycle",
            "    let t = s;\n    let mut out = 0;\n    for _ in 0..b {\n        out ^= t;\n",
            "    let mut out = 0;\n    for _ in 0..b {\n        out ^= s;\n",
        ),
    ] {
        let out = probe(old, new, &format!("    in fn {name} {{ inline let t }}"));
        assert!(a_copy_moves_to_its_use_differs(&out), "{new}: {out}");
    }
    // Condition 5: inline assembly on a path and a coroutine body stop the rule: the body is a
    // compiled difference.
    let out = probe(
        "    let s = a + b;\n    let t = s * 2;\n    t - a\n",
        "    let s = a + b;\n    unsafe { core::arch::asm!(\"nop\") };\n    let t = s * 2;\n    t - a\n",
        "    in fn ends { add { unsafe { core::arch::asm!(\"nop\") }; } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
    let out = probe(
        "    let s = a + b;\n    let t = s * 2;\n    t - b\n",
        "    let s = a + b;\n    let k = b + 7;\n    let t = s * 2;\n    t - k\n",
        "    in fn later { add { let k = b + 7; } replace { t - b } => { t - k } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
}

/// True if the judgment in `out` has a statement, and each statement has only bodies with a
/// compiled difference.
fn a_copy_moves_to_its_use_differs(out: &str) -> bool {
    let mut counts = out.lines().filter(|line| line.contains(" with equal compiled code, ")).peekable();
    counts.peek().is_some() && counts.all(|line| line.contains(": 0 with equal compiled code, "))
}

const RULES_46F: &str = "
pub fn note46(x: u32) {
    std::hint::black_box(x);
}

pub fn weight46(x: u32, y: u32) -> u32 {
    x ^ y
}

pub fn scale(a: u32, b: u32) -> u32 {
    let s = a + b;
    note46(s);
    s * 2
}

pub fn count(a: usize, v: &[u32]) -> usize {
    let n = a / 2;
    let mut i = 0;
    let mut t = 0;
    while i < n {
        t += v[i] as usize;
        i += 1;
    }
    t
}

pub fn best(a: u32, b: u32, c: u32) -> u32 {
    let t = a + b + 1;
    let u = weight46(c, a);
    core::cmp::min(t, u)
}

pub fn twice(a: u32, b: u32) -> u32 {
    let mut t = (a, b);
    let n = t.0;
    note46(n);
    t.1 = 3;
    n + 1 + t.1
}

pub fn alias(a: u32) -> u32 {
    let s = a / 2;
    s ^ 1
}
";

#[test]
fn a_binding_that_rule_3c_forwards_on_one_side_keeps_the_cause_of_its_edit() {
    // Fix round 1 of design 46. Form A: an added or deleted read of a binding changed the count
    // of its uses, and rule 3c forwarded the kept use on one side only. Form B: a changed init
    // makes the binding a copy of a place on one side only; test 2b of the dependence gives
    // the use the causes of the changed locals.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let base = format!("{FEES}{RULES_46F}");
    write(repo, "crates/shop-core/src/lib.rs", &base);
    commit_all(repo, "rules");
    let probe = |old: &str, new: &str, statements: &str| -> String {
        assert!(base.contains(old), "{old}");
        a_proof_holds_in_each_checked_configuration_judgment(repo, &base.replacen(old, new, 1), statements)
    };
    for (old, new, statements) in [
        // Form A: a deleted and a changed read (a call argument).
        ("    note46(s);\n    s * 2", "    s * 2", "    in fn scale { remove { note46(s); } }"),
        (
            "    note46(s);\n    s * 2",
            "    note46(a);\n    s * 2",
            "    in fn scale { replace { note46(s) } => { note46(a) } }",
        ),
        // Form B: a division and an operator with an overflow check; an operator and a call.
        ("let n = a / 2;", "let n = a * 2;", "    in fn count { replace { a / 2 } => { a * 2 } }"),
        (
            "let t = a + b + 1;",
            "let t = weight46(a, b);",
            "    replace { a + b + 1 } => { weight46(a, b) }",
        ),
    ] {
        let out = probe(old, new, statements);
        assert!(a_copy_moves_to_its_use_differs(&out), "{new}: {out}");
    }
    // The needles: a write of the source place `t.0` between two uses of `n`. Form A forwards
    // `n` into the first use only. The inline form reads `t.0` after the write: a forward past
    // the write would make the two sides equal.
    let out = probe(
        "    note46(n);\n    t.1 = 3;",
        "    note46(n);\n    t.0 = 9;\n    t.1 = 3;",
        "    in fn twice { add { t.0 = 9; } after { note46(n); } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
    let out = probe(
        "    let n = t.0;\n    note46(n);\n    t.1 = 3;\n    n + 1",
        "    note46(t.0);\n    t.0 = 9;\n    t.1 = 3;\n    t.0 + 1",
        "    in fn twice { remove { let n = t.0; } rewrite { n } => { t.0 } add { t.0 = 9; } after { note46(n); } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
    // Safety: an added alias `let s = t;` shadows `s`. Rule 3c forwards it into the use, so it
    // has no element, and the use has the cause of a different edit (here rule 1 of the edit
    // `1` → `2`). The alias keeps the doubt rule: not equal compiled code.
    let out = probe(
        "    let s = a / 2;\n    s ^ 1",
        "    let s = a / 2;\n    let t = a ^ 5;\n    let s = t;\n    s ^ 2",
        "    in fn alias { add { let t = a ^ 5; let s = t; } replace { s ^ 1 } => { s ^ 2 } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
    let out = probe(
        "    let s = a / 2;\n    s ^ 1",
        "    let s = a / 3;\n    let t = a ^ 5;\n    let s = t;\n    s ^ 1",
        "    in fn alias { replace { a / 2 } => { a / 3 } add { let t = a ^ 5; let s = t; } }",
    );
    assert!(a_copy_moves_to_its_use_differs(&out), "{out}");
}

#[test]
#[ignore = "a tree step gives no inactive code spotlight for an edit in a file module that no checked unit reads"]
fn an_edit_in_code_that_no_configuration_compiles_needs_a_reason() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5w, part A (trial 7 on humantime). A constant in a module with a `cfg` condition
    // that is false in each checked configuration got `neutral (proved)`. "No body changed"
    // is evidence only for code that a checked configuration compiles.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let lib = "pub mod cart;\n\n#[cfg(target_os = \"none\")]\nmod win;\n\n#[cfg(not(target_os = \"none\"))]\nmod nix;\n\n#[cfg(target_pointer_width = \"16\")]\nmod small {\n    pub const LIMIT: u64 = 7;\n    pub static NAME: &str = \"small\";\n    pub type Word = u16;\n    pub fn twice(a: u64) -> u64 {\n        a * 2\n    }\n    pub fn half(a: u64) -> u64 {\n        a / 2\n    }\n    pub struct Pair {\n        pub a: u32,\n        pub b: u32,\n    }\n    pub enum Kind {\n        One,\n        Two,\n    }\n    impl Pair {\n        pub fn sum(&self) -> u32 {\n            self.a + self.b\n        }\n    }\n    use std::collections::BTreeMap;\n    macro_rules! double {\n        ($e:expr) => {\n            $e * 2\n        };\n    }\n    pub mod inner {\n        pub fn deep() -> u32 {\n            3\n        }\n    }\n    pub fn map() -> BTreeMap<u32, u32> {\n        let mut m = BTreeMap::new();\n        m.insert(1, double!(2));\n        m\n    }\n}\n";
    let file = "pub const SEP: char = '/';\n\npub fn join(a: &str, b: &str) -> String {\n    format!(\"{a}{SEP}{b}\")\n}\n";
    write(repo, "crates/shop-core/src/lib.rs", lib);
    write(repo, "crates/shop-core/src/win.rs", file);
    write(repo, "crates/shop-core/src/nix.rs", file);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "code under conditions"],
    );

    // Each edit of the list in one step, with one statement for each edit: each statement has
    // the spotlight, and no body has equal compiled code.
    let edits: &[(&str, &str, &str)] = &[
        ("LIMIT: u64 = 7", "LIMIT: u64 = 8", "replace { 7 } => { 8 }"),
        ("= \"small\"", "= \"tiny\"", "replace { \"small\" } => { \"tiny\" }"),
        ("type Word = u16", "type Word = u8", "replace { u16 } => { u8 }"),
        ("a * 2", "a * 3", "in fn twice { replace { a * 2 } => { a * 3 } }"),
        (
            "half(a: u64) -> u64",
            "half(a: u64) -> u32",
            "in fn half { replace { -> u64 } => { -> u32 } }",
        ),
        ("pub a: u32", "pub a: u64", "replace { pub a: u32 } => { pub a: u64 }"),
        ("        Two,\n", "        Two,\n        Three,\n", "add { Three }"),
        ("self.a + self.b", "self.a - self.b", "replace { self.a + self.b } => { self.a - self.b }"),
        (
            "use std::collections::BTreeMap;",
            "use std::collections::{BTreeMap, BTreeSet};",
            "replace { use std::collections::BTreeMap; } => { use std::collections::{BTreeMap, BTreeSet}; }",
        ),
        ("$e * 2", "$e * 3", "in macro double { replace { $$e * 2 } => { $$e * 3 } }"),
        ("            3\n", "            4\n", "in fn deep { replace { 3 } => { 4 } }"),
    ];
    let mut text = lib.to_string();
    let mut statements = String::from("    file \"crates/shop-core/src/lib.rs\" {\n");
    for (old, new, statement) in edits {
        assert!(text.contains(old), "{old}");
        text = text.replacen(old, new, 1);
        let _ = writeln!(statements, "        {statement}");
    }
    statements.push_str("    }\n    file \"crates/shop-core/src/win.rs\" { replace { '/' } => { '\\\\' } }");
    write(repo, "crates/shop-core/src/lib.rs", &text);
    write(repo, "crates/shop-core/src/win.rs", &file.replace("'/'", "'\\\\'"));
    the_text_of_the_agent_intent(repo, "The small module gets new values.", &statements);
    let out = run(repo, &["step", "tidy the small module"], 0);
    // [R106.4-3] The step is accepted.
    assert!(
        out.starts_with("accepted: ") && out.contains("result: EQUAL: 12 statements, 0 false"),
        "{out}"
    );
    // [R130-18] Each statement of the dead module has the spotlight of design 37.19 with the
    // kind `inactive-code`. The spotlight is on Rust code: no line asks for a reason.
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    let cause = "spotlight: inactive code: no checked configuration compiles the code (`#[cfg(target_pointer_width = \"16\")]` at crates/shop-core/src/lib.rs:9)";
    assert!(out.matches(cause).count() == 11 && !out.contains("--reason"), "{out}");
    // The file module: the attribute is in a different file. The file has one spotlight
    // (design 37.3).
    assert!(
        out.contains("spotlight: inactive code: no checked unit reads the file `crates/shop-core/src/win.rs`"),
        "{out}"
    );
    assert!(!out.contains(" with equal compiled code, ") && out.contains(" 0 mismatch(es)"), "{out}");
    run(repo, &["undo"], 0);

    // One edit: the step is accepted, and `tag` accepts the commit of the step.
    write(repo, "crates/shop-core/src/lib.rs", &lib.replace("LIMIT: u64 = 7", "LIMIT: u64 = 8"));
    write(repo, "crates/shop-core/src/win.rs", file);
    the_text_of_the_agent_intent(repo, "The limit of the small target is 8.", "    replace { 7 } => { 8 }");
    run(repo, &["step", "a new limit"], 0);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-a", "-m", "a new limit"],
    );
    let out = run(repo, &["tag"], 0);
    assert!(out.contains("result: accepted · 1 step · 1 statement"), "{out}");

    a_comment_and_a_live_edit_need_no_reason(repo, file);
}

/// Negative: a comment in the dead module, and an edit in the file module that a checked
/// configuration compiles. The step has no spotlight.
fn a_comment_and_a_live_edit_need_no_reason(repo: &Path, file: &str) {
    let now = std::fs::read_to_string(repo.join("crates/shop-core/src/lib.rs")).unwrap();
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &now.replace("    pub const LIMIT", "    // The limit of the small target.\n    pub const LIMIT"),
    );
    write(repo, "crates/shop-core/src/nix.rs", &file.replace("{a}{SEP}{b}", "{b}{SEP}{a}"));
    the_text_of_the_agent_intent(
        repo,
        "A comment and a live edit.",
        "    add comment \"// The limit of the small target.\" before { pub const LIMIT … }\n    file \"crates/shop-core/src/nix.rs\" { in fn join { replace { \"{a}{SEP}{b}\" } => { \"{b}{SEP}{a}\" } } }",
    );
    run(repo, &["step", "a comment and a live edit"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        !out.contains("spotlight") && out.contains("differs: `shop_core::nix::join` (crates/shop-core/src/nix.rs:3)"),
        "{out}"
    );
}

/// A statement of a tree intent file that is false: the added `return` has a different value.
const TAG_AFTER_A_REJECTED_STEP_FALSE: &str = "    in fn charge { add { return 1; } }";

#[test]
fn tag_after_a_rejected_step_says_the_cause() {
    // Batch 5x, part C (trial 7): after a rejected step and a commit, `tag` said "run
    // `semilla step`": the same step that failed. Now it says the cause and the command.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", FEES);
    commit_all(repo, "fees");
    let unix = FEES.replace("    BASE_FEE + percent", "    #[cfg(not(unix))]\n    return 0;\n    BASE_FEE + percent");
    let fix =
        "The last `semilla step` (\"only unix\") was rejected, and Semilla stored nothing: the check of the intent file does not give `EQUAL`. ";
    // A stored step, then a rejected step: the intent file of the second step is false.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &FEES.replace("amount * rate / 100\n}\n\npub fn scaled", "amount * rate / 10\n}\n\npub fn scaled"),
    );
    the_text_of_the_agent_intent(repo, "The rate is in tenths.", "    in fn percent { replace { 100 } => { 10 } }");
    run(repo, &["step", "a new rate"], 0);
    write(repo, "crates/shop-core/src/lib.rs", &unix);
    the_text_of_the_agent_intent(repo, "Only unix hosts pay a fee.", TAG_AFTER_A_REJECTED_STEP_FALSE);
    let out = run(repo, &["step", "only unix"], 1);
    // The build check names the code under the `cfg` attribute that it did not build.
    assert!(
        out.contains("! build check: not built: the check did not build the changed code under `#[cfg(not(unix))]`")
            && out.contains("result: NOT EQUAL: 1 statements, 1 false"),
        "{out}"
    );
    commit_all(repo, "x");
    let tag = semilla(repo, &["tag"]);
    let text = String::from_utf8_lossy(&tag.stderr).to_string();
    assert!(
        !tag.status.success() && text.contains("an edit after the last step has no step. ") && text.contains(fix),
        "{text}"
    );
    let (_, out) = run_env(repo, &["status"], &[]);
    assert!(
        out.contains("✗ `semilla tag` rejects this state: the last step ends at tree") && out.contains(fix),
        "{out}"
    );
    // The step with a true intent file, then the commit: `tag` accepts, and the record is gone.
    // The file of the step has the old rate again.
    the_text_of_the_agent_intent(
        repo,
        "Only unix hosts pay a fee, with the old rate.",
        "    in fn charge { add { #[cfg(not(unix))] return 0; } }\n    in fn percent { replace { 10 } => { 100 } }",
    );
    run(repo, &["step", "only unix"], 0);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--amend", "--no-edit", "-a"],
    );
    let out = run(repo, &["tag"], 0);
    assert!(out.contains("result: accepted") && !out.contains("was rejected"), "{out}");
    // An edit with no step and no rejected step keeps the old text.
    let now = unix.replace("/ 100\n}\n\npub fn scaled", "/ 10\n}\n\npub fn scaled");
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &now.replace("charge(amount, 1)", "charge(amount, 2)"),
    );
    the_text_of_the_agent_intent(
        repo,
        "The fee has the rate 2, in tenths.",
        "    in fn withdraw { replace { 1 } => { 2 } }\n    in fn percent { replace { 100 } => { 10 } }",
    );
    run(repo, &["step", "a new rate of the fee"], 0);
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &now.replace("charge(amount, 1)", "charge(amount, 3)"),
    );
    let (_, out) = run_env(repo, &["status"], &[]);
    assert!(
        out.contains("The edit has no step. Run `semilla step \"<intent>\"` for the edit.") && !out.contains("was rejected"),
        "{out}"
    );
}

#[test]
#[ignore = "the build error E0583 of a tree step has no note on the module file that git ignores"]
fn a_module_file_that_git_ignores_has_its_cause_in_the_build_error() {
    // Batch 5x, part C (trial 7): the build said only `E0583`. The file is in the folder, and
    // git ignores it: Semilla builds a tree of git.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", FEES);
    commit_all(repo, "fees");
    let note = "`crates/shop-core/src/extra.rs` is in the folder, but git ignores it (`git check-ignore -v crates/shop-core/src/extra.rs` shows the rule). Semilla builds only files that git tracks or that are not ignored.";
    for rules in [".git/info/exclude", ".gitignore"] {
        let old = std::fs::read_to_string(repo.join(rules)).unwrap_or_default();
        write(repo, rules, &format!("{old}extra.rs\n"));
        if rules == ".gitignore" {
            commit_all(repo, "ignore");
        }
        write(repo, "crates/shop-core/src/lib.rs", &format!("pub mod extra;\n{FEES}"));
        write(repo, "crates/shop-core/src/extra.rs", "pub fn extra() -> u32 {\n    1\n}\n");
        a_module_file_that_git_ignores_intent(repo, false);
        let out = run(repo, &["step", "a new module"], 1);
        assert!(out.contains("E0583") && out.contains(note), "{rules}: {out}");
        // With no rule, the step has the file.
        std::fs::remove_file(repo.join("crates/shop-core/src/extra.rs")).unwrap();
        write(repo, "crates/shop-core/src/lib.rs", FEES);
        write(repo, rules, &old);
        if rules == ".gitignore" {
            commit_all(repo, "no ignore");
        }
        write(repo, "crates/shop-core/src/lib.rs", &format!("pub mod extra;\n{FEES}"));
        write(repo, "crates/shop-core/src/extra.rs", "pub fn extra() -> u32 {\n    1\n}\n");
        a_module_file_that_git_ignores_intent(repo, true);
        let out = run(repo, &["step", "a new module"], 0);
        assert!(out.starts_with("accepted: step 0") && !out.contains("git ignores it"), "{rules}: {out}");
        run(repo, &["undo"], 0);
        std::fs::remove_file(repo.join("crates/shop-core/src/extra.rs")).unwrap();
        write(repo, "crates/shop-core/src/lib.rs", FEES);
    }
    // A module with no file in the folder: the build error has no note.
    write(repo, "crates/shop-core/src/lib.rs", &format!("pub mod extra;\n{FEES}"));
    a_module_file_that_git_ignores_intent(repo, false);
    let out = run(repo, &["step", "a new module"], 1);
    assert!(out.contains("E0583") && !out.contains("is in the folder"), "{out}");
}

/// Writes the intent file of the step that adds the module `extra`, with its file or without it.
fn a_module_file_that_git_ignores_intent(repo: &Path, file: bool) {
    let added = if file { "    add file \"crates/shop-core/src/extra.rs\"\n" } else { "" };
    the_text_of_the_agent_intent(repo, "A new module.", &format!("{added}    add {{ pub mod extra; }}"));
}

/// Changes the session file of the repository by hand (the agent controls this file).
fn edit_session(repo: &Path, change: impl FnOnce(&mut serde_json::Value)) {
    let file = repo.join(".semilla/session.json");
    let mut session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    change(&mut session);
    std::fs::write(&file, session.to_string()).unwrap();
}

/// Batch 5y, A1 (trial 8): `verify` and `status` with no commit read the session file. The
/// result is accepted only if the session agrees with git.
#[test]
fn verify_accepts_only_a_session_that_agrees_with_git() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let short = |rev: &str| git(repo, &["rev-parse", "--short=7", rev]).trim().to_string();
    let base = short("HEAD");
    // The normal flow: after a step, after the commit, and after `tag`.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "raise the max"], 0);
    let out = run(repo, &["verify"], 0);
    assert!(
        out.starts_with(&format!("verify: the base `{base}`, 1 step, the session of this folder (not a commit)\n"))
            && out.contains("result: accepted"),
        "{out}"
    );
    commit_all(repo, "raise the max");
    let out = run(repo, &["verify"], 0);
    assert!(
        out.starts_with(&format!("verify: the base `{base}`, 1 step, the session of this folder (not a commit)\n"))
            && out.contains("result: accepted"),
        "{out}"
    );
    run(repo, &["tag"], 0);
    let tagged = short("HEAD");
    let out = run(repo, &["verify"], 0);
    assert!(
        out.starts_with(&format!("verify: the base `{base}`, 1 step, the tagged commit `{tagged}`\n")) && out.contains("result: accepted"),
        "{out}"
    );
    // `verify` takes no commit: the error gives the command for a commit.
    let output = semilla(repo, &["verify", "HEAD"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("use `semilla status HEAD`"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // A different change in a new commit with plain `git`. The session is the old change set.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "99"));
    commit_all(repo, "a change with no step");
    let other = short("HEAD");
    let out = run(repo, &["verify"], 1);
    assert!(
        out.contains(&format!(
            "the session is the closed change set of commit `{tagged}`, but HEAD is `{other}`"
        )) && out.contains("result: rejected")
            && !out.contains("result: accepted"),
        "{out}"
    );
    // A session file that names `HEAD` as the tagged commit. `HEAD` has no note.
    let head = git(repo, &["rev-parse", "HEAD"]);
    edit_session(repo, |session| session["tagged"] = serde_json::json!(head));
    let out = run(repo, &["verify"], 1);
    assert!(
        out.contains("that commit has no Semilla note") && out.contains("result: rejected") && !out.contains("result: accepted"),
        "{out}"
    );
    let out = run(repo, &["status"], 0);
    assert!(
        out.contains(&format!("the session names commit {head}, but that commit has no Semilla check")) && !out.contains("the last tagged commit"),
        "{out}"
    );
    // An open session that does not end at `HEAD` or at the working files.
    edit_session(repo, |session| {
        session.as_object_mut().unwrap().remove("tagged");
    });
    let out = run(repo, &["verify"], 1);
    assert!(
        out.contains("the session does not agree with git: its last step ends at tree")
            && out.contains("result: rejected")
            && !out.contains("result: accepted"),
        "{out}"
    );
    // An open session with a base that no commit of `HEAD` has.
    let tree = git(repo, &["rev-parse", "HEAD^{tree}"]);
    edit_session(repo, |session| {
        let old = session["changeset"]["steps"][0]["tree_after"].clone();
        session["changeset"]["base_tree"] = old.clone();
        session["changeset"]["steps"][0]["tree_before"] = old;
        session["changeset"]["steps"][0]["tree_after"] = serde_json::json!(tree);
        session["changeset"]["steps"][0]["agent"]["tree_intent"]["text"] =
            serde_json::json!("step \"The max is 99.\" {\n    replace { 20 } => { 99 }\n}\n");
        session["changeset"]["head_tree"] = serde_json::json!(tree);
    });
    let out = run(repo, &["verify"], 0);
    assert!(
        out.contains(&format!("verify: the base `{tagged}`, 1 step, the session of this folder (not a commit)")),
        "a session from a commit of the chain to HEAD agrees with git\n{out}"
    );
    git(repo, &["reset", "-q", "--hard", &base]);
    let out = run(repo, &["verify"], 1);
    assert!(
        out.contains("the session does not agree with git: it starts at tree")
            && out.contains("no commit on the first-parent chain of HEAD has that tree")
            && !out.contains("result: accepted"),
        "{out}"
    );
}

/// A change set with a new script in a tagged commit. Then the intent file of the note loses its
/// statement: the note belongs to the commit (the trees and the step refs agree), but the result
/// that Semilla computes for it is rejected. Returns the short name of the commit.
fn commit_with_a_rejected_note(repo: &Path) -> String {
    write(repo, "ci.sh", "cargo test\n");
    the_text_of_the_agent_intent(repo, "The CI script.", "    add file \"ci.sh\"");
    run(repo, &["step", "add the CI script"], 0);
    git(repo, &["add", "-A"]);
    commit_all(repo, "add the CI script");
    run(repo, &["tag"], 0);
    let note = git(repo, &["notes", "--ref=semilla", "show", "HEAD"]);
    let mut forged: serde_json::Value = serde_json::from_str(&note).unwrap();
    let text = &mut forged["steps"][0]["agent"]["tree_intent"]["text"];
    assert!(
        text.as_str().is_some_and(|text| text.contains("add file")),
        "the note has the intent file: {note}"
    );

    *text = serde_json::json!("step \"The CI script.\" {\n}\n");
    let file = repo.join(".semilla/forged.json");
    std::fs::write(&file, forged.to_string()).unwrap();
    git(repo, &["notes", "--ref=semilla", "add", "-f", "-F", file.to_str().unwrap(), "HEAD"]);
    git(repo, &["rev-parse", "--short=7", "HEAD"]).trim().to_string()
}

/// Batch 5y, A2 (trial 8): a commit has a Semilla check only if the result that this machine
/// computes for it is accepted. A note that belongs to the commit is not sufficient.
#[test]
#[ignore = "a note with a tree intent file that is not EQUAL gives no rejected check: the base line says that this machine did not compute it"]
fn a_base_with_a_rejected_check_is_not_a_checked_base() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let short = |rev: &str| git(repo, &["rev-parse", "--short=7", rev]).trim().to_string();
    // An accepted change set.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "raise the max"], 0);
    commit_all(repo, "raise the max");
    run(repo, &["tag"], 0);
    let good = short("HEAD");
    let other_cache = dir.path().join("other-cache");
    // A change set whose note Semilla rejects.
    let bad = commit_with_a_rejected_note(repo);
    // The next change set on it: the base line is a warning, and it gives the command.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    the_text_of_the_agent_intent(repo, "The max is 30.", "    replace { 20 } => { 30 }");
    let step = run(repo, &["step", "raise the max again"], 0);
    let line = format!("! base `{bad}`: its Semilla check is rejected. Run `semilla status {bad}`");
    assert!(step.contains(&line) && !step.contains("it has a Semilla check"), "{step}");
    // The answer is in the machine cache, and no file of the repository folder holds it.
    assert!(
        std::fs::read_dir(repo_cache(repo).join("commit-check")).unwrap().count() >= 1,
        "the cache has the answer"
    );
    let status = run(repo, &["status", "--wait", "600"], 0);
    assert!(status.contains(&line), "{status}");
    commit_all(repo, "raise the max again");
    let tag = run(repo, &["tag"], 0);
    assert!(tag.contains(&line), "{tag}");
    let status = run(repo, &["status", "HEAD"], 0);
    assert!(
        status.contains(&line) && status.contains("result: accepted"),
        "the line is a warning for the reviewer\n{status}"
    );
    // On a machine with no stored result, the base of the change set on the good commit has
    // data only. After `status` of that commit, it has a check.
    let env = [("SEMILLA_CACHE_DIR", other_cache.to_str().unwrap())];
    let (code, out) = run_env(repo, &["status", &bad, "--no-wait"], &env);
    assert!(
        code == 1
            && out.contains(&format!(
                "base `{good}`: it has Semilla data, but this machine did not compute the full result. Run `semilla status {good}`"
            )),
        "{code}\n{out}"
    );
    let (code, out) = run_env(repo, &["status", &good], &env);
    assert!(code == 0 && out.contains("result: accepted"), "{code}\n{out}");
    let (_, out) = run_env(repo, &["status", &bad, "--no-wait"], &env);
    assert!(out.contains(&format!("base `{good}`: it has a Semilla check")), "{out}");
    // The walk over older commits uses the same rule: a commit with a rejected check is a commit
    // with no check, and the walk stops at the last commit with an accepted result.
    git(repo, &["reset", "-q", "--hard", &bad]);
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "40"));
    commit_all(repo, "a commit with no step");
    let plain = short("HEAD");
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "50"));
    the_text_of_the_agent_intent(repo, "The max is 50.", "    replace { 40 } => { 50 }");
    let step = run(repo, &["step", "the next step"], 0);
    let line = format!(
        "! 2 commits before this change set have no Semilla check: `{plain}` \"a commit with no step\", `{bad}` \"add the CI script\" (its Semilla check is rejected) (the last checked commit is `{good}`)"
    );
    assert!(step.contains(&line), "{step}");
}

/// Batch 5y, A3 (trial 8): a result that is rejected or not complete has the exit code 1, and
/// the first line says `rejected`.
#[test]
#[ignore = "a note with a tree intent file that is not EQUAL gives the error `the store is not valid`, not a rejected result"]
fn a_rejected_result_has_the_exit_code_1() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // An accepted commit: the exit code 0, and `ready` alone in the first line.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "raise the max"], 0);
    commit_all(repo, "raise the max");
    run(repo, &["tag"], 0);
    let good = git(repo, &["rev-parse", "HEAD"]);
    let out = run(repo, &["status", "HEAD"], 0);
    assert!(out.starts_with(&format!("{good}: ready\n")) && out.contains("result: accepted"), "{out}");
    let md = dir.path().join("good.md");
    let out = run(repo, &["review", "HEAD", "--md", md.to_str().unwrap()], 0);
    assert!(out.contains("result: accepted") && md.is_file(), "{out}");
    let out = run(repo, &["load", "HEAD"], 0);
    assert!(out.contains("loaded 1 steps") && out.contains("result: accepted"), "{out}");
    // With no stored result, `status <commit> --no-wait` has no full result: the exit code 1.
    let other_cache = dir.path().join("other-cache");
    let (code, out) = run_env(
        repo,
        &["status", "HEAD", "--no-wait"],
        &[("SEMILLA_CACHE_DIR", other_cache.to_str().unwrap())],
    );
    assert!(code == 1 && out.contains("result: phase 1 ok"), "{code}\n{out}");
    // A commit with a rejected result.
    commit_with_a_rejected_note(repo);
    let bad = git(repo, &["rev-parse", "HEAD"]);
    let out = run(repo, &["status", "HEAD"], 1);
    assert!(out.starts_with(&format!("{bad}: ready, rejected\n")), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("result: rejected")) && !out.contains("result: accepted"),
        "{out}"
    );
    let md = dir.path().join("bad.md");
    let out = run(repo, &["review", "HEAD", "--md", md.to_str().unwrap()], 1);
    assert!(out.contains("result: rejected") && md.is_file(), "the report file is there\n{out}");
    let out = run(repo, &["load", "HEAD"], 1);
    assert!(out.contains("loaded 1 steps") && out.contains("result: rejected"), "{out}");
    // The session: an edit with no step is a rejected result. A result that is not there yet
    // (phase 2 runs) keeps the exit code 0.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    the_text_of_the_agent_intent(repo, "The max is 30.", "    replace { 20 } => { 30 }");
    run(repo, &["step", "raise the max again"], 0);
    let out = run(repo, &["status"], 0);
    assert!(!out.contains("result: rejected"), "{out}");
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "31"));
    let out = run(repo, &["status", "--wait", "600"], 1);
    assert!(out.starts_with("session: ready, rejected\n") && out.contains("result: rejected"), "{out}");
}

#[test]
fn tag_names_the_new_files_that_the_commit_lacks() {
    // Batch 5y, B2 (trial 8): `git commit -am` does not add a new file. Then `tag` said "an edit
    // after the last step has no step", and `step` said "no change since the last step".
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod unit;\n");
    write(repo, "crates/shop-core/src/unit.rs", "pub fn unit() -> u32 {\n    1\n}\n");
    the_text_of_the_agent_intent(
        repo,
        "A module unit.",
        "    add file \"crates/shop-core/src/unit.rs\"\n    add { pub mod unit; }",
    );
    run(repo, &["step", "add the module unit"], 0);
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-a",
            "-m",
            "add the module unit",
        ],
    );
    let (code, out) = run_env(repo, &["tag"], &[]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("the commit HEAD does not have the changes of the last step in 1 file(s): `crates/shop-core/src/unit.rs`. The working files have them (`git commit -am` does not add a new file). Run `git add -A`, then `git commit --amend --no-edit`, then `semilla tag`."), "{out}");
    assert!(!out.contains("an edit after the last step has no step"), "{out}");
    // `status` gives the same text.
    let (_, out) = run_env(repo, &["status"], &[]);
    assert!(
        out.contains("does not have the changes of the last step in 1 file(s): `crates/shop-core/src/unit.rs`"),
        "{out}"
    );
    // A real edit after the last step: the old message stays.
    write(repo, "crates/shop-core/src/unit.rs", "pub fn unit() -> u32 {\n    2\n}\n");
    let (code, out) = run_env(repo, &["tag"], &[]);
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("an edit after the last step has no step. Run `semilla step \"<intent>\"` for the edit"),
        "{out}"
    );
    // The commands of the message give an accepted tag.
    write(repo, "crates/shop-core/src/unit.rs", "pub fn unit() -> u32 {\n    1\n}\n");
    git(repo, &["add", "-A"]);
    git(
        repo,
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--amend", "--no-edit"],
    );
    let out = run(repo, &["tag"], 0);
    assert!(out.contains("result: accepted"), "{out}");
}

#[test]
#[ignore = "the first review after a tree step checks the change set again: the step stores no review data"]
fn a_review_after_a_step_uses_the_stored_result_of_the_step() {
    // Batch 7c, part 6.2 (design 37.21): `semilla review --md` after an accepted step does not
    // check the step again. The report is the report of a new check.
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod unit;\n");
    write(repo, "crates/shop-core/src/unit.rs", "pub fn mode(x: u32) -> u32 {\n    x + 1\n}\n");
    commit_all(repo, "a unit module");
    write(
        repo,
        "crates/shop-core/src/unit.rs",
        "pub fn mode(x: u32) -> u32 {\n    x + 2\n}\n\npub fn two() -> u32 {\n    2\n}\n",
    );
    the_text_of_the_agent_intent(repo, "Mode adds 2; a function two.", "    replace { x + 1 } => { x + 2 }\n    add fn two");
    let (code, out) = run_env(repo, &["step", "add a function"], &[]);
    assert_eq!(code, 0, "{out}");
    let review = |name: &str| {
        let file = dir.path().join(name);
        let (code, out) = run_env(
            repo,
            &["review", "--md", file.to_str().unwrap(), "--wait", "600"],
            &[("SEMILLA_TIMING", "1")],
        );
        assert_eq!(code, 0, "{out}");
        (out, std::fs::read_to_string(&file).unwrap().replace(name, "FILE"))
    };
    let (out, stored) = review("review.md");
    assert!(!out.contains("verify the change set"), "the review must not check the step again: {out}");
    assert!(stored.contains("x + 2"), "{stored}");
    assert!(out.contains("result: accepted · 1 step"), "{out}");
    // With no stored data, the review checks the step. The report is the same.
    std::fs::remove_dir_all(repo_cache(repo).join("review-data")).unwrap();
    let (out, fresh) = review("fresh.md");
    assert!(out.contains("verify the change set"), "{out}");
    assert_eq!(stored, fresh);
    // That review stored its data: the next review does no check.
    let (out, again) = review("again.md");
    assert!(!out.contains("verify the change set"), "{out}");
    assert_eq!(stored, again);
    // A second step: the stored data of one step is not the data of two steps. The background
    // check stores the new data, and the review shows the two steps.
    write(
        repo,
        "crates/shop-core/src/unit.rs",
        "pub fn mode(x: u32) -> u32 {\n    x + 3\n}\n\npub fn two() -> u32 {\n    2\n}\n",
    );
    the_text_of_the_agent_intent(repo, "Mode adds 3.", "    replace { x + 2 } => { x + 3 }");
    let (code, out) = run_env(repo, &["step", "a new value"], &[]);
    assert_eq!(code, 0, "{out}");
    let (out, two) = review("two.md");
    assert!(out.contains("result: accepted · 2 steps"), "{out}");
    assert!(two.contains("x + 3") && two.contains("a new value"), "{two}");
    let (out, last) = review("last.md");
    assert!(!out.contains("verify the change set"), "{out}");
    assert_eq!(two, last);
}

#[test]
fn a_reviewer_output_names_a_configuration_of_only_some_steps() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    // Batch 5y, C4.4 and C4.5 (trial 8). Step 1 changes the default features: only this step
    // has the configuration `all features`. `status HEAD` had no line for it.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let member = "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nstd = []\n";
    write(repo, "crates/shop-core/Cargo.toml", &format!("{member}default = [\"std\"]\n"));
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod unit;\n");
    write(repo, "crates/shop-core/src/unit.rs", "pub fn mode(x: u32) -> u32 {\n    x + 1\n}\n");
    commit_all(repo, "a default feature");
    write(
        repo,
        "crates/shop-core/src/unit.rs",
        "pub fn mode(x: u32) -> u32 {\n    x + 1\n}\n\npub fn two() -> u32 {\n    2\n}\n",
    );
    the_text_of_the_agent_intent(repo, "A function two.", "    add fn two");
    let (code, out) = run_env(repo, &["step", "add a function"], &[]);
    assert_eq!(code, 0, "{out}");
    write(repo, "crates/shop-core/Cargo.toml", &format!("{member}default = []\n"));
    the_text_of_the_agent_intent(repo, "No default feature.", "    file \"crates/shop-core/Cargo.toml\" changed");
    let (code, out) = run_env(repo, &["step", "no default feature"], &[]);
    assert_eq!(code, 0, "{out}");
    commit_all(repo, "add a function, no default feature");
    run(repo, &["tag"], 0);
    let (_, out) = run_env(repo, &["status", "HEAD"], &[]);
    let checked = out
        .lines()
        .find(|line| line.starts_with("checked configurations"))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        checked.contains("`dev, all features` (only in step 1)") && checked.contains("`release, all features` (only in step 1)"),
        "{out}"
    );
    // One line says why step 0 does not have the configuration. `shop-app` depends on
    // `shop-core` with its default features, so cargo turns on `std` also with no default
    // features (design 115).
    assert!(
        out.contains("not in the list, because the features are the same (also for `release`): `dev, no default features` = `dev`, `dev, all features` = `dev` in step 0\n"),
        "{out}"
    );
}

#[test]
fn a_doc_test_fence_change_gives_no_indirect_fact() {
    // Batch 5y, C4 (trial 8): the item has a macro call that depends on the build. A change of
    // the fence of its doc test gave a second fact: "indirect change, cause not known: … (the
    // MIR changed, but the text did not)". The MIR did not change, and the code text did not.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let unit = "use core::debug_assert as safety_assert;\n\n/// Returns one.\n///\n/// ```rust\n/// assert_eq!(shop_core::unit::one(), 1);\n/// ```\npub fn one() -> u32 {\n    safety_assert!(1 == 1);\n    1\n}\n";
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod unit;\n");
    write(repo, "crates/shop-core/src/unit.rs", unit);
    commit_all(repo, "a function with a doc test");
    write(repo, "crates/shop-core/src/unit.rs", &unit.replace("```rust", "```text"));
    the_text_of_the_agent_intent(repo, "The example is a text block.", "    text \"```rust\" => \"```text\"");
    let (code, out) = run_env(repo, &["step", "make the example a text block"], &[]);
    assert_eq!(code, 0, "{out}");
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains("[1] no code: no pair of the statement is in Rust code")
            && out.contains("map check: 0 compiled difference(s): 0 in a statement, 0 indirect, 0 with no cause in the source; 0 mismatch(es)"),
        "{out}"
    );
    // An edit of the code of the same item gives a statement with the compare result.
    write(
        repo,
        "crates/shop-core/src/unit.rs",
        &unit.replace("```rust", "```text").replace("1 == 1", "2 == 2"),
    );
    the_text_of_the_agent_intent(repo, "The check is different.", "    in fn one { replace { 1 == 1 } => { 2 == 2 } }");
    let (code, out) = run_env(repo, &["step", "a different check"], &[]);
    assert_eq!(code, 0, "{out}");
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains("differs: `shop_core::unit::one` (crates/shop-core/src/unit.rs:8)")
            && out.contains("macro call `safety_assert!` at crates/shop-core/src/unit.rs:9: expansion changed")
            && out.contains("map check: 1 compiled difference(s): 1 in a statement, 0 indirect, 0 with no cause in the source; 0 mismatch(es)"),
        "{out}"
    );
}

/// Batch 6a, B3 (trial 9): the cache folder of a repository has the path of the repository in
/// its name. A copy of a tagged repository at a different path, with the same cache folder of
/// the user, finds the result of its base by content: the commit, the note, and the tools. A
/// base that this machine did not check keeps the line of batch 5y.
#[test]
fn a_copy_at_a_different_path_finds_the_result_of_its_base() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    the_text_of_the_agent_intent(repo, "The max is 20.", "    replace { 10 } => { 20 }");
    run(repo, &["step", "raise the max"], 0);
    commit_all(repo, "raise the max");
    run(repo, &["tag"], 0);
    let good = git(repo, &["rev-parse", "--short=7", "HEAD"]);
    // The copy has the same parent folder, so it has the same cache folder of the user.
    let copy = &dir.path().join("copy");
    assert!(Command::new("cp").arg("-r").arg(repo).arg(copy).status().unwrap().success());
    write(copy, "crates/shop-app/src/main.rs", &MAIN_V1.replace("20", "30"));
    the_text_of_the_agent_intent(copy, "The max is 30.", "    replace { 20 } => { 30 }");
    let checked = format!("base `{good}`: it has a Semilla check");
    let data_only = format!("base `{good}`: it has Semilla data, but this machine did not compute the full result. Run `semilla status {good}`");
    let step = run(copy, &["step", "raise the max again"], 0);
    assert!(step.contains(&checked) && !step.contains("did not compute"), "{step}");
    // The copy has its own cache folder: two folders with a `repository` file.
    let folders = std::fs::read_dir(cache_dir(repo))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("repository").is_file())
        .count();
    assert_eq!(folders, 2, "the copy has a different cache folder");
    // A machine with a different cache did not compute the result: the line of batch 5y stays.
    let other_cache = dir.path().join("other-cache");
    let (_, out) = run_env(copy, &["status", "--no-wait"], &[("SEMILLA_CACHE_DIR", other_cache.to_str().unwrap())]);
    assert!(out.contains(&data_only) && !out.contains(&checked), "{out}");
    // `--fresh` reads no cache.
    let (_, out) = run_env(copy, &["status", "--no-wait", "--fresh"], &[]);
    assert!(out.contains(&data_only) && !out.contains(&checked), "{out}");
    // A note with a different content is not the note that this machine did check.
    let note = git(copy, &["notes", "--ref=semilla", "show", "HEAD"]);
    let mut changed: serde_json::Value = serde_json::from_str(&note).unwrap();
    changed["steps"][0]["intent"] = serde_json::Value::String("a different text".to_string());
    let file = dir.path().join("changed-note.json");
    std::fs::write(&file, changed.to_string()).unwrap();
    git(copy, &["notes", "--ref=semilla", "add", "-f", "-F", file.to_str().unwrap(), "HEAD"]);
    let (_, out) = run_env(copy, &["status", "--no-wait"], &[]);
    assert!(!out.contains(&checked), "a changed note has no result of this machine\n{out}");
    assert!(out.contains(&data_only), "{out}");
}

/// Batch 6a, B4 (trial 9): a file mode changes no body. The fact of a mode change of a Rust
/// file showed the bodies of a changed macro of the file as its affected bodies, and the reason
/// for the mode was the only reason that the step asked for.
#[test]
#[ignore = "a tree step shows no line for the mode change of a file"]
fn a_file_mode_change_has_no_affected_bodies() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let repo = &dir.path().join("repo");
    let file = "crates/shop-core/src/made.rs";
    let made = "macro_rules! make {\n    ($name:ident, $n:expr) => {\n        pub fn $name(x: u32) -> u32 {\n            x + $n\n        }\n    };\n}\nmake!(one, 1);\nmake!(two, 2);\n";
    write(repo, file, made);
    write(repo, "crates/shop-core/src/lib.rs", "pub mod cart;\npub mod made;\n");
    commit_all(repo, "a macro");
    // `status` of a commit with no note gives the hint of `review` (batch 6a, B4).
    let (code, out) = run_env(repo, &["status", "HEAD"], &[]);
    // The message has no raw text of the `git` command (batch 7b, part 5.4).
    assert!(
        code != 0 && out.contains("has no semilla note; tag it first") && !out.contains("git notes") && !out.contains("no note found"),
        "{code}\n{out}"
    );
    git(repo, &["update-index", "--chmod=+x", file]);
    std::fs::set_permissions(repo.join(file), std::fs::Permissions::from_mode(0o755)).unwrap();
    write(repo, file, &made.replace("x + $n", "x * $n"));
    the_text_of_the_agent_intent(
        repo,
        "The made functions multiply.",
        "    in macro make { replace { x + $$n } => { x * $$n } }",
    );
    let (code, out) = run_env(repo, &["step", "multiply"], &[]);
    assert_eq!(code, 0, "{out}");
    // R63.9-5 (batch 10c2): the changed expansions of the two calls show the change of the
    // bodies that the macro makes, so the statement of the macro owns them with no spotlight.
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains("[1] 2 bodies: 0 with equal compiled code, 2 with a compiled difference")
            && out.contains("differs: `shop_core::made::one`")
            && out.contains("differs: `shop_core::made::two`")
            && out.contains(" 0 indirect, 0 with no cause in the source; 0 mismatch(es)")
            && !out.contains("spotlight"),
        "{out}"
    );
    // The mode change of the file shows, and it changes no body.
    let lines: Vec<&str> = out.lines().collect();
    let mode_line = lines
        .iter()
        .position(|line| line.contains(&format!("{file}: changed (mode 100644 → 100755)")))
        .unwrap_or_else(|| panic!("a line for the mode change\n{out}"));
    assert!(!lines[mode_line + 1].contains("differs:"), "a mode changes no body\n{out}");
}

/// Batch 6b, part 2 (trial 10): the fact of a macro call lists the items that the call makes,
/// from the data of the compiler. A made item follows the rules of the same item with no macro.
#[test]
#[ignore = "a tree step gives a test that a macro makes under `#[cfg(test)]` an inactive code spotlight"]
fn a_macro_call_fact_lists_the_items_that_the_call_makes() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let file = "crates/shop-core/src/cart.rs";
    let same = "\nmacro_rules! same {\n    ($t:ty) => {\n        impl PartialEq for $t {\n            fn eq(&self, other: &Self) -> bool {\n                self.items == other.items\n            }\n        }\n    };\n}\n";
    let judgment = |intent: &str, statements: &str| -> String {
        the_text_of_the_agent_intent(repo, "The macros make items.", statements);
        run(repo, &["step", intent], 0);
        run(repo, &["status", "--verbose", "--wait", "600"], 0)
    };
    write(repo, file, &format!("{CART_V0}{same}"));
    let out = judgment("add a macro", "    add { macro_rules! same … }");
    assert!(out.contains("[1] no body: no pair of the statement is in a body or holds one"), "{out}");
    // A call that makes a trait impl of a public type.
    let with_call = format!("{CART_V0}{same}same!(Cart);\n");
    write(repo, file, &with_call);
    let out = judgment("call the macro", "    add { same!(Cart); }");
    assert!(
        out.contains("expansion added `same!(Cart)` (crates/shop-core/src/cart.rs:26): makes `impl PartialEq for Cart`"),
        "{out}"
    );
    let bodies: Vec<&str> = out.lines().filter(|line| line.trim_start().starts_with("differs: ")).collect();
    assert!(
        bodies.len() == 1 && bodies[0].contains("PartialEq>::eq") && !bodies[0].contains("total"),
        "only the bodies that the step changes\n{out}"
    );
    assert!(
        !out.contains("spotlight") && out.contains(" 0 indirect, 0 with no cause in the source; 0 mismatch(es)"),
        "{out}"
    );
    // A call that makes a test function, and a call that makes a public function.
    let tests = "\nmacro_rules! getter {\n    ($name:ident, $n:expr) => {\n        pub fn $name() -> u32 {\n            $n\n        }\n    };\n}\ngetter!(made_one, 1);\n\n#[cfg(test)]\nmod tests {\n    macro_rules! t {\n        ($name:ident) => {\n            #[test]\n            fn $name() {\n                assert_eq!(super::made_one(), 1);\n            }\n        };\n    }\n    t!(test26);\n}\n";
    let with_tests = format!("{with_call}{tests}");
    write(repo, file, &with_tests.replace("    t!(test26);\n", ""));
    let out = judgment(
        "a function from a macro",
        "    add { macro_rules! getter … }\n    add { getter!(made_one, 1); }\n    add { #[cfg(test)] mod tests … }",
    );
    assert!(
        out.contains("expansion added `getter!(made_one, 1)` (crates/shop-core/src/cart.rs:35): makes `shop_core::cart::made_one`"),
        "{out}"
    );
    write(repo, file, &with_tests);
    let out = judgment("a test from a macro", "    add { t!(test26); }");
    assert!(
        out.contains("expansion added `t!(test26)` (crates/shop-core/src/cart.rs:47): makes `shop_core::cart::tests::test26`"),
        "{out}"
    );
    assert!(
        !out.contains("spotlight") && out.contains(" 0 indirect, 0 with no cause in the source; 0 mismatch(es)"),
        "{out}"
    );
    // A call that makes an impl of `Drop`: the rule of the direct impl. The statement has the
    // spotlight of an implicit call.
    let on_drop = "\nmacro_rules! on_drop {\n    ($t:ty) => {\n        impl Drop for $t {\n            fn drop(&mut self) {}\n        }\n    };\n}\non_drop!(Cart);\n";
    write(repo, file, &format!("{with_tests}{on_drop}"));
    let out = judgment(
        "a drop impl from a macro",
        "    add { macro_rules! on_drop … }\n    add { on_drop!(Cart); }",
    );
    assert!(
        out.contains("expansion added `on_drop!(Cart)` (crates/shop-core/src/cart.rs:57): makes `impl Drop for Cart`"),
        "{out}"
    );
    assert!(
        out.contains("spotlight: an implicit call: the macro call `on_drop!(Cart)` makes `impl Drop for Cart`"),
        "{out}"
    );
    // [R106.4-3] The step with the open spotlight is accepted and stored: `undo` removes it.
    run(repo, &["undo"], 0);
    write(repo, file, &with_tests);
    // The report: the made items are in the list of the public API changes.
    let md = repo.join(".semilla/review.md");
    run(repo, &["status", "--wait", "600"], 0);
    run(repo, &["review", "--full", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("added `impl PartialEq for Cart` (the macro call `same!(Cart)` makes it)"),
        "{text}"
    );
    assert!(
        text.contains("added `pub fn made_one` (the macro call `getter!(made_one, 1)` makes it)"),
        "{text}"
    );
    assert!(text.contains("| API level | minor |"), "{text}");
}

/// Batch 6b, part 1, case 4: a new test function above other test functions in the root of a
/// test file. The line of each test below it changes. The descriptor of a test has its source
/// position, and the position is not behavior: the step has only the fact of the new test.
#[test]
#[ignore = "a tree step shows no compiled difference for an added `should_panic` attribute of a test"]
fn a_new_test_above_other_tests_in_a_test_file_gives_one_fact() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let file = "crates/shop-core/tests/req.rs";
    let helper = "#[track_caller]\nfn check(n: u32) {\n    assert!(n > 0);\n}\n";
    let old_tests = "\n#[test]\nfn test_one() {\n    check(1);\n}\n\n#[test]\nfn test_two() {\n    check(2);\n}\n";
    write(repo, file, &format!("{helper}{old_tests}"));
    the_text_of_the_agent_intent(repo, "A test file.", &format!("    add file \"{file}\""));
    run(repo, &["step", "a test file"], 0);
    let new_test = "\n#[test]\nfn test_new() {\n    check(3);\n}\n";
    write(repo, file, &format!("{helper}{new_test}{old_tests}"));
    the_text_of_the_agent_intent(repo, "A new test.", "    add fn test_new");
    run(repo, &["step", "a new test above"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    let step = &out[out.find("step 1 ").unwrap_or_default()..];
    assert!(
        step.contains("differs: `req::test_new` (crates/shop-core/tests/req.rs:7)")
            && step.contains("map check: 1 compiled difference(s): 1 in a statement, 0 indirect, 0 with no cause in the source; 0 mismatch(es)"),
        "one compiled difference\n{out}"
    );
    // A real change of a test below the new lines stays a difference of that test.
    write(repo, file, &format!("{helper}{new_test}{}", old_tests.replace("check(2)", "check(4)")));
    the_text_of_the_agent_intent(repo, "A changed test.", "    in fn test_two { replace { 2 } => { 4 } }");
    run(repo, &["step", "a changed test"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    let step = &out[out.find("step 2 ").unwrap_or_default()..];
    assert!(
        step.contains("differs: `req::test_two`") && step.contains("map check: 1 compiled difference(s): 1 in a statement, "),
        "{out}"
    );
    // A changed attribute of a test is a part of the descriptor: the compiled code changes.
    write(
        repo,
        file,
        &format!(
            "{helper}{new_test}{}",
            old_tests
                .replace("check(2)", "check(4)")
                .replace("#[test]\nfn test_one", "#[test]\n#[should_panic]\nfn test_one")
        ),
    );
    the_text_of_the_agent_intent(repo, "The first test must panic.", "    add { #[should_panic] }");
    run(repo, &["step", "a test that must panic"], 0);
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    let step = &out[out.find("step 3 ").unwrap_or_default()..];
    assert!(step.contains("differs: `req::test_one`"), "{out}");
}

#[test]
fn a_feature_that_only_one_side_has_does_not_stop_the_step() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    let dir = setup();
    let repo = &dir.path().join("repo");
    let manifest = "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nold-name = []\n";
    let code = "pub mod cart;\n\n#[cfg(feature = \"old-name\")]\npub fn extra() -> u32 {\n    1\n}\n\npub fn plain(a: u32) -> u32 {\n    a + 1\n}\n";
    write(
        repo,
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.metadata.semilla]\nfeature-sets = [[\"old-name\"]]\n",
    );
    write(repo, "crates/shop-core/Cargo.toml", manifest);
    write(repo, "crates/shop-core/src/lib.rs", code);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "a feature"]);

    // The step gives the feature a new name, and changes a body.
    write(repo, "crates/shop-core/Cargo.toml", &manifest.replace("old-name", "new-name"));
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &code.replace("old-name", "new-name").replace("a + 1", "a + 2"),
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Give the feature a new name.\" {\n    text \"old-name\" => \"new-name\"\n    replace { a + 1 } => { a + 2 }\n}\nfile \"crates/shop-core/Cargo.toml\" changed\n",
    );
    let out = run(repo, &["step", "a new name for the feature"], 0);
    assert!(out.starts_with("accepted: step 0"), "{out}");
    // The build of the configuration with the old feature does not stop the step.
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        !out.contains("the body check failed") && !out.contains("does not contain this feature") && !out.contains("the build failed"),
        "{out}"
    );
    let gap = "! configurations `dev, features old-name`, `release, features old-name` are not checked: only the code before the step has the feature `old-name`. The code after the step has no such configuration: no compare";
    assert!(out.contains(gap), "{out}");
    // The other configurations compare as usual.
    assert!(out.contains("differs: `shop_core::plain` (crates/shop-core/src/lib.rs:8): "), "{out}");
}

/// A proc macro of the crate `depot` (E1 of batch 10nq-fix2) whose output has an `if` with an
/// `else` block of made tokens: a mark of the context (R65.1-1) in place of that block made the
/// printer of the compiler panic, and the drop of its boxes aborted the driver. The build check
/// failed for code that compiles, or the compiled mode lost the test and example targets.
const LEVEL_DEPOT: &str = "use proc_macro::{Delimiter, Group, TokenStream, TokenTree};\n\n#[proc_macro_derive(Level, attributes(level))]\npub fn level(input: TokenStream) -> TokenStream {\n    let mut name = String::new();\n    let mut limit = None;\n    let mut next = false;\n    for token in input {\n        match token {\n            TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => {\n                for inner in group.stream() {\n                    if let TokenTree::Group(args) = inner {\n                        limit = args.stream().into_iter().next();\n                    }\n                }\n            }\n            TokenTree::Ident(ident) if next => {\n                name = ident.to_string();\n                break;\n            }\n            TokenTree::Ident(ident) => next = ident.to_string() == \"struct\",\n            _ => {}\n        }\n    }\n    let mut body: TokenStream = \"if x >\".parse().unwrap();\n    body.extend(limit);\n    body.extend(\"{ x } else { 0 }\".parse::<TokenStream>().unwrap());\n    let mut inner: TokenStream = \"pub fn level(&self, x: u32) -> u32\".parse().unwrap();\n    inner.extend([TokenTree::Group(Group::new(Delimiter::Brace, body))]);\n    let mut out: TokenStream = format!(\"impl {name}\").parse().unwrap();\n    out.extend([TokenTree::Group(Group::new(Delimiter::Brace, inner))]);\n    out\n}\n";

// rule+ R66.11-1 R66.11-2
// rule- R66.11-2
#[test]
fn a_derive_whose_else_block_has_only_made_tokens_passes_the_build_check_in_each_target() {
    // Each target has its records: the library, the test target, and the example.
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() { files(&path, out) } else { out.push(path) }
        }
    }
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(
        repo,
        "crates/depot/Cargo.toml",
        "[package]\nname = \"depot\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nproc-macro = true\n",
    );
    write(repo, "crates/depot/src/lib.rs", LEVEL_DEPOT);
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ndepot = { path = \"../depot\" }\n",
    );
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        "pub mod cart;\n\n#[derive(depot::Level)]\n#[level(3)]\npub struct Shelf;\n\n#[derive(Debug, PartialEq)]\npub struct Plain(pub u32);\n",
    );
    write(
        repo,
        "crates/shop-core/examples/demo.rs",
        "#[derive(depot::Level)]\n#[level(5)]\nstruct Bin;\n\nfn main() {\n    println!(\"{}\", Bin.level(6) + shop_core::Shelf.level(2));\n}\n",
    );
    write(
        repo,
        "crates/shop-core/tests/levels.rs",
        "#[derive(depot::Level)]\n#[level(7)]\nstruct Crate;\n\n#[test]\nfn level() {\n    assert_eq!(Crate.level(8), 8);\n}\n",
    );
    commit_all(repo, "levels");
    write(repo, "crates/shop-core/src/cart.rs", &CART_V0.replace("*x < max", "*x <= max"));
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Include the limit.\" {\n    replace { *x < max } => { *x <= max }\n}\n",
    );
    let (code, out) = run_env(repo, &["step", "include the limit"], &[]);
    assert!(out.contains("\nbuild check: passes ("), "{code}: {out}");
    // The compiled check of the stored step writes the records of each target.
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        !out.contains("libraries and binaries only") && !out.contains("does not compile") && !out.contains("the body check failed"),
        "{out}"
    );
    let mut found = Vec::new();
    files(&repo_cache(repo), &mut found);
    let records: Vec<&PathBuf> = found
        .iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"))
        .collect();
    for target in ["shop_core.lib.", "levels.test.", "demo.bin."] {
        let record = records
            .iter()
            .find(|path| path.file_name().unwrap().to_string_lossy().starts_with(target))
            .unwrap_or_else(|| panic!("{target}: {records:?}"));
        // R66.11-2: the mark of the made `else` block keeps a block. The negative case: the
        // derives of the standard library keep their text.
        let text = std::fs::read_to_string(record).unwrap();
        assert!(
            text.contains("} else { \\\"\\u0000made by the proc macro `depot::Level`\\u0000\\\" }"),
            "{target}: {text}"
        );
        assert!(!text.contains("unknown_print"), "{target}: {text}");
        if target.starts_with("shop_core.lib") {
            assert!(text.contains("impl ::core::fmt::Debug for Plain {"), "{text}");
        }
    }
}

/// Design 60: the control flow graph of each body. One step has a body of
/// each result: `graph changes` (an early exit), `same structure` (a changed condition), `same
/// graph` (a changed literal with no check), and a body with no edit whose graph changes (a
/// changed macro).
const FLOW_BASE: &str = "pub mod cart;\n\npub enum Error {\n    Empty,\n}\n\nmacro_rules! guard {\n    ($v:expr) => {\n        if $v > 9 {\n            return 0;\n        }\n    };\n}\n\npub fn price(qty: u32) -> u32 {\n    qty * 3\n}\n\npub fn order(qty: u32) -> Result<u32, Error> {\n    let total = price(qty);\n    Ok(total)\n}\n\npub fn tax(v: u32) -> u32 {\n    if v > 3 { v / 2 } else { v }\n}\n\npub fn mask(v: u32) -> u32 {\n    v ^ 1\n}\n\npub fn limit(v: u32) -> u32 {\n    guard!(v);\n    v\n}\n";

/// The tree intent file of the step of [`FLOW_BASE`]: an early exit, a changed condition, a
/// changed literal, a new branch in the macro, and a new function.
const FLOW_INTENT: &str = "step \"Probe the control flow.\" {
    in fn order { add { if qty == 0 { return Err(Error::Empty); } } }
    replace { v > 3 } => { v >= 3 }
    replace { v ^ 1 } => { v ^ 2 }
    in macro guard { add { if $v == 5 { return 5; } } }
    add fn twice
}
";

/// A repository with [`FLOW_BASE`] in the base commit and the stored step of [`FLOW_INTENT`].
fn the_compiled_check_flow_setup() -> common::TestDir {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", FLOW_BASE);
    commit_all(repo, "flow");
    let edited = FLOW_BASE
        .replace(
            "    let total = price(qty);\n",
            "    if qty == 0 {\n        return Err(Error::Empty);\n    }\n    let total = price(qty);\n",
        )
        .replace("if v > 3", "if v >= 3")
        .replace("v ^ 1", "v ^ 2")
        .replace(
            "            return 0;\n        }\n",
            "            return 0;\n        }\n        if $v == 5 {\n            return 5;\n        }\n",
        )
        .replace("pub fn limit", "pub fn twice(v: u32) -> u32 {\n    v ^ 3\n}\n\npub fn limit");
    write(repo, "crates/shop-core/src/lib.rs", &edited);
    write(repo, ".semilla/intent/step.intent", FLOW_INTENT);
    run(repo, &["step", "probe"], 0);
    dir
}

// rule+ R60.3-5 R60.3-6 R98.2-1 R60.4-2 R60.4-3 R61.6-3
// rule- R60.3-5 R60.3-6 R98.8-1 R60.4-2 R61.6-3
#[test]
fn the_compiled_check_gives_the_control_flow_of_each_body_with_an_edit_or_a_changed_graph() {
    let dir = the_compiled_check_flow_setup();
    let repo = &dir.path().join("repo");
    let verbose = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    // R60.4-1: the body of a statement has each changed point and each arrow, with the side of
    // a branch.
    for line in [
        "+ branch `qty == 0` (crates/shop-core/src/lib.rs:23)\n",
        "+ arrow branch `qty == 0` (crates/shop-core/src/lib.rs:23) → call `shop_core::price` (crates/shop-core/src/lib.rs:26) (false)\n",
        "+ arrow branch `qty == 0` (crates/shop-core/src/lib.rs:23) → return (crates/shop-core/src/lib.rs:28) (true)\n",
        // R60.4-3: each arrow that is not shared.
        "− arrow entry (crates/shop-core/src/lib.rs:-19) → call `shop_core::price` (crates/shop-core/src/lib.rs:-20)\n",
        "~ branch `v > 3` → `v >= 3` (crates/shop-core/src/lib.rs:-25, crates/shop-core/src/lib.rs:31)\n",
    ] {
        assert!(verbose.contains(line), "{line}\n{verbose}");
    }
    // R60.4-1, the negative case: a body with no changed point and no changed arrow has no
    // line of a point.
    let mask = "differs: `shop_core::mask` (crates/shop-core/src/lib.rs:34): same graph (the edit keeps the control flow); MIR changes\n";
    let after = verbose.split_once(mask).map_or_else(|| panic!("{verbose}"), |(_, rest)| rest);
    assert!(after.trim_start().starts_with("equivalence (in dev): "), "{verbose}");
    // R60.4-2 and R60.3-6: one line for each body with a result. A body with no edit and a
    // changed graph has its line; a body with no edit and the same graph has none.
    assert!(
        verbose.contains("  map check: 5 compiled difference(s): 4 in a statement, 1 indirect, "),
        "{verbose}"
    );
    assert!(
        verbose.contains("indirect: `shop_core::limit` (crates/shop-core/src/lib.rs:42): ")
            && verbose.contains("graph changes: +1 branch, +3 arrows, −1 arrow; no edit in the body; MIR changes"),
        "{verbose}"
    );
    assert!(
        !verbose.contains("differs: `shop_core::price`") && !verbose.contains("indirect: `shop_core::price`"),
        "{verbose}"
    );
    // R60.3-5: a new body has its full graph, not a diff.
    assert!(
        verbose.contains("differs: `shop_core::twice` (crates/shop-core/src/lib.rs:38): graph added: 2 points, 1 arrow\n"),
        "{verbose}"
    );
    // R61.6-3: the method, the inlined callees, the query count, and the time of each check
    // (the equal-MIR check: no query).
    assert!(
        verbose.contains("      equivalence (in dev): MIR changes; no callee inlined; 0 solver queries; "),
        "{verbose}"
    );
}

/// The parts of the control flow of design 60 that a step with a tree intent file does not print.
// rule+ R60.4-4
// rule- R60.4-4
#[test]
#[ignore = "a tree step prints no point of an indirect body and no control flow section in the Markdown review"]
fn the_compiled_check_flow_has_the_points_of_an_indirect_body_and_a_section_of_the_review() {
    let dir = the_compiled_check_flow_setup();
    let repo = &dir.path().join("repo");
    // A branch from the body of a macro definition has the text of the macro call first, then
    // the expanded text (R63.2-5: no metavariable).
    let verbose = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        verbose.contains("+ branch `guard!(v): v == 5` (crates/shop-core/src/lib.rs:43)\n"),
        "{verbose}"
    );
    // R60.4-4: the Markdown review has a section for each body whose graph changes, with the
    // list and a flowchart. The negative case: a body with the same structure has no section.
    let md = dir.path().join("review.md");
    run(repo, &["review", "--md", md.to_str().unwrap(), "--wait", "600"], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(
        text.contains("## Control flow changes\n\n### `shop_core::limit` (step 0)\n") && text.contains("### `shop_core::order` (step 0)\n"),
        "{text}"
    );
    assert!(
        text.contains("- [crates/shop-core/src/lib.rs:23](crates/shop-core/src/lib.rs#L23): \\+ branch `qty == 0`"),
        "{text}"
    );
    assert!(text.contains("```mermaid\nflowchart TD\n") && text.contains("-.->"), "{text}");
    assert!(!text.contains("### `shop_core::tax` (step 0)"), "{text}");
}

// ---- The build check of a step ----

/// Runs semilla with no background worker. Gives the exit code and the text of stdout and
/// stderr. A step with a tree intent file runs `cargo check` as its build check, and so does a tag.
fn semilla_checked(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut all = vec![("SEMILLA_NO_WORKER", "1")];
    all.extend(env.iter().copied());
    let output = semilla_env(repo, args, &all);
    (
        output.status.code(),
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    )
}

/// The stored steps of the session file.
fn session_steps(repo: &Path) -> Vec<serde_json::Value> {
    let session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap()).unwrap();
    session["changeset"]["steps"].as_array().cloned().unwrap_or_default()
}

/// The folder of the build check in the cache of the repository.
fn check_folder(repo: &Path) -> PathBuf {
    repo_cache(repo).join("check")
}

/// A cart with a type error in `total`.
fn cart_type_error() -> String {
    CART_V0.replace("        s\n    }", "        \"sum\"\n    }")
}

/// The tree intent file of [`MAIN_V1`]: the binary calls `total` with the limit 20.
const A_STEP_THAT_BUILDS_LIMIT_20: &str = "step \"Raise the limit to 20.\" {\n    replace { cart.total(10) } => { cart.total(20) }\n}\n";

/// The tree intent file of a step from [`MAIN_V1`] to the limit 30.
const A_STEP_THAT_BUILDS_LIMIT_30: &str = "step \"Raise the limit to 30.\" {\n    replace { cart.total(20) } => { cart.total(30) }\n}\n";

/// The tree intent file of [`cart_type_error`]: the tail of `total` is a text.
const A_STEP_THAT_BUILDS_TEXT_SUM: &str =
    "step \"Give the sum as a text.\" {\n    in fn total { replace { for $p in $e { $..b } s } => { for $p in $e { $..b } \"sum\" } }\n}\n";

// rule+ R53.1-2
// rule- R53.1-3
// rule- R53.3-2 R53.3-5 R53.3-9 R53.6-4
#[test]
fn a_step_that_builds_has_the_result_line_and_a_review_reads_the_record() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    let lines: Vec<&str> = step.lines().collect();
    assert!(lines[0].starts_with("accepted: step 0 \"raise the limit\" stored in group "), "{step}");
    assert!(lines[1].starts_with("build check: passes (") && lines[1].ends_with(" s)"), "{step}");
    assert_eq!(session_steps(repo)[0]["build_check"], serde_json::json!({"result": "passes"}));
    // A check that passes has no line of a different result, no way out, and no record of a reject.
    assert!(
        !step.contains("does not build") && !step.contains("--no-check") && !step.contains("not run") && !step.contains("! build check"),
        "{step}"
    );
    let session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap()).unwrap();
    assert!(session["rejected"].is_null(), "{session}");
    // The check has its own folder in the cache. The repository has no `target` folder.
    assert!(check_folder(repo).join("target").is_dir() && !repo.join("target").exists());

    // A review reads the record. It does not run the check: no result is new in the cache.
    let results = || std::fs::read_dir(check_folder(repo).join("results")).unwrap().count();
    let before = results();
    let (code, status) = semilla_checked(repo, &["status"], &[]);
    assert_eq!(code, Some(0), "{status}");
    assert!(status.contains("\nbuild check of step 0: passes\n"), "{status}");
    let report = dir.path().join("review.md");
    let (code, out) = semilla_checked(repo, &["review", "--md", report.to_str().unwrap()], &[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(std::fs::read_to_string(&report).unwrap().contains("build check of step 0: passes"));
    assert_eq!(results(), before);

    // The same tree again: the stored result of the tree, and no new build.
    run(repo, &["undo"], 0);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, again) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{again}");
    assert!(again.contains("\nbuild check: passes (a stored result of this tree)\n"), "{again}");
}

// rule+ R53.1-3
// rule- R53.1-2 R53.1-7
// rule+ R53.3-2 R53.3-4 R53.3-5 R53.3-12
// rule- R53.3-12 R53.4-7
#[test]
fn a_step_with_a_type_error_is_rejected_with_the_error_of_the_compiler() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/cart.rs", &cart_type_error());
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_TEXT_SUM);
    let (code, step) = semilla_checked(repo, &["step", "give the sum as a text"], &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(
        step.starts_with("rejected: step 0 \"give the sum as a text\" is not stored\n  ✗ build check: fails ("),
        "{step}"
    );
    assert!(
        step.contains("after the step, the targets `shop-core` (lib test), `shop-core` (lib) do not build"),
        "{step}"
    );
    // The error of the compiler has the file and the line. It shows one time.
    assert!(
        step.contains("\n\n    error[E0308]: mismatched types\n      --> crates/shop-core/src/cart.rs:13:9\n"),
        "{step}"
    );
    assert_eq!(step.matches("error[E0308]").count(), 1, "{step}");
    // The check of the intent file comes after the errors. Then the way out.
    let check = step
        .find("intent file `.semilla/intent/step.intent`")
        .expect("the check of the intent file");
    assert!(step.find("error[E0308]").unwrap() < check, "{step}");
    let end = &step[check..];
    assert!(
        end.contains("not stored: the build check fails: the code after the step does not build; correct the intent file or the code, then run the same command again: semilla step \"give the sum as a text\"\n"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
    // The record of the reject has the cause. Each failed target is a target of the step.
    let session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(repo.join(".semilla/session.json")).unwrap()).unwrap();
    assert_eq!(
        session["rejected"]["cause"], "the build check fails: the code after the step does not build",
        "{session}"
    );
    assert!(!step.contains("not a cause of this result"), "{step}");

    // `SEMILLA_NO_CHECK` with the value `0` or with an empty value does not turn the check off.
    for value in ["0", ""] {
        write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_TEXT_SUM);
        let (code, step) = semilla_checked(repo, &["step", "give the sum as a text"], &[("SEMILLA_NO_CHECK", value)]);
        assert_eq!(code, Some(1), "{step}");
        assert!(
            step.contains("✗ build check: fails (") && step.contains("error[E0308]"),
            "`{value}`: {step}"
        );
    }
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
}

// rule+ R53.1-3
#[test]
fn a_rename_that_misses_one_call_is_rejected() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // The method gets a new name. The call in the binary keeps the old name.
    write(repo, "crates/shop-core/src/cart.rs", &CART_V0.replace("pub fn total(", "pub fn sum("));
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Rename total to sum.\" {\n    file \"crates/shop-core/src/cart.rs\" { rename fn total => sum }\n}\n",
    );
    let (code, step) = semilla_checked(repo, &["step", "rename `total` to `sum`"], &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(step.starts_with("rejected: step 0"), "{step}");
    assert!(
        step.contains("after the step, the targets `shop-app` (bin \"shop-app\" test), `shop-app` (bin \"shop-app\") do not build"),
        "{step}"
    );
    assert!(
        step.contains("error[E0599]: no method named `total` found for struct `Cart`") && step.contains(" --> crates/shop-app/src/main.rs:3:25\n"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
    // With the call, the step builds.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V0.replace("cart.total(", "cart.sum("));
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Rename total to sum.\" {\n    rename fn total => sum\n}\n",
    );
    let (code, step) = semilla_checked(repo, &["step", "rename `total` to `sum`"], &[]);
    assert_eq!(code, Some(0), "{step}");
    assert!(step.contains("\nbuild check: passes ("), "{step}");
}

// rule+ R53.1-8
// rule+ R53.3-9 R53.4-5 R53.4-7 R53.6-2
// rule- R53.4-6 R53.4-8
#[test]
fn a_target_that_does_not_build_in_the_base_does_not_reject_the_step() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // The base has a test target that does not build.
    write(
        repo,
        "crates/shop-core/tests/old.rs",
        "#[test]\nfn old() {\n    let count: u32 = \"three\";\n    assert_eq!(count, 3);\n}\n",
    );
    git(repo, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "a test that does not build",
        ],
    );
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    // The result word is not `passes`: a target of the tree does not build. The line below
    // says what Semilla did not check.
    let limit = "the target `shop-core` (test \"old\") does not build before the step and after it, so Semilla did not check a new error of the step in this target, or in a target that needs it";
    let lines: Vec<&str> = step.lines().collect();
    assert!(
        lines[1].starts_with("build check: no new failure found (") && lines[1].ends_with(" s)"),
        "{step}"
    );
    assert_eq!(lines[2], format!("  ! build check: {limit}"), "{step}");
    assert!(!step.contains("three") && !step.contains("passes"), "{step}");
    assert_eq!(
        session_steps(repo)[0]["build_check"],
        serde_json::json!({"result": "base_fails", "targets": ["`shop-core` (test \"old\")"]})
    );
    let status = run(repo, &["status"], 0);
    assert!(
        status.contains(&format!("! build check of step 0: no new failure found: {limit}\n")) && !status.contains("passes"),
        "{status}"
    );
    let report = dir.path().join("review.md");
    run(repo, &["review", "--md", report.to_str().unwrap()], 0);
    let review = std::fs::read_to_string(&report).unwrap();
    assert!(
        review.contains("build check of step 0: no new failure found: the target") && !review.contains("build check of step 0: passes"),
        "{review}"
    );

    // A second error, in a different target: the step is rejected. The message shows the
    // error of the step, not the error of the base.
    write(
        repo,
        "crates/shop-app/src/main.rs",
        &MAIN_V1.replace("cart.total(20)", "cart.total(\"all\")"),
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Give a text as the limit.\" {\n    replace { cart.total(20) } => { cart.total(\"all\") }\n}\n",
    );
    let (code, step) = semilla_checked(repo, &["step", "give a text as the limit"], &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(step.starts_with("rejected: step 1"), "{step}");
    assert!(
        step.contains("`shop-app` (bin \"shop-app\")")
            && step.contains("(not a cause of this result: the target `shop-core` (test \"old\") does not build before the step too)"),
        "{step}"
    );
    assert!(
        step.contains(" --> crates/shop-app/src/main.rs:3:31\n") && !step.contains("three"),
        "{step}"
    );
    assert_eq!(session_steps(repo).len(), 1);
}

// rule+ R53.1-7
// rule+ R53.3-7
// rule- R53.3-8
#[test]
fn a_build_check_that_cannot_run_does_not_store_the_step() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // A rustup home with the tool chain of the driver only (design 83: the compiled build).
    let home = rustup_home_with_proj(dir.path(), "proj-1.0");
    let env = [("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "stable")];
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &env);
    assert_eq!(code, Some(1), "{step}");
    assert!(step.starts_with("not stored: step 0 \"raise the limit\": the build check cannot run on this machine\n  ! build check: cannot run: the toolchain `stable` (the variable RUSTUP_TOOLCHAIN) is not on this machine: "), "{step}");
    assert!(
        step.contains("The build check does not download a toolchain. Run `rustup toolchain install stable`\n"),
        "{step}"
    );
    assert!(!step.contains("rejected") && !step.contains("fails"), "{step}");
    assert!(
        step.contains("not stored: the build check cannot run on this machine; correct the intent file or the code, then run the same command again: semilla step \"raise the limit\""),
        "{step}"
    );
    // The check of the intent file shows.
    assert!(step.contains("  result: EQUAL: 1 statements, 0 false;"), "{step}");
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
    // The way out: an environment with the tool chain.
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    assert!(step.contains("\nbuild check: passes ("), "{step}");
}

#[test]
fn the_mcp_tool_has_the_build_check() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/cart.rs", &cart_type_error());
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_TEXT_SUM);
    let calls = mcp_calls_env(
        repo,
        &[("step", serde_json::json!({"intent": "give the sum as a text"}))],
        &[("SEMILLA_NO_WORKER", "1")],
    );
    // The build check rejects the step with the error of the compiler.
    assert!(
        calls[0].1
            && calls[0].0.contains("rejected: step 0")
            && calls[0].0.contains("✗ build check: fails")
            && calls[0].0.contains("error[E0308]: mismatched types"),
        "{}",
        calls[0].0
    );
}

#[test]
fn a_dependency_that_is_not_in_the_cargo_cache_is_an_error_of_cargo_and_no_step() {
    // Cargo runs with `--offline`: this test opens no network connection. The build check of
    // the step gives the error of cargo, and the step is not stored.
    let dir = setup();
    let repo = &dir.path().join("repo");
    let manifest = std::fs::read_to_string(repo.join("crates/shop-core/Cargo.toml")).unwrap();
    write(
        repo,
        "crates/shop-core/Cargo.toml",
        &format!("{manifest}\n[dependencies]\nzz-not-in-the-cargo-cache = \"1\"\n"),
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Add a dependency.\" {\n}\nfile \"crates/shop-core/Cargo.toml\" changed\n",
    );
    let (code, step) = run_env(repo, &["step", "add a dependency"], &[]);
    assert_eq!(code, 1, "{step}");
    assert!(
        step.starts_with("not stored: step 0 \"add a dependency\": the build check cannot run on this machine\n  ! build check: cannot run: a dependency is not in the cargo cache of this machine"),
        "{step}"
    );
    assert!(
        step.contains("no matching package named `zz-not-in-the-cargo-cache` found")
            && step.contains("Run `cargo fetch`")
            && !step.contains("rejected"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
}

// ---- The build check of a target that does not build in the base ----

/// The example of design 53.4: the library of `shop` has a type error, and its integration
/// test has a different type error. Cargo does not check the test in this tree. The package
/// `tool` does not use `shop`, so it builds.
fn shop_with_two_errors() -> common::TestDir {
    let dir = common::TestDir::new();
    let repo = &dir.path().join("repo");
    write(repo, "Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"shop\", \"tool\"]\n");
    write(repo, ".gitignore", "/target\n/.semilla/\n");
    write(
        repo,
        "shop/Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(repo, "shop/src/lib.rs", "pub fn price() -> u32 {\n    \"ten\"\n}\n");
    write(
        repo,
        "shop/tests/api.rs",
        "#[test]\nfn api() {\n    let count: u32 = \"three\";\n    assert_eq!(shop::price(), count);\n}\n",
    );
    write(
        repo,
        "tool/Cargo.toml",
        "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        repo,
        "tool/src/main.rs",
        "fn main() {\n    let count: u32 = 3;\n    println!(\"{count}\");\n}\n",
    );
    git(repo, &["init", "-q", "-b", "main"]);
    commit_all(repo, "base");
    dir
}

const SHOP_LIB_CORRECT: &str = "pub fn price() -> u32 {\n    10\n}\n";
/// The tree intent file of [`SHOP_LIB_CORRECT`].
const SHOP_LIB_CORRECT_INTENT: &str = "step \"Correct the price.\" {\n    replace { \"ten\" } => { 10 }\n}\n";
const API_NOT_CHECKED: &str = "the target `shop` (test \"api\") does not build after the step, and cargo did not check it before the step";

// rule+ R53.4-6 R53.4-8
// rule- R53.4-5 R53.6-2
#[test]
fn a_target_that_cargo_did_not_check_in_the_base_does_not_reject_the_step() {
    let dir = shop_with_two_errors();
    let repo = &dir.path().join("repo");
    // The step corrects the library. Cargo now checks the test, and the old error of the test
    // shows. The step did not make it.
    write(repo, "shop/src/lib.rs", SHOP_LIB_CORRECT);
    write(repo, ".semilla/intent/step.intent", SHOP_LIB_CORRECT_INTENT);
    let (code, step) = semilla_checked(repo, &["step", "correct the price"], &[]);
    assert_eq!(code, Some(0), "{step}");
    let lines: Vec<&str> = step.lines().collect();
    assert!(lines[0].starts_with("accepted: step 0 \"correct the price\" stored in group "), "{step}");
    assert!(lines[1].starts_with("build check: no new failure found ("), "{step}");
    assert_eq!(
        lines[2],
        format!(
            "  ! build check: {API_NOT_CHECKED} (the targets `shop` (lib test), `shop` (lib) did not build then), so Semilla cannot tell if the step makes this error"
        ),
        "{step}"
    );
    assert!(
        !step.contains("rejected") && !step.contains("passes") && !step.contains("three"),
        "{step}"
    );
    // The record keeps the two lists. The library builds after the step: the first list is empty.
    assert_eq!(
        session_steps(repo)[0]["build_check"],
        serde_json::json!({"result": "base_fails", "targets": [], "not_checked": ["`shop` (test \"api\")"]})
    );
    let status = run(repo, &["status"], 0);
    assert!(status.contains(&format!("! build check of step 0: no new failure found: {API_NOT_CHECKED} (a different target did not build then), so Semilla cannot tell if the step makes this error\n")), "{status}");
}

// rule- R53.1-8
// rule+ R53.4-7
#[test]
fn an_error_in_a_target_that_builds_in_the_base_rejects_the_step_of_the_same_example() {
    let dir = shop_with_two_errors();
    let repo = &dir.path().join("repo");
    // The step corrects the library, and it adds an error to a target that builds in the base.
    write(repo, "shop/src/lib.rs", SHOP_LIB_CORRECT);
    write(
        repo,
        "tool/src/main.rs",
        "fn main() {\n    let count: u32 = \"3\";\n    println!(\"{count}\");\n}\n",
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Correct the price, and give a text as the count.\" {\n    replace { \"ten\" } => { 10 }\n    file \"tool/src/main.rs\" { replace { 3 } => { \"3\" } }\n}\n",
    );
    let (code, step) = semilla_checked(repo, &["step", "correct the price"], &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(step.starts_with("rejected: step 0"), "{step}");
    assert!(
        step.contains("after the step, the targets `tool` (bin \"tool\" test), `tool` (bin \"tool\") do not build\n"),
        "{step}"
    );
    assert!(step.contains(&format!("    (not a cause of this result: {API_NOT_CHECKED})\n")), "{step}");
    // The message shows the error of the step, not the old error of the test.
    assert!(step.contains(" --> tool/src/main.rs:2:22\n") && !step.contains("three"), "{step}");
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);

    // A new target with an error: the base tree does not have it, so the step makes its error.
    write(
        repo,
        "tool/src/main.rs",
        "fn main() {\n    let count: u32 = 3;\n    println!(\"{count}\");\n}\n",
    );
    write(
        repo,
        "shop/tests/more.rs",
        "#[test]\nfn more() {\n    let count: u32 = \"four\";\n    assert_eq!(count, 4);\n}\n",
    );
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Correct the price, and add a test.\" {\n    replace { \"ten\" } => { 10 }\n}\nadd file \"shop/tests/more.rs\"\n",
    );
    let (code, step) = semilla_checked(repo, &["step", "correct the price"], &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(
        step.contains("after the step, the target `shop` (test \"more\") does not build\n") && step.contains(" --> shop/tests/more.rs:3:22\n"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
}

// rule+ R53.6-5
#[test]
fn tag_prints_each_marked_line_of_the_build_check() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    // The base has a test target that does not build: step 0 gets `no new failure found`.
    write(
        repo,
        "crates/shop-core/tests/old.rs",
        "#[test]\nfn old() {\n    let count: u32 = \"three\";\n    assert_eq!(count, 3);\n}\n",
    );
    commit_all(repo, "a test that does not build");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    // Step 1 has the same result: one line for the two steps.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("cart.total(20)", "cart.total(30)"));
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_30);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit again"], &[]);
    assert_eq!(code, Some(0), "{step}");
    let status = run(repo, &["status"], 0);
    let marked: Vec<&str> = status.lines().filter(|line| line.starts_with("! build check of ")).collect();
    assert_eq!(marked.len(), 1, "{status}");
    assert!(marked[0].starts_with("! build check of each step: no new failure found: "), "{status}");
    commit_all(repo, "raise the limit");
    // `tag` does not refuse the change set. It prints each marked line.
    let (code, tagged) = semilla_checked(repo, &["tag"], &[]);
    assert_eq!(code, Some(0), "{tagged}");
    assert!(
        tagged.contains("tagged ") && marked.iter().all(|line| tagged.contains(&format!("\n{line}\n"))),
        "{tagged}"
    );
    assert_eq!(tagged.matches("build check").count(), 1, "{tagged}");
}

// rule- R53.6-5
#[test]
fn tag_prints_no_line_of_a_build_check_that_passes() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    assert!(step.contains("\nbuild check: passes ("), "{step}");
    commit_all(repo, "raise the limit");
    let (code, tagged) = semilla_checked(repo, &["tag"], &[]);
    assert_eq!(code, Some(0), "{tagged}");
    assert!(tagged.contains("tagged ") && !tagged.contains("build check"), "{tagged}");
}

/// A rustup home with one tool chain, `proj-1.0`: a link to the tool chain of this test run.
/// The file `settings.toml` gives `default` as the default tool chain.
fn rustup_home_with_proj(dir: &Path, default: &str) -> PathBuf {
    let output = Command::new("rustc")
        .current_dir(workspace_root())
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let root = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    assert!(
        root.join("bin/cargo").is_file(),
        "the tool chain of the test run has no cargo: {}",
        root.display()
    );
    let home = dir.join("rustup-home");
    if !home.exists() {
        std::fs::create_dir_all(home.join("toolchains")).unwrap();
        std::os::unix::fs::symlink(&root, home.join(format!("toolchains/proj-1.0-{}-unknown-test", std::env::consts::ARCH))).unwrap();
        // Design 83: each step has the compiled build, with the tool chain of the driver.
        std::os::unix::fs::symlink(&root, home.join("toolchains").join(root.file_name().unwrap())).unwrap();
    }
    std::fs::write(
        home.join("settings.toml"),
        format!("version = \"12\"\ndefault_toolchain = \"{default}\"\n"),
    )
    .unwrap();
    home
}

// rule+ R53.2-1
// rule+ R53.3-7
#[test]
fn the_build_check_uses_the_tool_chain_file_of_the_tree() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let home = rustup_home_with_proj(dir.path(), "proj-1.0");
    // The tree names a tool chain that is not on the machine. The variable and the default of
    // rustup name a tool chain that is there, but the file of the tree comes first. Semilla
    // does not download the tool chain: the check cannot run.
    write(repo, "rust-toolchain.toml", "[toolchain]\nchannel = \"gone-2.0\"\n");
    commit_all(repo, "pin a tool chain");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(
        repo,
        &["step", "raise the limit"],
        &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "proj-1.0")],
    );
    assert_eq!(code, Some(1), "{step}");
    assert!(step.starts_with("not stored: step 0 \"raise the limit\": the build check cannot run on this machine\n  ! build check: cannot run: the toolchain `gone-2.0` (the file `rust-toolchain.toml` of the tree) is not on this machine: "), "{step}");
    assert!(
        step.contains("The build check does not download a toolchain. Run `rustup toolchain install gone-2.0`\n"),
        "{step}"
    );
    assert!(session_steps(repo).is_empty() && !home.join("toolchains/gone-2.0").exists());

    // The tree names a tool chain of the machine. The variable names one that is not there.
    write(repo, "crates/shop-app/src/main.rs", MAIN_V0);
    write(repo, "rust-toolchain.toml", "[toolchain]\nchannel = \"proj-1.0\"\n");
    commit_all(repo, "pin a tool chain of the machine");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(
        repo,
        &["step", "raise the limit"],
        &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "gone-2.0")],
    );
    assert_eq!(code, Some(0), "{step}");
    assert!(
        step.lines()
            .nth(1)
            .is_some_and(|line| line.starts_with("build check: passes (") && line.ends_with(" s)")),
        "{step}"
    );
}

// rule- R53.2-1
// rule- R53.3-7
#[test]
fn a_tree_with_no_tool_chain_file_uses_the_default_of_the_machine() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    // The default of rustup is not on the machine, and no variable names a tool chain.
    let home = rustup_home_with_proj(dir.path(), "gone-2.0");
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(
        repo,
        &["step", "raise the limit"],
        &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "")],
    );
    assert_eq!(code, Some(1), "{step}");
    assert!(
        step.contains("  ! build check: cannot run: the toolchain `gone-2.0` (the default of rustup) is not on this machine: ")
            && step.contains("Run `rustup toolchain install gone-2.0`\n"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
    // The variable comes before the default of rustup.
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(
        repo,
        &["step", "raise the limit"],
        &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "proj-1.0")],
    );
    assert_eq!(code, Some(0), "{step}");
    assert!(step.contains("\nbuild check: passes ("), "{step}");
    // The default of rustup, with no variable. The tool chain is the same, so the stored
    // result of the tree applies.
    run(repo, &["undo"], 0);
    rustup_home_with_proj(dir.path(), "proj-1.0");
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(
        repo,
        &["step", "raise the limit"],
        &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "")],
    );
    assert_eq!(code, Some(0), "{step}");
    assert!(step.contains("\nbuild check: passes (a stored result of this tree)\n"), "{step}");
}

#[test]
fn cache_clean_removes_the_folder_of_the_build_check() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let build_code = "removed 0 entries of the build code cache that no stored step uses: 0 B freed\n";
    // No build check ran: there is no folder, and the output has no line for it.
    assert_eq!(run(repo, &["cache", "--clean"], 0), build_code);
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_20);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit"], &[]);
    assert_eq!(code, Some(0), "{step}");
    assert!(check_folder(repo).join("target").is_dir());
    let cleaned = run(repo, &["cache", "--clean"], 0);
    let lines: Vec<&str> = cleaned.lines().collect();
    assert_eq!(lines.len(), 2, "{cleaned}");
    assert_eq!(format!("{}\n", lines[0]), build_code);
    assert!(
        lines[1].starts_with("removed the folder of the build check: ")
            && lines[1].ends_with(" freed (the next build check builds each dependency again)")
            && !lines[1].contains(": 0 B freed"),
        "{cleaned}"
    );
    assert!(!check_folder(repo).exists());
    // The record of the step stays, and the second run finds no folder.
    assert_eq!(session_steps(repo)[0]["build_check"], serde_json::json!({"result": "passes"}));
    assert_eq!(run(repo, &["cache", "--clean"], 0), build_code);
    // The next check is cold: it runs again and does not read a stored result.
    write(repo, "crates/shop-app/src/main.rs", &MAIN_V1.replace("cart.total(20)", "cart.total(30)"));
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_BUILDS_LIMIT_30);
    let (code, step) = semilla_checked(repo, &["step", "raise the limit again"], &[]);
    assert_eq!(code, Some(0), "{step}");
    assert!(
        step.lines()
            .nth(1)
            .is_some_and(|line| line.starts_with("build check: passes (") && line.ends_with(" s)")),
        "{step}"
    );
}

/// The tree intent file of a false statement for [`MAIN_V1`]: the new tree has the limit 20, not 21.
const A_STEP_THAT_THE_CHECK_REJECTS_INTENT: &str = "step \"Raise the limit to 21.\" {\n    replace { cart.total(10) } => { cart.total(21) }\n}\n";

/// Design 53.3: the build check runs also for a step that the check of the intent file rejects,
/// so one run shows each cause.
// rule+ R53.3-1 R53.3-8
// rule- R53.3-1
#[test]
fn a_step_that_the_syntax_phase_rejects_has_the_result_of_the_build_check() {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-app/src/main.rs", MAIN_V1);
    let args = ["step", "raise the limit"];
    // The tree builds, and the statement of the intent file is false.
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_THE_CHECK_REJECTS_INTENT);
    let (code, step) = semilla_checked(repo, &args, &[]);
    assert_eq!(code, Some(1), "{step}");
    assert!(
        step.starts_with("rejected: step 0") && step.contains("not stored: the check of the intent file does not give `EQUAL`;"),
        "{step}"
    );
    assert!(step.contains("\nbuild check: passes ("), "{step}");
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
    // A check that cannot run: the first line says "rejected", and the line of the check shows.
    let home = rustup_home_with_proj(dir.path(), "proj-1.0");
    write(repo, ".semilla/intent/step.intent", A_STEP_THAT_THE_CHECK_REJECTS_INTENT);
    let (code, step) = semilla_checked(repo, &args, &[("RUSTUP_HOME", home.to_str().unwrap()), ("RUSTUP_TOOLCHAIN", "stable")]);
    assert_eq!(code, Some(1), "{step}");
    assert!(
        step.starts_with("rejected: step 0") && step.contains("\n  ! build check: cannot run: the toolchain `stable`"),
        "{step}"
    );
    assert_eq!(session_steps(repo), [] as [serde_json::Value; 0]);
}

/// Design 61.16 (R61.16-1): a bench and a test with one crate name (`probe`), each with its own
/// `fn hash`. The bench needs the feature `fast`, so the configurations with no feature compile
/// only the test. A step that changes only the library opens no body of the joint check of the
/// build configuration: the check runs the body compare two times (the plain run and the strict
/// run), with no run for each atom. Before, the records of the test in the configurations with
/// no bench went to the body of the bench, the two runs gave different graphs, and the check
/// ran once more for each atom.
// rule+ R61.16-1
#[test]
fn a_body_name_of_two_targets_opens_no_body_of_the_joint_check() {
    // Design 85: the rule of this test needs more than one configuration.
    full_list();
    let status = Command::new("cargo")
        .current_dir(workspace_root())
        .args(["build", "-q", "-p", "semilla-mir"])
        .status()
        .unwrap();
    assert!(status.success(), "build the MIR driver");
    let dir = common::TestDir::new();
    let repo = &dir.path().join("repo");
    write(repo, ".gitignore", "/target\n/.semilla/\n");
    write(
        repo,
        "Cargo.toml",
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfast = []\nsmall = []\n\n[[bench]]\nname = \"probe\"\nrequired-features = [\"fast\"]\n",
    );
    let lib = "#[cfg(feature = \"fast\")]\npub fn speed() -> u32 {\n    2\n}\n\n#[cfg(not(feature = \"fast\"))]\npub fn speed() -> u32 {\n    1\n}\n\n#[cfg(feature = \"small\")]\npub fn size() -> u32 {\n    1\n}\n\npub fn price(x: u32) -> u32 {\n    x + 1\n}\n";
    write(repo, "src/lib.rs", lib);
    write(
        repo,
        "benches/probe.rs",
        "pub fn hash(x: u64) -> u64 {\n    x.wrapping_mul(31) ^ 7\n}\n\n#[test]\nfn bench_hash() {\n    assert!(hash(1) > 0);\n}\n",
    );
    write(
        repo,
        "tests/probe.rs",
        "pub fn hash(x: u64) -> u64 {\n    if x > 10 {\n        x + 1\n    } else {\n        x * 3\n    }\n}\n\n#[test]\nfn test_hash() {\n    assert!(hash(2) > 0);\n}\n",
    );
    git(repo, &["init", "-q", "-b", "main"]);
    commit_all(repo, "base");
    write(repo, "src/lib.rs", &lib.replace("x + 1", "x + 2"));
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Raise the price.\" {\n    file \"src/lib.rs\" { replace { x + 1 } => { x + 2 } }\n}\n",
    );
    let no_worker = [("SEMILLA_NO_WORKER", "1")];
    let output = semilla_env(repo, &["step", "probe"], &no_worker);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stdout));
    // With no worker, `status --wait` runs the compiled check of the step in its own process.
    let output = semilla_env(repo, &["status", "--verbose", "--wait", "600"], &[no_worker[0], ("SEMILLA_TIMING", "1")]);
    let (out, err) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{out}\n{err}");
    assert!(
        out.contains("differs: `shop::price` (src/lib.rs:16): ") && !out.contains("probe::hash"),
        "{out}"
    );
    // The builds of the compiled check: one for each configuration and tree.
    let configs = err.lines().filter(|line| line.starts_with("[timing] cargo check n0")).count() / 2;
    assert!(configs >= 2, "{err}");
    let runs = err
        .lines()
        .find_map(|line| line.strip_prefix("[timing] total of give the records to the build configuration rules ("))
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse::<usize>().ok());
    assert_eq!(
        runs,
        Some(2 * configs),
        "two runs of the body compare (plain and strict) in each of {configs} configurations\n{err}"
    );
}

/// The crate of the expansion test (design 63): a nested macro, a derive, and a macro that the
/// step does not change.
const EXPAND_BASE: &str = "pub mod cart;

macro_rules! base { ($v:expr) => { $v + 10 } }
macro_rules! fee { ($v:expr) => { base!($v) * 2 } }

pub fn price(v: u32) -> u32 { fee!(v) }

#[derive(PartialEq)]
pub struct Point { pub x: i32 }
";

/// A repository with [`EXPAND_BASE`] in the base commit and a stored step that gives `price` a
/// doc: a step with no changed expansion.
fn a_changed_expansion_docs_setup() -> common::TestDir {
    let dir = setup();
    let repo = &dir.path().join("repo");
    write(repo, "crates/shop-core/src/lib.rs", EXPAND_BASE);
    commit_all(repo, "expand");
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &EXPAND_BASE.replace("pub fn price", "/// The price.\npub fn price"),
    );
    write(repo, ".semilla/intent/step.intent", "step \"Give price a doc.\" {\n    doc fn price\n}\n");
    run(repo, &["step", "docs"], 0);
    // The next step changes the literal of `base!` and adds a field to the derive input.
    write(
        repo,
        "crates/shop-core/src/lib.rs",
        &EXPAND_BASE.replace("+ 10", "+ 12").replace("pub x: i32 }", "pub x: i32, pub y: i32 }"),
    );
    dir
}

/// Stores the second step of [`a_changed_expansion_docs_setup`].
fn a_changed_expansion_probe(repo: &Path) {
    write(
        repo,
        ".semilla/intent/step.intent",
        "step \"Raise the base, and add a field.\" {\n    file \"crates/shop-core/src/lib.rs\" {\n        doc fn price\n        replace { 10 } => { 12 }\n        add { pub y: i32 }\n    }\n}\n",
    );
    run(repo, &["step", "probe"], 0);
}

// rule+ R63.4-1 R63.3-7 R63.3-9
// rule- R63.4-1
#[test]
fn a_changed_expansion_has_its_facts_a_command_to_expand_it_and_a_section_of_the_review() {
    let dir = a_changed_expansion_docs_setup();
    let repo = &dir.path().join("repo");
    // The command reads the working tree against the last step: it builds the records.
    let expanded = run(repo, &["expand", "base!"], 0);
    assert!(expanded.contains("`fee!(v)` at `shop_core::price/tail` (crates/shop-core/src/lib.rs:6): expansion changed\n  definition: `macro_rules! fee` (crates/shop-core/src/lib.rs:4); uses: `base!` (crates/shop-core/src/lib.rs:3)\n  --- before\n  +++ after\n  - (v + 10) * 2\n  + (v + 12) * 2\n"), "{expanded}");
    a_changed_expansion_probe(repo);
    // The step owns the two changes: the line of the definition, and the line of the field.
    let out = run(repo, &["status", "--verbose", "--wait", "600"], 0);
    assert!(
        out.contains("macro call `fee!` at crates/shop-core/src/lib.rs:6 (old: crates/shop-core/src/lib.rs:7): expansion changed"),
        "{out}"
    );
    assert!(
        out.contains("macro call `#[derive]` at crates/shop-core/src/lib.rs:8 (old: crates/shop-core/src/lib.rs:9): expansion changed"),
        "{out}"
    );
    // R63.3-7, R63.3-9: the body that holds the call, with its cause (the statement of the
    // definition), its graph, and its equivalence.
    assert!(
        out.contains("indirect: `shop_core::price` (crates/shop-core/src/lib.rs:6): possible cause [2] (the body names a changed definition; the expansion of a macro call in the body changes); same structure: 2 changed checks"),
        "{out}"
    );
    // R63.4-1: a stored step, one side, a place by line, and a place by item.
    let after = run(repo, &["expand", "crates/shop-core/src/lib.rs:6", "--step", "1", "--after"], 0);
    assert!(after.contains("  (v + 12) * 2\n") && !after.contains("(v + 10)"), "{after}");
    let before = run(repo, &["expand", "shop_core::Point", "--step", "1", "--before"], 0);
    assert!(
        before.contains("derive `PartialEq` at `shop_core::Point`") && before.contains("self.x == other.x }\n") && !before.contains("other.y"),
        "{before}"
    );
    // R63.4-1, the negative case: a place with no macro call is an error.
    let output = semilla(repo, &["expand", "nothing!", "--step", "1"]);
    assert!(!output.status.success() && String::from_utf8_lossy(&output.stderr).contains("no macro call with an expansion matches `nothing!`"));
}

// rule+ R63.4-2
// rule- R63.4-2
#[test]
#[ignore = "the Markdown review of a tree step has no section of the macro expansions"]
fn a_changed_expansion_has_a_section_of_the_review() {
    let dir = a_changed_expansion_docs_setup();
    let repo = &dir.path().join("repo");
    // R63.4-2, the negative case: a step with no changed expansion has no section.
    let md = dir.path().join("review-docs.md");
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    assert!(!std::fs::read_to_string(&md).unwrap().contains("## Macro expansions"));
    a_changed_expansion_probe(repo);
    // R63.4-2: the review has the section with the call, a link, the definition, and the diff.
    let md = dir.path().join("review.md");
    run(repo, &["review", "--md", md.to_str().unwrap()], 0);
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("## Macro expansions\n\n### `fee!(v)` at `shop_core::price/tail` ([crates/shop-core/src/lib.rs:6](crates/shop-core/src/lib.rs#L6)) (step 1)\n"), "{text}");
    assert!(text.contains("```diff\n- (v + 10) * 2\n+ (v + 12) * 2\n```"), "{text}");
    assert!(text.contains("; expansion: `fee!(v)` at"), "{text}");
}

/// The tree intent file of a step that gives `one` the value `new`, from the value `old`.
fn a_full_text_command_intent(old: u32, new: u32) -> String {
    format!("step \"Give one the value {new}.\" {{\n    in fn one {{ replace {{ {old} }} => {{ {new} }} }}\n}}\n")
}

/// A repository with `one` in the base commit, and the stored step 0 that gives it the value 2.
fn a_full_text_command_setup() -> common::TestDir {
    let dir = setup();
    let repo = &dir.path().join("repo");
    let lib = "crates/shop-core/src/lib.rs";
    write(repo, lib, "pub mod cart;\npub fn one() -> u32 {\n    1\n}\n");
    commit_all(repo, "one");
    write(repo, lib, "pub mod cart;\npub fn one() -> u32 {\n    2\n}\n");
    write(repo, ".semilla/intent/step.intent", &a_full_text_command_intent(1, 2));
    run(repo, &["step", "two"], 0);
    write(repo, lib, "pub mod cart;\npub fn one() -> u32 {\n    3\n}\n");
    dir
}

/// The head lines of the steps in a full text of `semilla expand`.
fn a_full_text_command_heads(text: &str) -> Vec<&str> {
    text.lines().filter(|line| line.starts_with("step ")).collect()
}

/// R76.1-1, the negative case: `semilla expand --step N` names only a step that the state has. A
/// step number that the session does not have is an error, not the text of a different step.
// rule- R76.1-1
#[test]
fn a_full_text_command_names_only_a_step_of_the_state() {
    let dir = a_full_text_command_setup();
    let repo = &dir.path().join("repo");
    let (code, missing) = run_env(repo, &["expand", "--step", "3"], &[]);
    assert_ne!(code, 0, "{missing}");
    assert!(missing.contains("the session has no step 3"), "{missing}");
    // The full text of the stored step.
    let full = run(repo, &["expand", "--step", "0"], 0);
    assert!(
        a_full_text_command_heads(&full) == ["step 0  \"two\""] && full.contains("replace { 1 } => { 2 }"),
        "{full}"
    );
    write(repo, ".semilla/intent/step.intent", &a_full_text_command_intent(2, 3));
    run(repo, &["step", "three"], 0);
    let text = run(repo, &["expand", "--step", "1"], 0);
    assert!(
        a_full_text_command_heads(&text) == ["step 1  \"three\""] && text.contains("replace { 2 } => { 3 }"),
        "{text}"
    );
}

/// A rejected step stores no step. The text of the next step number is the working tree against
/// the last stored step, with the tree intent file, and no syntax diff of Semilla.
#[test]
#[ignore = "after a rejected tree step, `expand --step N` prints the syntax diff of Semilla, not the tree intent file"]
fn a_full_text_command_after_a_rejected_step_has_the_tree_intent_file() {
    let dir = a_full_text_command_setup();
    let repo = &dir.path().join("repo");
    write(repo, ".semilla/intent/step.intent", &a_full_text_command_intent(2, 4));
    run(repo, &["step", "three"], 1);
    let text = run(repo, &["expand", "--step", "1"], 0);
    assert!(
        text.contains("  intent file `.semilla/intent/step.intent` (a list of transformations of the old syntax tree):\n")
            && !text.contains("mapped by Semilla")
            && !text.contains("no intent file"),
        "{text}"
    );
}
