//! A set of real pull requests: one list format and one runner (see `tests/dogfood/README.md`).
//!
//! A list is a file of rows with six fields that a tab separates: the id, the git repository,
//! the old commit, the new commit, the accepted intent file, and the split. A seventh field
//! `upstream` is free text for a human. The runner makes the two trees of a row from its
//! repository in a cache folder, gives each row the same checks, and writes one result line
//! for each row. The line of a `validation` row is masked:
//! it has the row number in place of the id, and only words, numbers, and `yes` or `no`.

use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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

/// One row of a list: one pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetRow {
    /// The number of the row in the list, from 1, with no count of the comment lines and the
    /// empty lines. The key `row-N` of a masked row has this number.
    pub number: usize,
    /// The line of the row in the list file, from 1, with each line counted.
    pub line: usize,
    pub id: String,
    /// The git repository that holds the two commits: `.` is the repository of the list (the
    /// git folder of the options), else a path relative to the folder of the list.
    pub repo: String,
    /// The full hash of the commit of the old tree.
    pub old: String,
    /// The full hash of the commit of the new tree.
    pub new: String,
    /// The accepted intent file, relative to the folder of the list.
    pub intent: String,
    pub split: Split,
    /// The address of the source of the repository and the reference of the pull request:
    /// free text for a human. The runner does not read it.
    pub upstream: Option<String>,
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
    /// The git folder of the repository `.`: the repository that holds the list.
    pub git_dir: PathBuf,
    /// True: a row whose repository does not have its two commits fails. Else it is skipped.
    pub required: bool,
    /// The folder of the trees of the commits. It stays after the run, and a run uses each
    /// tree that it has. `None`: a temporary folder that the run removes.
    pub cache: Option<PathBuf>,
    /// Only the row with this id.
    pub only: Option<String>,
    /// Only the rows of this split.
    pub split: Option<Split>,
    /// True: the result line has the digest of the review texts (`view=HEX`). Else it has
    /// `view=off`: the three review texts of a large row cost about as much as the check.
    pub view: bool,
    /// The time limit of a row in seconds. A row over the limit gets the word `TIMEOUT`.
    pub timeout: NonZeroU64,
    /// The count of the rows that run at the same time, each one on its own thread.
    pub threads: NonZeroUsize,
    /// What an open warning of the check does (see "The warnings of the similarity" in
    /// `README.md`).
    pub warnings: Warnings,
    /// True: the result line has the field `measure=` with the similarity of each whole item and
    /// file by the three measures (see [`crate::Verdict::measure_words`]).
    pub measure: bool,
}

/// What an open warning of the check does to a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warnings {
    /// An open warning does not refuse the file.
    Allow,
    /// Each open warning is an error (`--deny-warnings`).
    Deny,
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
pub(crate) struct RowCheck<'a> {
    pub(crate) row: &'a SetRow,
    pub(crate) list: &'a SetList,
    pub(crate) options: &'a SetOptions,
    pub(crate) cache: &'a TreeCache,
}

/// The folder of the trees of the commits: the folder `HASH` holds the tree of the commit
/// HASH. A tree is complete or absent: the runner writes it under a temporary name and then
/// renames it. A temporary cache goes away with the value.
pub(crate) struct TreeCache {
    root: PathBuf,
    temporary: bool,
}

/// A git repository, by its git folder. A command on it writes no lock file.
struct Repository {
    git_dir: PathBuf,
}

/// The counts of the result line of the check: statements, false, coarse, and the refusals of
/// the rule of the holes (the holes over a change and the similar pairs at one place).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    statements: usize,
    false_count: usize,
    coarse: usize,
    refused: usize,
}

