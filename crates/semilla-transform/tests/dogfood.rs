//! The dogfood set: each reviewed pull request of this repository is a test of the check.
//!
//! The test runs the list `tests/dogfood/list.tsv` with the runner of the library
//! ([`SetList::run`]), the same runner as the command `spike-transform set`. Each row must pass:
//! the check accepts the file, each pair that is not kept names a statement, the three origin
//! properties hold, and the full map is full. The test prints the result line of each row, with no digest of the
//! review texts (`view=off`). See `tests/dogfood/README.md`.
//!
//! - `SEMILLA_DOGFOOD_GIT_DIR`: the git folder. Else the `.git` folder of the workspace root.
//! - `SEMILLA_DOGFOOD=required`: a missing commit is a failure. Else each row with no commits
//!   gets the word `SKIPPED`, and the test passes.
//! - `SEMILLA_DOGFOOD_ONLY=ID`: the test checks only the row with that id.

use std::io::Write;
use std::path::{Path, PathBuf};

use semilla_transform::{SetList, SetOptions};

#[test]
fn each_pull_request_of_the_set_is_accepted_on_its_two_trees() {
    let list = SetList::read(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dogfood/list.tsv"))).unwrap_or_else(|error| panic!("{error}"));
    let options = SetOptions {
        git_dir: std::env::var_os("SEMILLA_DOGFOOD_GIT_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git"), PathBuf::from),
        required: std::env::var("SEMILLA_DOGFOOD").is_ok_and(|value| value == "required"),
        cache: None,
        only: std::env::var("SEMILLA_DOGFOOD_ONLY").ok(),
        split: None,
        view: false,
        timeout: SetOptions::DEFAULT_TIMEOUT,
    };
    // The lines go to the standard error stream, also when the test passes: the test harness
    // captures only the print macros. The reason of a skipped row follows its line. A panic of a
    // row prints no panic message during the run: the row gets the word `PANIC` and a reason.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let results = list.run(&options, |result| {
        let _ = writeln!(std::io::stderr(), "{}", result.line);
        if result.passed && !result.reason.is_empty() {
            let _ = writeln!(std::io::stderr(), "{}", result.reason);
        }
    });
    std::panic::set_hook(hook);
    assert!(!results.is_empty(), "the list has no row to check");
    let failures: Vec<&str> = results
        .iter()
        .filter(|result| !result.passed)
        .map(|result| result.reason.as_str())
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} pull requests fail:\n\n{}",
        failures.len(),
        results.len(),
        failures.join("\n\n")
    );
}
