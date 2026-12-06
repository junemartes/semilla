//! A set of real pull requests: one list format and one runner (see `tests/dogfood/README.md`).
//!
//! A list is a file of rows with four fields that a tab separates: the id, the source of the
//! two trees, the accepted intent file, and the split. The runner gives each row the same
//! checks and writes one result line for each row. The line of a `validation` row is masked:
//! it has the row number in place of the id, and only words, numbers, and `yes` or `no`.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::files::Files;
use crate::mapping::{Mapping, Verdict};
use crate::pairlist::{Pair, Place};
use crate::pairs::Kind;
use crate::viewfold::ViewFold;

/// The part of a set that a row belongs to. The writer of an intent file of an `open` row can
/// read its check output; the check output of a `validation` row shows only masked lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Open,
    Validation,
}

/// The place of the two trees of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A commit of the git history: the new tree. Its first parent is the old tree.
    History(String),
    /// A folder with `old/` and `new/`, relative to the folder of the list.
    Trees(String),
}

/// One row of a list: one pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetRow {
    /// The number of the row in the list, from 1, with no count of the comment lines.
    pub number: usize,
    pub id: String,
    pub source: Source,
    /// The accepted intent file, relative to the folder of the list.
    pub intent: String,
    pub split: Split,
}

/// A list of rows and the folder of the list.
#[derive(Clone, Debug)]
pub struct SetList {
    pub dir: PathBuf,
    pub rows: Vec<SetRow>,
}

/// The options of a run of a list.
#[derive(Clone, Debug)]
pub struct SetOptions {
    /// The git folder that holds the commits of the `history` rows.
    pub git_dir: PathBuf,
    /// True: a `history` row whose commit is not in the git folder fails. Else it is skipped.
    pub required: bool,
    /// Only the row with this id.
    pub only: Option<String>,
    /// Only the rows of this split.
    pub split: Option<Split>,
    /// True: the result line has the digest of the review texts (`view=HEX`). Else it has
    /// `view=off`: the three review texts of a large row cost about as much as the check.
    pub view: bool,
}

/// The result of one row: its result line, true when the row passes, and for a row that fails
/// the reason. The reason of a `validation` row is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowResult {
    pub line: String,
    pub passed: bool,
    pub reason: String,
}

/// The checks of one row on its two trees.
struct RowCheck<'a> {
    row: &'a SetRow,
    list: &'a SetList,
    options: &'a SetOptions,
}

/// A temporary folder that holds the two trees of a `history` row. The folder goes away with
/// the value.
struct Scratch {
    root: PathBuf,
}

/// The counts of the result line of the check: statements, false, coarse, mixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    statements: usize,
    false_count: usize,
    coarse: usize,
    mixed: usize,
}

