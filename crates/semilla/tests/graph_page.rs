//! [R155-9] The commands that write the graph page of two source trees. The browser tests of the
//! page are in `scripts/test-graph-page.py`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A new folder for the files of one test.
struct Place(tempfile::TempDir);

impl Place {
    fn new() -> Self {
        Self(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
}

/// The review of the test project, with some options. `program` is the program that the command
/// uses as rust-analyzer.
fn review(program: &str, options: &[&str], page: &Path) -> Output {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/graph_page_fixture");
    Command::new(env!("CARGO_BIN_EXE_semilla"))
        .args(["intent", "review"])
        .args(["old", "new", "step.intent"].map(|name| project.join(name)))
        .args(options)
        .arg(page)
        .env("SEMILLA_RUST_ANALYZER", program)
        .output()
        .unwrap()
}

fn state(page: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(page.join("graph/state.json")).unwrap()).unwrap()
}

#[test]
fn a_page_with_no_analyzer_has_the_first_data_and_says_why() {
    let place = Place::new();
    let page = place.path("page");
    let output = review("/no/such/program", &["--no-analyzer", "--graph-folder"], &page);
    assert!(output.status.success(), "{output:?}");
    let state = state(&page);
    assert_eq!((&state["facts"], &state["data"]), (&"none".into(), &"first".into()));
    assert!(state["note"].as_str().unwrap().contains("--no-analyzer"), "{state}");
    assert_eq!(state["steps"][0]["step"], 1);
    for file in [
        "index.html",
        "main.js",
        "base.css",
        "graph/first/1/index.json.gz",
        "graph/first/1/names.json.gz",
    ] {
        assert!(page.join(file).is_file(), "{file}");
    }
}

/// A review must not stop when rust-analyzer has a defect. The page tells the reviewer.
#[test]
fn a_failure_of_the_analyzer_gives_a_page_with_a_note() {
    let place = Place::new();
    let page = place.path("page");
    let output = review("/no/such/program", &["--graph-folder"], &page);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("/no/such/program"), "{output:?}");
    let state = state(&page);
    assert_eq!((&state["facts"], &state["data"]), (&"none".into(), &"first".into()));
    assert!(state["note"].as_str().unwrap().contains("rust-analyzer did not complete"), "{state}");
}

/// The change has files of two languages, and the server of one of them is missing. The page has
/// the facts of the other one. The test does nothing when `ty` is missing too, and
/// `SEMILLA_LANGUAGE_SERVER_TESTS=required` makes it fail then.
#[test]
fn a_missing_server_leaves_the_facts_of_the_other_languages() {
    let ty = std::env::var("SEMILLA_TY").unwrap_or("ty".to_string());
    let required = std::env::var("SEMILLA_LANGUAGE_SERVER_TESTS").is_ok_and(|value| value == "required");
    if Command::new(&ty).arg("--version").output().is_err() {
        assert!(!required, "the test requires {ty}");
        return;
    }
    let place = Place::new();
    let write = |path: &str, text: &str| {
        let path = place.path(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for (tree, value) in [("old", 1), ("new", 2)] {
        write(&format!("{tree}/a.py"), &format!("rate = {value}\n"));
        write(&format!("{tree}/b.ts"), &format!("export const size = {value}\n"));
    }
    write(
        "step.intent",
        "file \"a.py\" { replace { 1 } => { 2 } }\nfile \"b.ts\" { replace { 1 } => { 2 } }\n",
    );
    let page = place.path("page");
    let output = Command::new(env!("CARGO_BIN_EXE_semilla"))
        .args(["intent", "review"])
        .args(["old", "new", "step.intent"].map(|name| place.path(name)))
        .arg("--graph-folder")
        .arg(&page)
        .env("SEMILLA_TSC", "/no/such/program")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let state = state(&page);
    assert_eq!((&state["facts"], &state["data"]), (&"ready".into(), &"full".into()));
    let wanted = "The names and the types of the TypeScript and JavaScript files are not available: tsc did not complete.";
    assert!(state["note"].as_str().unwrap().starts_with(wanted), "{state}");
}

#[test]
fn the_page_can_be_one_file_and_replaces_no_file() {
    let place = Place::new();
    let page = place.path("page.html");
    let write = || review("/no/such/program", &["--no-analyzer", "--graph"], &page);
    let output = write();
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read(&page).unwrap();
    assert!(String::from_utf8_lossy(&text).contains("id=\"graph-data\""));
    assert!(!write().status.success());
    assert_eq!(std::fs::read(&page).unwrap(), text);
}
