//! The dogfood set: each reviewed pull request of this repository is a test of the check.
//!
//! Each row of `tests/dogfood/list.tsv` names a pull request, the merge commit of it on `main`
//! (the new tree), and its accepted intent file. The old tree is the first parent of the
//! commit. The check must accept the file, each pair that is not kept must name a statement,
//! and the three origin properties must hold (see "The origin of a token" in `README.md`).
//! The test reads the two trees from the history with `git archive` and the `tar`
//! program, and the check must accept the file on them. See `tests/dogfood/README.md`.
//!
//! - `SEMILLA_DOGFOOD_GIT_DIR`: the git folder. Else the `.git` folder of the workspace root.
//! - `SEMILLA_DOGFOOD=required`: a missing history is a failure. Else each pull request with
//!   no history gets a skip line, and the test passes.
//! - `SEMILLA_DOGFOOD_ONLY=NUMBER`: the test checks only the row of that pull request.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use semilla_transform::{Files, Mapping, Pair, PairKind, Place};

/// The folder of the set.
const SET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dogfood");

/// One row of the list: a pull request of the set.
struct Row {
    number: String,
    commit: String,
    intent: String,
}

/// The git folder that holds the history of `main`, and the rule for a missing history.
struct History {
    git_dir: PathBuf,
    required: bool,
}

/// A temporary folder that holds the two trees of one row. The folder goes away with the value.
struct Scratch {
    root: PathBuf,
}

/// The result of one row. A skipped row has printed its skip line.
enum Outcome {
    Passed,
    Skipped,
    Failed(String),
}

/// The check of one row on the two trees of its pull request.
struct Check<'a> {
    row: &'a Row,
    history: &'a History,
}

impl Row {
    /// The rows of the list, or only the row of `SEMILLA_DOGFOOD_ONLY`. A line that starts with
    /// `#` is a comment.
    fn list() -> Vec<Row> {
        let path = format!("{SET}/list.tsv");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        let only = std::env::var("SEMILLA_DOGFOOD_ONLY").ok();
        text.lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(Row::parse)
            .filter(|row| only.as_ref().is_none_or(|number| *number == row.number))
            .collect()
    }

    fn parse(line: &str) -> Row {
        let [number, commit, intent] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("list.tsv: a row must have 3 fields that a tab separates: `{line}`");
        };
        Row {
            number: number.to_string(),
            commit: commit.to_string(),
            intent: intent.to_string(),
        }
    }
}

impl History {
    fn from_env() -> History {
        let git_dir =
            std::env::var_os("SEMILLA_DOGFOOD_GIT_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git"), PathBuf::from);
        let required = std::env::var("SEMILLA_DOGFOOD").is_ok_and(|value| value == "required");
        History { git_dir, required }
    }

    /// A git command that reads the history and writes no lock file.
    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.arg("--git-dir").arg(&self.git_dir).env("GIT_OPTIONAL_LOCKS", "0");
        command
    }

    /// The reason why the history cannot give the two trees of `commit`, if there is one.
    fn missing(&self, commit: &str) -> Option<String> {
        if !self.git_dir.exists() {
            return Some(format!("no git folder at `{}`", self.git_dir.display()));
        }
        let found = self
            .git()
            .args(["cat-file", "-e", &format!("{commit}^1^{{commit}}")])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        (!found).then(|| format!("the commit {commit} or its first parent is not in `{}`", self.git_dir.display()))
    }

    /// Writes the tree of `revision` into the folder `into`.
    fn extract(&self, revision: &str, into: &Path) -> Result<(), String> {
        let archive = into.with_extension("tar");
        std::fs::create_dir_all(into).map_err(|error| format!("{}: {error}", into.display()))?;
        let output = self.git().args(["archive", "--format=tar", "-o"]).arg(&archive).arg(revision).output();
        Outcome::program("git archive", output)?;
        let output = Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(into).output();
        Outcome::program("tar", output)
    }
}