/// The properties of an accepted file by name, each one true when it holds, in the order of
/// the result line.
struct Properties([(&'static str, bool); 6]);

impl SetList {
    /// Reads a list. A line that starts with `#` and an empty line are no row.
    ///
    /// # Errors
    ///
    /// A list that cannot be read, or a row that has not the four fields.
    pub fn read(path: &Path) -> Result<SetList, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let lines = text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#'));
        let rows = lines
            .enumerate()
            .map(|(index, line)| SetRow::parse(index + 1, line))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let dir = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        Ok(SetList { dir, rows })
    }

    /// Runs each row that the options select, in the order of the list, and gives each result
    /// to `each` when it is ready.
    pub fn run(&self, options: &SetOptions, mut each: impl FnMut(&RowResult)) -> Vec<RowResult> {
        let selected = self.rows.iter().filter(|row| row.selected(options));
        selected
            .map(|row| {
                let result = RowCheck { row, list: self, options }.run();
                each(&result);
                result
            })
            .collect()
    }
}

impl SetRow {
    fn parse(number: usize, line: &str) -> Result<SetRow, String> {
        let fields: Vec<&str> = line.split('\t').collect();
        let [id, source, intent, split] = fields[..] else {
            return Err(format!(
                "row {number}: a row has 4 fields that a tab separates: id, source, intent, split"
            ));
        };
        let source = match source.split_once(' ') {
            Some(("history", commit)) => Source::History(commit.to_string()),
            Some(("trees", dir)) => Source::Trees(dir.to_string()),
            _ => return Err(format!("row {number}: the source is `history COMMIT` or `trees DIR`")),
        };
        let split = match split {
            "open" => Split::Open,
            "validation" => Split::Validation,
            _ => return Err(format!("row {number}: the split is `open` or `validation`")),
        };
        Ok(SetRow {
            number,
            id: id.to_string(),
            source,
            intent: intent.to_string(),
            split,
        })
    }

    fn selected(&self, options: &SetOptions) -> bool {
        options.only.as_ref().is_none_or(|id| *id == self.id) && options.split.is_none_or(|split| split == self.split)
    }

    /// The name of the row in its result line: the id, or `row-N` for a `validation` row.
    fn shown(&self) -> String {
        match self.split {
            Split::Open => self.id.clone(),
            Split::Validation => format!("row-{}", self.number),
        }
    }
}

impl RowCheck<'_> {
    fn run(&self) -> RowResult {
        let start = Instant::now();
        let outcome = match &self.row.source {
            Source::Trees(dir) => {
                let root = self.list.dir.join(dir);
                self.check((&root.join("old"), &root.join("new")), start)
            }
            Source::History(commit) => self.history_row(commit),
        };
        outcome.unwrap_or_else(|(word, reason)| {
            self.result(
                &format!("{word} seconds={:.2}", start.elapsed().as_secs_f64()),
                word != "SKIPPED",
                &reason,
            )
        })
    }

    /// The row of a commit: the two trees from the history, or a skip when the history does
    /// not have the commit and the options do not require it.
    fn history_row(&self, commit: &str) -> Result<RowResult, (&'static str, String)> {
        if let Some(reason) = self.missing(commit) {
            let word = if self.options.required { "ERROR" } else { "SKIPPED" };
            return Err((word, reason));
        }
        let scratch = Scratch::new(&self.row.number.to_string()).map_err(|error| ("ERROR", error))?;
        let (old, new) = (scratch.root.join("old"), scratch.root.join("new"));
        self.extract(&format!("{commit}^1"), &old).map_err(|error| ("ERROR", error))?;
        self.extract(commit, &new).map_err(|error| ("ERROR", error))?;
        self.check((&old, &new), Instant::now())
    }

    /// A git command that reads the history and writes no lock file.
    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.arg("--git-dir").arg(&self.options.git_dir).env("GIT_OPTIONAL_LOCKS", "0");
        command
    }

    /// The reason why the history cannot give the two trees of `commit`, if there is one.
    fn missing(&self, commit: &str) -> Option<String> {
        let git_dir = &self.options.git_dir;
        if !git_dir.exists() {
            return Some(format!("no git folder at `{}`", git_dir.display()));
        }
        let found = self
            .git()
            .args(["cat-file", "-e", &format!("{commit}^1^{{commit}}")])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        (!found).then(|| format!("the commit {commit} or its first parent is not in `{}`", git_dir.display()))
    }

    /// Writes the tree of `revision` into the folder `into`, with `git archive` and `tar`.
    fn extract(&self, revision: &str, into: &Path) -> Result<(), String> {
        let archive = into.with_extension("tar");
        std::fs::create_dir_all(into).map_err(|error| format!("{}: {error}", into.display()))?;
        let output = self.git().args(["archive", "--format=tar", "-o"]).arg(&archive).arg(revision).output();
        Scratch::program("git archive", output)?;
        let output = Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(into).output();
        Scratch::program("tar", output)
    }

    /// The checks of the row on its two trees. A panic of the check is the word `PANIC`.
    fn check(&self, (old_dir, new_dir): (&Path, &Path), start: Instant) -> Result<RowResult, (&'static str, String)> {
        let load = |dir: &Path| Files::load(dir).map_err(|error| ("ERROR", format!("{}: {error}", dir.display())));
        let (old, new) = (load(old_dir)?, load(new_dir)?);
        let path = self.list.dir.join(&self.row.intent);
        let text = std::fs::read_to_string(&path).map_err(|error| ("ERROR", format!("{}: {error}", path.display())))?;
        let checked = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let mapping = Mapping {
                old: &old,
                new: &new,
                text: &text,
            };
            self.verdict(&mapping.check(), start)
        }));
        checked.map_err(|payload| {
            let text = payload
                .downcast_ref::<&str>()
                .map(ToString::to_string)
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            ("PANIC", format!("the check panics: {text}"))
        })
    }

    /// The result line of a verdict, and the reason when the row fails: the check does not
    /// accept the file, a pair that is not kept names no statement, or an origin property fails.
    fn verdict(&self, verdict: &Verdict, start: Instant) -> RowResult {
        let result = verdict.result_line();
        let word = match result.split(": ").nth(1) {
            Some("NOT EQUAL") => "NOT-EQUAL",
            Some(word) => word,
            None => "NONE",
        };
        let counts = Counts::of(result);
        let properties = Properties::of(verdict);
        let map = verdict.map_count().unwrap_or_default();
        let line = format!(
            "{word} statements={} false={} coarse={} mixed={} {} map=kept:{},removed:{},added:{},moved:{},under:{},context:{},middle:{},none:{} view={} seconds={:.2}",
            counts.statements,
            counts.false_count,
            counts.coarse,
            counts.mixed,
            properties.fields(),
            map.kept,
            map.removed,
            map.added,
            map.moved,
            map.under,
            map.context,
            map.middle,
            map.none,
            Properties::view_digest(verdict, self.options.view),
            start.elapsed().as_secs_f64()
        );
        let reason = if !verdict.accepted() {
            let first = verdict.answers().into_iter().next().unwrap_or_default();
            format!("the check does not accept `{}`:\n{result}\n{first}", self.row.intent)
        } else if !properties.holds("named") {
            let pairs = verdict.pairs().unwrap_or_default();
            pairs.iter().find(|pair| Properties::unnamed(pair)).map_or_else(String::new, |pair| {
                let place = |side: &str, place: &Place| format!("{side} {}:{} {}", place.file, place.lines.0, place.path);
                let places: Vec<String> = pair
                    .old
                    .first()
                    .map(|at| place("old", at))
                    .into_iter()
                    .chain(pair.new.first().map(|at| place("new", at)))
                    .collect();
                format!("a {:?} pair names no statement: {}", pair.kind, places.join("; "))
            })
        } else if !properties.holds("origins") {
            verdict
                .origin_properties()
                .map_or_else(String::new, |origins| format!("an origin property fails: {}", origins.line()))
        } else {
            String::new()
        };
        self.result(&line, !reason.is_empty(), &reason)
    }

    /// The result of the row: its line with the name of the row, and the reason (of a failure
    /// or a skip) only for an `open` row.
    fn result(&self, rest: &str, failed: bool, reason: &str) -> RowResult {
        let reason = match self.row.split {
            Split::Open if !reason.is_empty() => format!("{}: {reason}", self.row.id),
            _ => String::new(),
        };
        RowResult {
            line: format!("{} {rest}", self.row.shown()),
            passed: !failed,
            reason,
        }
    }
}