/// The properties of an accepted file by name, each one true when it holds, in the order of
/// the result line.
pub(crate) struct Properties([(&'static str, bool); 7]);

/// The required properties in the order of the result line.
pub(crate) const PROPERTIES: [&str; 7] = ["named", "origins", "nodes", "lines", "view-statements", "view-places", "map-full"];

/// The hash FNV-1a with 64 bits. Its definition is fixed, so a digest stays the same across
/// Rust releases and machines.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fnv1a(u64);

/// The stack of the thread of a row: 8 MiB, the usual stack of the main thread, on which the other
/// commands check a file. The default stack of a new thread is 2 MiB.
const ROW_STACK: usize = 8 << 20;

impl SetOptions {
    /// The default time limit of a row: 300 seconds, the limit of a check in the loop of a
    /// writer.
    pub const DEFAULT_TIMEOUT: NonZeroU64 = NonZeroU64::new(300).expect("300 is not zero");
}

impl SetList {
    /// Reads a list. A line that starts with `#` and an empty line are no row.
    ///
    /// # Errors
    ///
    /// A list that cannot be read, a line that ends with a carriage return, a row that has not
    /// the four fields or has a bad id, or a second row with the same id. The error names the
    /// line of the file.
    pub fn read(path: &Path) -> Result<SetList, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let rows = SetList::rows(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let dir = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        Ok(SetList { dir, rows })
    }

    /// The rows of the text of a list.
    fn rows(text: &str) -> Result<Vec<SetRow>, String> {
        let lines = || text.split('\n').enumerate().map(|(index, line)| (index + 1, line));
        if let Some((line, _)) = lines().find(|(_, line)| line.ends_with('\r')) {
            return Err(format!("line {line}: the line ends with a carriage return; a list has only LF line ends"));
        }
        let rows = lines()
            .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'))
            .enumerate()
            .map(|(index, (line, text))| SetRow::parse((index + 1, line), text))
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter()
            .try_fold(BTreeMap::new(), |mut seen, row| match seen.insert(row.id.as_str(), row.line) {
                Some(first) => Err(format!("line {}: the id is also on line {first}; each id is unique", row.line)),
                None => Ok(seen),
            })?;
        Ok(rows)
    }

    /// The header line of a result file: the count of the rows of the list. The key `row-N` of
    /// a masked row is its place in the list, so two result files compare only with the same
    /// count.
    #[must_use]
    pub fn header(&self) -> String {
        format!("# list rows={}", self.rows.len())
    }

    /// Runs each row that the options select and gives each result to `each` when it is ready.
    /// The rows start in the order of the list, and the answer has that order. With one thread,
    /// `each` also gets the results in that order.
    ///
    /// # Panics
    ///
    /// The computer cannot start a new thread.
    pub fn run(&self, options: &SetOptions, mut each: impl FnMut(&RowResult)) -> Vec<RowResult> {
        let cache = TreeCache::new(options.cache.as_deref());
        let selected = self.rows.iter().filter(|row| row.selected(options));
        let checks: Vec<RowCheck> = selected
            .map(|row| RowCheck {
                row,
                list: self,
                options,
                cache: &cache,
            })
            .collect();
        let started = AtomicUsize::new(0);
        let next = || {
            let index = started.fetch_add(1, Ordering::Relaxed);
            checks.get(index).map(|check| (index, check))
        };
        let (sender, receiver) = mpsc::channel();
        let mut results: Vec<(usize, RowResult)> = std::thread::scope(|scope| {
            for _ in 0..options.threads.get().min(checks.len()) {
                let sender = sender.clone();
                let rows = move || std::iter::from_fn(next).try_for_each(|(index, check)| sender.send((index, check.checked())));
                let thread = std::thread::Builder::new().stack_size(ROW_STACK);
                thread
                    .spawn_scoped(scope, rows)
                    .unwrap_or_else(|error| panic!("no thread for a row: {error}"));
            }
            drop(sender);
            receiver.into_iter().inspect(|(_, result)| each(result)).collect()
        });
        results.sort_unstable_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, result)| result).collect()
    }
}

impl SetRow {
    /// The row of a line of the list: its row number, its line, and its text.
    fn parse((number, line): (usize, usize), text: &str) -> Result<SetRow, String> {
        let fields: Vec<&str> = text.split('\t').collect();
        let (head, upstream) = match fields.len() {
            7 => (&fields[..6], Some(fields[6].to_string())),
            _ => (&fields[..], None),
        };
        let [id, repo, old, new, intent, split] = head[..] else {
            return Err(format!(
                "line {line}: a row has 6 or 7 fields that a tab separates: id, repo, old, new, intent, split, and upstream"
            ));
        };
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if id.is_empty() || !id.chars().all(word) {
            return Err(format!("line {line}: the id is one word of the characters A-Z a-z 0-9 . _ -"));
        }
        if repo.is_empty() {
            return Err(format!("line {line}: the repo is `.` or a path relative to the folder of the list"));
        }
        let hash = |text: &str| matches!(text.len(), 40 | 64) && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
        if !hash(old) || !hash(new) {
            return Err(format!(
                "line {line}: the old and the new commit are full hashes of 40 or 64 digits 0-9 a-f"
            ));
        }
        let split = match split {
            "open" => Split::Open,
            "validation" => Split::Validation,
            _ => return Err(format!("line {line}: the split is `open` or `validation`")),
        };
        Ok(SetRow {
            number,
            line,
            id: id.to_string(),
            repo: repo.to_string(),
            old: old.to_string(),
            new: new.to_string(),
            intent: intent.to_string(),
            split,
            upstream,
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
    /// The result of the row. A panic of any part of the row is caught here.
    fn checked(&self) -> RowResult {
        let start = Instant::now();
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| self.run()));
        self.finish(outcome, start)
    }

    /// The result of the row from the outcome of its run that starts at `start`. A panic gives
    /// the word `PANIC`; only the reason of an `open` row has the message of the panic. A row
    /// over the time limit gets the word `TIMEOUT` when its answer comes. The work of a row has
    /// no point where it can stop, and a thread cannot be stopped from outside, so the runner
    /// waits for the late answer and starts no other row on that thread.
    pub(crate) fn finish(&self, outcome: std::thread::Result<RowResult>, start: Instant) -> RowResult {
        let elapsed = start.elapsed();
        let seconds = elapsed.as_secs_f64();
        let limit = self.options.timeout.get();
        let late = elapsed > Duration::from_secs(limit);
        match outcome {
            Ok(_) if late => self.result(
                &format!("TIMEOUT seconds={seconds:.2}"),
                true,
                &format!("the row takes {seconds:.0} s; the limit is {limit} s"),
            ),
            Ok(result) => result,
            Err(payload) => {
                let message = payload
                    .downcast_ref::<&str>()
                    .map(ToString::to_string)
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                self.result(&format!("PANIC seconds={seconds:.2}"), true, &format!("the row panics: {message}"))
            }
        }
    }

    /// The result of the row, or of the error that stops it.
    pub(crate) fn run(&self) -> RowResult {
        let start = Instant::now();
        let outcome = self.trees().and_then(|(old, new)| self.check((&old, &new), Instant::now()));
        outcome.unwrap_or_else(|(word, reason)| {
            self.result(
                &format!("{word} seconds={:.2}", start.elapsed().as_secs_f64()),
                word != "SKIPPED",
                &reason,
            )
        })
    }

    /// The two trees of the row from the cache, or a skip when the repository does not have
    /// the two commits and the options do not require them.
    fn trees(&self) -> Result<(PathBuf, PathBuf), (&'static str, String)> {
        let repository = Repository {
            git_dir: match self.row.repo.as_str() {
                "." => self.options.git_dir.clone(),
                repo => self.list.dir.join(repo),
            },
        };
        if let Some(reason) = repository.missing(&[&self.row.old, &self.row.new]) {
            let word = if self.options.required { "ERROR" } else { "SKIPPED" };
            return Err((word, reason));
        }
        let tree = |hash: &str| self.cache.tree(&repository, hash).map_err(|error| ("ERROR", error));
        Ok((tree(&self.row.old)?, tree(&self.row.new)?))
    }

    /// The checks of the row on its two trees.
    fn check(&self, (old_dir, new_dir): (&Path, &Path), start: Instant) -> Result<RowResult, (&'static str, String)> {
        let load = |dir: &Path| Files::load(dir).map_err(|error| ("ERROR", format!("{}: {error}", dir.display())));
        let (old, new) = (load(old_dir)?, load(new_dir)?);
        let path = self.list.dir.join(&self.row.intent);
        let text = std::fs::read_to_string(&path).map_err(|error| ("ERROR", format!("{}: {error}", path.display())))?;
        let mapping = Mapping {
            old: &old,
            new: &new,
            text: &text,
        };
        let verdict = if self.options.warnings == Warnings::Deny {
            mapping.check_denying()
        } else {
            mapping.check()
        };
        Ok(self.verdict(&verdict, start))
    }

    /// The result line of a verdict, and the reason when the row fails: the check does not
    /// accept the file, or a property that a pass needs is not `yes`.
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
            "{word} statements={} false={} coarse={} refused={} warnings=open:{},confirmed:{},runs:{} {} map=kept:{},removed:{},added:{},moved:{},over:{},context:{},middle:{},none:{} view={} seconds={:.2}",
            counts.statements,
            counts.false_count,
            counts.coarse,
            counts.refused,
            verdict.warnings().iter().filter(|warning| warning.open()).count(),
            verdict.warnings().iter().filter(|warning| !warning.open()).count(),
            verdict.warnings().iter().filter(|warning| warning.open() && warning.run).count(),
            properties.fields(),
            map.kept,
            map.removed,
            map.added,
            map.moved,
            map.over,
            map.context,
            map.middle,
            map.none,
            Properties::view_digest(verdict, self.options.view),
            start.elapsed().as_secs_f64()
        ) + &if self.options.measure {
            format!(" measure={} same={}", verdict.measure_words(), verdict.same_words())
        } else {
            String::new()
        };
        let reason = if verdict.accepted() {
            properties.failure().map(|name| RowCheck::property_reason(name, verdict))
        } else {
            let first = verdict.answers().into_iter().next().unwrap_or_default();
            Some(format!("the check does not accept `{}`:\n{result}\n{first}", self.row.intent))
        };
        self.result(&line, reason.is_some(), &reason.unwrap_or_default())
    }

    /// The reason why the property `name` of an accepted file is not `yes`.
    pub(crate) fn property_reason(name: &str, verdict: &Verdict) -> String {
        match name {
            "named" => {
                let pairs = verdict.pairs().unwrap_or_default();
                pairs.iter().find(|pair| Properties::unnamed(pair)).map_or_else(
                    || "the check gives no list of pairs".to_string(),
                    |pair| {
                        let place = |side: &str, place: &Place| format!("{side} {}:{} {}", place.file, place.lines.0, place.path);
                        let places: Vec<String> = pair
                            .old
                            .first()
                            .map(|at| place("old", at))
                            .into_iter()
                            .chain(pair.new.first().map(|at| place("new", at)))
                            .collect();
                        format!("a {:?} pair names no statement: {}", pair.kind, places.join("; "))
                    },
                )
            }
            "origins" => verdict.origin_properties().map_or_else(
                || "the check gives no origin properties: the file has no node map".to_string(),
                |origins| format!("an origin property fails: {}", origins.line()),
            ),
            "nodes" => verdict
                .node_map()
                .and_then(|map| map.one_to_one().err())
                .unwrap_or_else(|| "the check gives no node map".to_string()),
            "lines" | "view-statements" => verdict
                .view_lines()
                .map_or_else(|| "the check gives no view lines".to_string(), |view| view.text()),
            "view-places" => verdict
                .view_places()
                .map_or_else(|| "the check gives no view places".to_string(), |places| places.text()),
            _ => verdict.map_count().map_or_else(
                || "the check gives no full map".to_string(),
                |map| format!("the full map is not full: {}", map.line()),
            ),
        }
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
    /// The counts of the line `result: WORD: N statements, N false[, N coarse][, N holes over a
    /// change][, N similar pairs at one place]…`.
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
                "hole over a change" | "holes over a change" | "similar pair at one place" | "similar pairs at one place" => counts.refused += number,
                _ => {}
            }
            counts
        })
    }
}