impl Scratch {
    fn new(number: &str) -> Result<Scratch, String> {
        let root = std::env::temp_dir().join(format!("semilla-dogfood-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&root).map_err(|error| format!("{}: {error}", root.display()))?;
        Ok(Scratch { root })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Outcome {
    /// An error with the output of a program that fails to start or fails.
    fn program(name: &str, output: std::io::Result<std::process::Output>) -> Result<(), String> {
        let output = output.map_err(|error| format!("{name}: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!("{name} fails: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }

    /// The text of a failure, or `None` for a row that passes or is skipped.
    fn failure(&self) -> Option<&str> {
        match self {
            Outcome::Failed(text) => Some(text),
            Outcome::Passed | Outcome::Skipped => None,
        }
    }
}

impl Check<'_> {
    fn run(&self) -> Outcome {
        let number = &self.row.number;
        let Some(reason) = self.history.missing(&self.row.commit) else {
            return self
                .compare()
                .map_or_else(|error| Outcome::Failed(format!("pull request {number}: {error}")), |()| Outcome::Passed);
        };
        if self.history.required {
            return Outcome::Failed(format!("pull request {number}: the dogfood set needs the history of `main`: {reason}"));
        }
        Check::say(&format!("pull request {number}: skipped: {reason}"));
        Outcome::Skipped
    }

    /// The check of the intent file on the two trees: accepted, equal, and each pair that is not
    /// kept names a statement.
    fn compare(&self) -> Result<(), String> {
        let scratch = Scratch::new(&self.row.number)?;
        let (old_dir, new_dir) = (scratch.root.join("old"), scratch.root.join("new"));
        self.history.extract(&format!("{}^1", self.row.commit), &old_dir)?;
        self.history.extract(&self.row.commit, &new_dir)?;
        let load = |dir: &Path| Files::load(dir).map_err(|error| format!("{}: {error}", dir.display()));
        let (old, new) = (load(&old_dir)?, load(&new_dir)?);
        let path = format!("{SET}/{}", self.row.intent);
        let text = std::fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))?;
        let start = Instant::now();
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: &text,
        }
        .check();
        let seconds = start.elapsed().as_secs_f64();
        let line = verdict.result_line();
        Check::say(&format!("pull request {}: {line} ({seconds:.2} s)", self.row.number));
        if !verdict.accepted() || !verdict.equal() {
            let first = verdict.answers().into_iter().next().unwrap_or_default();
            return Err(format!("the check does not accept `{}`:\n{line}\n{first}", self.row.intent));
        }
        let pairs = verdict.pairs().unwrap_or_default();
        pairs.iter().find(|pair| Check::unnamed(pair)).map_or(Ok(()), |pair| {
            Err(format!("a {:?} pair names no statement: {}", pair.kind, Check::places(pair)))
        })?;
        let origins = verdict.origin_properties().map_or_else(String::new, |properties| properties.line());
        Check::say(&format!("pull request {}: {origins}", self.row.number));
        // The two properties of the review view, as a measure: the test does not ask them.
        let view = verdict.view_lines().map_or_else(String::new, |lines| lines.text());
        view.lines()
            .filter(|line| line.starts_with("view "))
            .for_each(|line| Check::say(&format!("pull request {}: {line}", self.row.number)));
        let holds = ["one answer: yes", "two ways agree: yes", "node images agree: yes"]
            .iter()
            .all(|part| origins.contains(part));
        holds.then_some(()).ok_or_else(|| format!("an origin property fails: {origins}"))
    }

    /// True for a pair that is not kept and that no statement writes, removes, or carries.
    fn unnamed(pair: &Pair) -> bool {
        pair.kind != PairKind::Kept && pair.statements.iter().all(|statement| statement.number == 0)
    }

    /// The first old place and the first new place of a pair, as `FILE:LINE PATH`.
    fn places(pair: &Pair) -> String {
        let place = |side: &str, place: &Place| format!("{side} {}:{} {}", place.file, place.lines.0, place.path);
        let old = pair.old.first().map(|at| place("old", at));
        let new = pair.new.first().map(|at| place("new", at));
        old.into_iter().chain(new).collect::<Vec<_>>().join("; ")
    }

    /// A line on the standard error stream, also when the test passes (the test harness
    /// captures only the print macros).
    fn say(line: &str) {
        let _ = writeln!(std::io::stderr(), "{line}");
    }
}

#[test]
fn each_pull_request_of_the_set_is_accepted_on_its_two_trees() {
    let history = History::from_env();
    let rows = Row::list();
    assert!(!rows.is_empty(), "the list has no row to check");
    let outcomes: Vec<Outcome> = rows.iter().map(|row| Check { row, history: &history }.run()).collect();
    let failures: Vec<&str> = outcomes.iter().filter_map(Outcome::failure).collect();
    assert!(
        failures.is_empty(),
        "{} of {} pull requests fail:\n\n{}",
        failures.len(),
        rows.len(),
        failures.join("\n\n")
    );
}