impl Counts {
    /// The counts of the line `result: WORD: N statements, N false[, N coarse][, N mixed]…`.
    fn of(result: &str) -> Counts {
        let head = result.split(';').next().unwrap_or_default();
        let parts = head.rsplit(": ").next().unwrap_or_default().split(", ");
        parts.fold(Counts::default(), |mut counts, part| {
            let (number, word) = part.split_once(' ').unwrap_or_default();
            let number = number.parse().unwrap_or_default();
            match word {
                "statements" => counts.statements = number,
                "false" => counts.false_count = number,
                "coarse" => counts.coarse = number,
                "mixed" => counts.mixed = number,
                _ => {}
            }
            counts
        })
    }
}

impl Properties {
    /// The properties of a verdict. Each one is false when the check does not accept the file.
    fn of(verdict: &Verdict) -> Properties {
        let accepted = verdict.accepted();
        let pairs = verdict.pairs().unwrap_or_default();
        let named = !pairs.iter().any(Properties::unnamed);
        let origins = verdict
            .origin_properties()
            .is_some_and(|origins| origins.one_answer.is_ok() && origins.two_ways.is_ok() && origins.node_images.is_ok());
        let nodes = verdict.node_map().is_some_and(|map| map.one_to_one().is_ok());
        let view = verdict.view_lines().filter(|_| accepted);
        Properties([
            ("named", accepted && named),
            ("origins", accepted && origins),
            ("nodes", accepted && nodes),
            ("lines", view.as_ref().is_some_and(crate::ViewLines::complete)),
            ("view-statements", view.as_ref().is_some_and(crate::ViewLines::statements_complete)),
            ("map-full", accepted && verdict.map_count().is_some_and(|map| map.full())),
        ])
    }

    /// True for a pair that is not kept and that no statement writes, removes, or carries.
    fn unnamed(pair: &Pair) -> bool {
        pair.kind != Kind::Kept && pair.statements.iter().all(|statement| statement.number == 0)
    }

    fn holds(&self, name: &str) -> bool {
        self.0.iter().any(|(property, holds)| *property == name && *holds)
    }

    /// The fields `NAME=yes` or `NAME=no` of the result line.
    fn fields(&self) -> String {
        let field = |(name, holds): &(&str, bool)| format!("{name}={}", if *holds { "yes" } else { "no" });
        self.0.iter().map(field).collect::<Vec<_>>().join(" ")
    }

    /// A digest of the review texts of the three folds, in hexadecimal: two binaries with the
    /// same digest print the same review. `-` when the result is not the new tree, and `off`
    /// when the options ask for no digest.
    fn view_digest(verdict: &Verdict, view: bool) -> String {
        if !view {
            return "off".to_string();
        }
        let folds = [ViewFold::Removed, ViewFold::Carried, ViewFold::Large];
        let texts: Option<Vec<String>> = folds.into_iter().map(|fold| verdict.review_with(fold)).collect();
        texts.map_or_else(
            || "-".to_string(),
            |texts| {
                let mut hasher = DefaultHasher::new();
                texts.hash(&mut hasher);
                format!("{:016x}", hasher.finish())
            },
        )
    }
}

impl Scratch {
    fn new(name: &str) -> Result<Scratch, String> {
        let root = std::env::temp_dir().join(format!("semilla-set-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&root).map_err(|error| format!("{}: {error}", root.display()))?;
        Ok(Scratch { root })
    }

    /// An error with the output of a program that fails to start or fails.
    fn program(name: &str, output: std::io::Result<std::process::Output>) -> Result<(), String> {
        let output = output.map_err(|error| format!("{name}: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!("{name} fails: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