impl Properties {
    /// The properties of a verdict. Each one is false when the check does not accept the file.
    pub(crate) fn of(verdict: &Verdict) -> Properties {
        let accepted = verdict.accepted();
        let named = verdict.pairs().is_some_and(|pairs| !pairs.iter().any(Properties::unnamed));
        let origins = verdict
            .origin_properties()
            .is_some_and(|origins| origins.one_answer.is_ok() && origins.two_ways.is_ok() && origins.node_images.is_ok());
        let nodes = verdict.node_map().is_some_and(|map| map.one_to_one().is_ok());
        let view = verdict.view_lines().filter(|_| accepted);
        Properties::from_holds([
            accepted && named,
            accepted && origins,
            accepted && nodes,
            view.as_ref().is_some_and(crate::ViewLines::complete),
            view.as_ref().is_some_and(crate::ViewLines::statements_complete),
            accepted && verdict.view_places().is_some_and(|places| places.complete()),
            accepted && verdict.map_count().is_some_and(|map| map.full()),
        ])
    }

    /// The properties with these values, in the order of the result line.
    pub(crate) fn from_holds(holds: [bool; 7]) -> Properties {
        let mut values = holds.into_iter();
        Properties(PROPERTIES.map(|name| (name, values.next().unwrap_or_default())))
    }

    /// The first property that a pass needs and that does not hold.
    pub(crate) fn failure(&self) -> Option<&'static str> {
        self.0.iter().find(|(_, holds)| !holds).map(|(name, _)| *name)
    }

    /// True for a pair that is not kept and that no statement writes, removes, or carries.
    fn unnamed(pair: &Pair) -> bool {
        pair.kind != Kind::Kept && pair.statements.iter().all(|statement| statement.number == 0)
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
        texts.map_or_else(|| "-".to_string(), |texts| Fnv1a::texts(&texts))
    }
}

impl Fnv1a {
    /// The offset basis of FNV-1a with 64 bits.
    pub(crate) fn start() -> Fnv1a {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }

    /// The hash after each byte of `bytes`. The product wraps modulo 2^64: that is the
    /// definition of the hash.
    pub(crate) fn add(self, bytes: &[u8]) -> Fnv1a {
        Fnv1a(
            bytes
                .iter()
                .fold(self.0, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)),
        )
    }

    pub(crate) fn value(self) -> u64 {
        self.0
    }

    /// The digest of texts in hexadecimal, with 16 digits. The byte 0xFF follows each text: it
    /// is never a byte of UTF-8, so two lists of texts with the same bytes in another split
    /// have another digest.
    pub(crate) fn texts(texts: &[String]) -> String {
        let hash = texts.iter().fold(Fnv1a::start(), |hash, text| hash.add(text.as_bytes()).add(&[0xff]));
        format!("{:016x}", hash.value())
    }
}

impl TreeCache {
    /// The cache in the folder `dir`, or in a new temporary folder.
    pub(crate) fn new(dir: Option<&Path>) -> TreeCache {
        // Each run of a process has its own temporary folder: two runs of one process (two
        // tests) can run at the same time.
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        dir.map_or_else(
            || {
                let run = RUNS.fetch_add(1, Ordering::Relaxed);
                TreeCache {
                    root: std::env::temp_dir().join(format!("semilla-set-{}-{run}", std::process::id())),
                    temporary: true,
                }
            },
            |dir| TreeCache {
                root: dir.join("tree-v2"),
                temporary: false,
            },
        )
    }

    /// The folder of the tree of the commit `hash`. The cache makes it from the repository
    /// with `git archive` and `tar` when it does not have it. Two rows can make the tree of one
    /// commit at the same time: each one writes its own folder, and the first rename gives the
    /// tree of the cache.
    fn tree(&self, repository: &Repository, hash: &str) -> Result<PathBuf, String> {
        static PARTS: AtomicUsize = AtomicUsize::new(0);
        let tree = self.root.join(hash);
        if tree.exists() {
            return Ok(tree);
        }
        let name = format!("{hash}.part-{}-{}", std::process::id(), PARTS.fetch_add(1, Ordering::Relaxed));
        let part = self.root.join(&name);
        let archive = self.root.join(format!("{name}.tar"));
        std::fs::create_dir_all(&part).map_err(|error| format!("{}: {error}", part.display()))?;
        // A tree object has no commit metadata for Git to substitute into tracked files.
        let output = repository
            .git()
            .args(["archive", "--format=tar", "-o"])
            .arg(&archive)
            .arg(format!("{hash}^{{tree}}"))
            .output();
        TreeCache::program("git archive", output)?;
        let output = Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&part).output();
        TreeCache::program("tar", output)?;
        std::fs::remove_file(&archive).map_err(|error| format!("{}: {error}", archive.display()))?;
        match std::fs::rename(&part, &tree) {
            Err(_) if tree.exists() => std::fs::remove_dir_all(&part).map_err(|error| format!("{}: {error}", part.display()))?,
            renamed => renamed.map_err(|error| format!("{}: {error}", tree.display()))?,
        }
        Ok(tree)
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

impl Drop for TreeCache {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

impl Repository {
    /// A git command on the repository that writes no lock file.
    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.arg("--git-dir").arg(&self.git_dir).env("GIT_OPTIONAL_LOCKS", "0");
        command
    }

    /// The reason why the repository cannot give the trees of the commits `hashes`, if there
    /// is one.
    fn missing(&self, hashes: &[&str]) -> Option<String> {
        if !self.git_dir.exists() {
            return Some(format!("no git folder at `{}`", self.git_dir.display()));
        }
        let absent = hashes.iter().find(|hash| {
            let status = self
                .git()
                .args(["cat-file", "-e", &format!("{hash}^{{commit}}")])
                .stderr(std::process::Stdio::null())
                .status();
            !status.is_ok_and(|status| status.success())
        })?;
        Some(format!("the commit {absent} is not in `{}`", self.git_dir.display()))
    }
}
