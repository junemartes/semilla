//! The background check (phase 2, design section 19).
//!
//! - the end of a step and `tag` add a job to the queue, and start a worker.
//! - The worker runs the full check of each job (the MIR builds, N0 through N3, SMT, indirect
//!   changes), and stores the report. It stops when the queue is empty. One worker runs at a time.
//! - A report has the hash of its change set. A changed change set makes the old report stale.
//!
//! The queue, the reports (`reports/<key>.json`), and the worker log are in the cache folder of
//! the user, outside the repository folder (invariant I5, design 27). The agent controls each
//! file of the repository folder, so no result comes from a file there. A stored report names
//! the tools that computed it (the Semilla binary, the MIR driver, the solver, the toolchain):
//! a report of other tools is not valid. For a tagged commit, a git note under
//! `refs/notes/semilla-report` holds a copy for other tools. Semilla never reads a result from
//! that note: `status` and `review` compute the result again on this machine.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use anyhow::{Context, Result};
use semilla_core::{ChangeSet, Report};
use semilla_level::Level as _;
use serde::{Deserialize, Serialize};

use crate::app::App;

/// One job of the queue.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Job {
    /// `session` for the work in progress, or a commit hash.
    pub key: String,
    /// The hash of the change set at the time of the job.
    pub hash: String,
    /// The change set of a session job. A commit job reads it from the commit note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changeset: Option<ChangeSet>,
    /// The mode of the command that asked for the check (design 28). A job of a command with
    /// `--no-build-code` runs no build code that the change set changes. A job file with no
    /// mode has the default build code mode.
    #[serde(default)]
    pub mode: semilla_repo::buildcode::Mode,
}

/// A stored report, with the hash of the change set that it checks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StoredReport {
    pub key: String,
    /// The tree of the commit of `key` (empty for the session). A report is valid only for this
    /// commit and this tree, so a copied report note is not valid for another commit.
    #[serde(default)]
    pub tree: String,
    pub hash: String,
    /// The tools that computed the report ([`App::tools_key`]). A report is valid only for the
    /// same tools: a run with another solver or another driver does not give a result here.
    #[serde(default)]
    pub tools: String,
    pub report: Report,
    /// The text report, for the agent tools and the CLI.
    pub text: String,
}

/// Stored review data (design 37.21): the data of `semilla review` for one change set. The
/// data has no notice: each command computes the notices.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StoredReview {
    pub key: String,
    /// The tree of the commit of `key` (empty for the session), as in [`StoredReport`].
    #[serde(default)]
    pub tree: String,
    pub hash: String,
    pub tools: String,
    /// The mode of the command that computed the data. Only a command of the same mode reads
    /// the data, so a command with `--no-build-code` reads no result of changed build code.
    pub mode: semilla_repo::buildcode::Mode,
    /// The hash of the review file: the decisions of the reviewer are in the report.
    pub review: String,
    pub data: semilla_ui::UiData,
}

fn review_data_file(app: &App, key: &str) -> PathBuf {
    app.repo
        .cache_dir()
        .join("review-data")
        .join(format!("{key}.{:?}.json", app.mode).to_lowercase())
}

/// The hash of the decisions of the reviewer (empty for no file).
fn review_hash(app: &App) -> String {
    std::fs::read(app.review_file()).map_or_default(|bytes| format!("{:016x}", semilla_repo::store::stable_hash(&bytes)))
}

/// The tree that a result of a key belongs to: empty for the session.
fn key_tree(app: &App, key: &str) -> String {
    if key == "session" {
        String::new()
    } else {
        app.repo.commit_tree(key).unwrap_or_default()
    }
}

/// Stores the review data of a change set. A result of the syntax phase is not stored.
pub(crate) fn store_review(app: &App, key: &str, hash: &str, data: &semilla_ui::UiData) -> Result<()> {
    if data.report.phase != "full" {
        return Ok(());
    }
    let stored = StoredReview {
        key: key.to_string(),
        tree: key_tree(app, key),
        hash: hash.to_string(),
        tools: app.tools_key(),
        mode: app.mode,
        review: review_hash(app),
        data: data.clone(),
    };
    let file = review_data_file(app, key);
    std::fs::create_dir_all(file.parent().unwrap())?;
    // A reader never sees a part of the file: the write goes to a new name first.
    let part = file.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, serde_json::to_string(&stored)?)?;
    std::fs::rename(&part, &file)?;
    Ok(())
}

/// The stored review data of a key for a change set hash, if each input is the same: the
/// change set, the commit tree, the tools, the mode, the phase, and the reviewer decisions.
pub(crate) fn stored_review(app: &App, key: &str, hash: &str) -> Option<semilla_ui::UiData> {
    if app.no_bodies {
        return None;
    }
    let text = std::fs::read_to_string(review_data_file(app, key)).ok()?;
    let stored: StoredReview = serde_json::from_str(&text).ok()?;
    let same = stored.key == key
        && stored.hash == hash
        && stored.tools == app.tools_key()
        && stored.mode == app.mode
        && stored.review == review_hash(app)
        && stored.tree == key_tree(app, key);
    same.then_some(stored.data)
}

/// The hash of a change set (its JSON form).
pub(crate) fn changeset_hash(set: &ChangeSet) -> String {
    let mut hasher = DefaultHasher::new();
    // [R85.3-2] The hash has the lists of the check: a check with the list of an option is a
    // check of a different change set.
    serde_json::to_string(&semilla_repo::configs::listed(set))
        .unwrap_or_default()
        .hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn queue_dir(app: &App) -> PathBuf {
    app.repo.cache_dir().join("queue")
}

/// The file of a stored result. A result that ran build code that the change set changes has
/// the mark `build-code` in its name (design 28): a command with `--no-build-code` never reads
/// that file.
fn report_file(app: &App, key: &str, marked: bool) -> PathBuf {
    app.repo
        .cache_dir()
        .join("reports")
        .join(format!("{key}{}.json", if marked { ".build-code" } else { "" }))
}

/// True if a result ran build code that the change set changes.
fn is_marked(report: &Report) -> bool {
    report.build_code.as_ref().is_some_and(|note| note.ran && !note.changes.is_empty())
}

/// Adds a job. A newer job for the same key replaces the old one.
pub(crate) fn enqueue(app: &App, job: &Job) -> Result<()> {
    let dir = queue_dir(app);
    std::fs::create_dir_all(&dir)?;
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        // A job replaces only an older job of the same key and the same mode.
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(&format!("-{}{}.json", job.key, job.mode.suffix())))
        {
            let _ = std::fs::remove_file(path);
        }
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    std::fs::write(
        dir.join(format!("{nanos:024}-{}{}.json", job.key, job.mode.suffix())),
        serde_json::to_string(job)?,
    )?;
    Ok(())
}

/// Removes each queued job of a key (each mode). `tag` calls it: the session jobs are done, and
/// their result is stored under the tagged commit.
pub(crate) fn remove_jobs(app: &App, key: &str) {
    for (path, job) in jobs(app) {
        if job.key == key {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The jobs in the queue, oldest first.
pub(crate) fn jobs(app: &App) -> Vec<(PathBuf, Job)> {
    let Ok(entries) = std::fs::read_dir(queue_dir(app)) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| Some((path.clone(), serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?)))
        .collect()
}

/// Starts a worker in the background, unless `SEMILLA_NO_WORKER` is set. A second worker stops at
/// once when one already runs.
pub(crate) fn spawn_worker(app: &App) -> Result<()> {
    use std::os::unix::process::CommandExt;
    // A process with no cache that stays (`--fresh`) runs each check itself.
    if std::env::var_os("SEMILLA_NO_WORKER").is_some() || app.repo.store.is_temporary() {
        return Ok(());
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(app.repo.cache_dir().join("worker.log"))?;
    std::process::Command::new(std::env::current_exe()?)
        .arg("--repo")
        .arg(&app.repo.root)
        .arg("worker")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()
        .context("start the background worker")?;
    Ok(())
}

/// Runs all jobs, then returns. Returns false if another worker already runs. With `log`, each
/// job writes one line to the standard error (the worker log). A run inside `status` writes no
/// log line to the normal output (C8).
pub(crate) fn run_worker(app: &mut App, log: bool) -> Result<bool> {
    let lock = std::fs::File::create(app.repo.cache_dir().join("worker.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(false);
    }
    app.no_bodies = false;
    // [R112.2-9] The builds of the background check give their records while they run.
    crate::ActiveLevel::live_on();
    let mode = app.mode;
    loop {
        let Some((path, job)) = jobs(app).into_iter().next() else { break };
        // The job has the mode of the command that asked for it, not of this process.
        app.mode = job.mode;
        // The change set of a commit must belong to the commit (a copied note does not).
        let set = match &job.changeset {
            Some(set) => Some(set.clone()),
            None => app.commit_changeset(&job.key).ok().map(|(_, set)| set),
        };
        // A step of one process can store the result of its change set (design 37.21): then
        // the job has no work.
        let done = stored_for(app, &job.key, &job.hash).is_some();
        if let Some(set) = set.filter(|_| !done) {
            let started = std::time::Instant::now();
            // The check of the session gives the review data too, for `semilla review`.
            let checked = if job.key == "session" {
                app.review_parts(&set, None).map(|(report, text, _)| (report, text))
            } else {
                app.check_set(&set, true).map(|result| (result.report, result.text))
            };
            match checked {
                Ok((report, text)) => {
                    let tree = if job.key == "session" {
                        String::new()
                    } else {
                        app.repo.commit_tree(&job.key).unwrap_or_default()
                    };
                    let stored = StoredReport {
                        key: job.key.clone(),
                        tree,
                        hash: job.hash.clone(),
                        tools: app.tools_key(),
                        report,
                        text,
                    };
                    store(app, &stored)?;
                    if log {
                        eprintln!("[worker] {} checked in {:.1} s", job.key, started.elapsed().as_secs_f64());
                    }
                }
                Err(error) => {
                    // The error stays in the log file, so that `status` can show the last error.
                    // A background worker writes its standard error to that file.
                    if log {
                        eprintln!("[worker] {} failed: {error:#}", job.key);
                    } else {
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(app.repo.cache_dir().join("worker.log"))
                            .and_then(|mut file| {
                                std::io::Write::write_all(&mut file, format!("[worker] {} failed: {error:#}\n", job.key).as_bytes())
                            });
                    }
                }
            }
        }
        // A newer job for the same key may have replaced this file; remove only this one.
        let _ = std::fs::remove_file(&path);
    }
    app.mode = mode;
    lock.unlock()?;
    Ok(true)
}

pub(crate) fn store(app: &App, stored: &StoredReport) -> Result<()> {
    let file = report_file(app, &stored.key, is_marked(&stored.report));
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(&file, serde_json::to_string_pretty(stored)?)?;
    if stored.key != "session" {
        store_content(app, stored);
        let note = app.repo.store.private_path("report-note");
        std::fs::write(&note, serde_json::to_string_pretty(stored)?)?;
        app.repo
            .git(&["notes", "--ref=semilla-report", "add", "-f", "-F", &note.to_string_lossy(), &stored.key])?;
        let _ = std::fs::remove_file(note);
    }
    Ok(())
}

/// The file of the content record of a commit result (batch 6a, B3). The key has only content:
/// the commit, the hash of the change set of the note, and the tools. It has no folder path.
fn content_file(app: &App, commit: &str, hash: &str, tools: &str, marked: bool) -> Option<PathBuf> {
    let key = semilla_repo::store::stable_hash(content_head(commit, hash, tools).as_bytes());
    let mark = if marked { ".build-code" } else { "" };
    Some(app.repo.store.content_dir("commit-results")?.join(format!("{key:016x}{mark}")))
}

/// The first lines of a content record. A read compares them, so a hash collision gives no result.
fn content_head(commit: &str, hash: &str, tools: &str) -> String {
    format!("{commit}\n{hash}\n{tools}\n")
}

/// Writes the content record of a full result of a commit. The record has the result and the
/// complete mark, not the report: a copy of the repository at a different path reads only that
/// this machine did compute the full result.
fn store_content(app: &App, stored: &StoredReport) {
    let Some(file) = content_file(app, &stored.key, &stored.hash, &stored.tools, is_marked(&stored.report)) else {
        return;
    };
    let result = if stored.report.accepted { "accepted" } else { "rejected" };
    let complete = if stored.report.not_complete() { "partial" } else { "complete" };
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(
        &file,
        format!("{}{result}\n{complete}\n", content_head(&stored.key, &stored.hash, &stored.tools)),
    );
}

/// The full result that this machine did compute for a commit and a change set hash, in a
/// folder of any path: `Some(true)` for an accepted result. The mode rule is the rule of
/// [`candidates`]. The commit hash gives the tree, so the record needs no tree check.
pub(crate) fn content_result(app: &App, commit: &str, hash: &str) -> Option<bool> {
    let allowed = app.mode.runs_build_code();
    let files = if allowed { vec![true, false] } else { vec![false] };
    let head = content_head(commit, hash, &app.tools_key());
    files.into_iter().find_map(|marked| {
        let text = std::fs::read_to_string(content_file(app, commit, hash, &app.tools_key(), marked)?).ok()?;
        let mut lines = text.strip_prefix(&head)?.lines();
        let accepted = match lines.next()? {
            "accepted" => true,
            "rejected" => false,
            _ => return None,
        };
        match lines.next()? {
            "complete" => Some(accepted),
            "partial" if !allowed => Some(accepted),
            _ => None,
        }
    })
}

/// The stored report of a key, if one exists.
pub(crate) fn stored(app: &App, key: &str) -> Option<StoredReport> {
    candidates(app, key).into_iter().next()
}

/// The stored results of a key that the command can read, in the order of use.
fn candidates(app: &App, key: &str) -> Vec<StoredReport> {
    let allowed = app.mode.runs_build_code();
    // A command that runs build code reads the marked result first. A plain result serves it
    // only if that result is complete. A command with `--no-build-code` reads only the plain
    // result.
    let files = if allowed { vec![true, false] } else { vec![false] };
    files
        .into_iter()
        .filter_map(|marked| {
            let text = std::fs::read_to_string(report_file(app, key, marked)).ok()?;
            let stored: StoredReport = serde_json::from_str(&text).ok()?;
            if stored.tools != app.tools_key() {
                return None;
            }
            // A report belongs to its commit: a report of a different tree (a moved branch, a copied
            // file) is not valid.
            if key != "session" && (stored.key != key || app.repo.commit_tree(key).ok().as_deref() != Some(stored.tree.as_str())) {
                return None;
            }
            // The content decides, not only the file name.
            if is_marked(&stored.report) != marked || (allowed && stored.report.not_complete()) {
                return None;
            }
            Some(stored)
        })
        .collect()
}

/// The stored result of a key for a change set hash, in the mode of the command.
pub(crate) fn stored_for(app: &App, key: &str, hash: &str) -> Option<StoredReport> {
    candidates(app, key).into_iter().find(|stored| stored.hash == hash)
}

/// The state of the background check of a key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The stored report checks this change set.
    Ready,
    /// A job for this change set waits or runs.
    Queued,
    /// The stored report checks an older change set, and no job exists.
    Stale,
    /// No report and no job.
    Missing,
}

pub(crate) fn state(app: &App, key: &str, hash: &str) -> State {
    state_of(
        || jobs(app).iter().any(|(_, job)| job.key == key && job.mode == app.mode),
        || stored_for(app, key, hash).is_some(),
        || stored(app, key).is_some(),
    )
}

/// The state from the three reads, in the order of the reads (design 57.5). The worker stores
/// the result first, and then it removes the job. Thus this function reads the job first, and
/// then the result: a worker that completes between the two reads gives `Ready`. The opposite
/// order gave `Stale` for a result that was ready.
fn state_of(queued: impl FnOnce() -> bool, ready: impl FnOnce() -> bool, older: impl FnOnce() -> bool) -> State {
    let queued = queued();
    if ready() {
        return State::Ready;
    }
    if queued {
        return State::Queued;
    }
    if older() { State::Stale } else { State::Missing }
}

/// Waits until a key is ready, at most `timeout`. Runs the worker in this process when no worker
/// runs.
pub(crate) fn wait(app: &mut App, key: &str, hash: &str, timeout: std::time::Duration) -> Result<State> {
    wait_until(app, key, hash, timeout, |_| false)
}

/// [`wait`] that also ends when `stop` is true. `stop` runs before each look at the queue.
pub(crate) fn wait_until(
    app: &mut App,
    key: &str,
    hash: &str,
    timeout: std::time::Duration,
    mut stop: impl FnMut(&mut App) -> bool,
) -> Result<State> {
    let started = std::time::Instant::now();
    loop {
        let current = state(app, key, hash);
        if current != State::Queued || started.elapsed() > timeout || stop(app) {
            return Ok(current);
        }
        if !run_worker(app, false)? {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use semilla_core::{Category, Compare, Fact};

    // Batch 9t, part E (design 57.5): a worker that completes between the reads of `state`
    // never gives `Stale`.
    // rule+ R57.5-1
    // rule- R57.5-1
    #[test]
    fn a_worker_that_completes_between_the_reads_gives_ready() {
        // The clock counts the reads. The worker completes after `done_after` reads: from then
        // on the job is gone and the result is there.
        let run = |done_after: usize, older: bool| {
            let clock = std::cell::Cell::new(0);
            let done = || {
                let done = clock.get() >= done_after;
                clock.set(clock.get() + 1);
                done
            };
            state_of(|| !done(), done, || older)
        };
        assert_eq!(run(0, true), State::Ready);
        assert_eq!(run(1, true), State::Ready, "the worker completes after the first read");
        assert_eq!(run(2, true), State::Queued, "the next read of the state gives `Ready`");
        assert_eq!(run(usize::MAX, false), State::Queued);
        // No job and no result of this change set.
        assert_eq!(state_of(|| false, || false, || true), State::Stale);
        assert_eq!(state_of(|| false, || false, || false), State::Missing);
    }

    /// Puts the old category names of 8c into each `category` field of a JSON value, in turn.
    fn old_names(value: &mut serde_json::Value, next: &mut usize) {
        const OLD: [&str; 3] = ["logic", "control_flow", "value"];
        match value {
            serde_json::Value::Object(map) => {
                for (key, item) in map.iter_mut() {
                    if key == "category" && item.as_str() == Some("semantics") {
                        *item = serde_json::Value::String(OLD[*next % 3].into());
                        *next += 1;
                    } else {
                        old_names(item, next);
                    }
                }
            }
            serde_json::Value::Array(list) => list.iter_mut().for_each(|item| old_names(item, next)),
            _ => {}
        }
    }

    #[test]
    fn a_stored_review_and_a_stored_report_of_8c_load_and_show_semantics() {
        // Design 42: a stored record with the old names `logic`, `control flow`, and `value`
        // loads with no error, and each output shows `semantics`.
        let mut data = semilla_ui::fixture::demo_data();
        let fact = |id: &str| Fact {
            id: id.into(),
            part: "edit".into(),
            description: "changed literal `1` → `2`".into(),
            status: "derived".into(),
            category: Category::Semantics,
            compare: Compare::CodeDifferent,
            ..Default::default()
        };
        data.report.steps[0].facts.extend([fact("f8"), fact("f9"), fact("f10")]);
        let review = StoredReview {
            key: "session".into(),
            tree: String::new(),
            hash: "h".into(),
            tools: "t".into(),
            mode: semilla_repo::buildcode::Mode::default(),
            review: String::new(),
            data: data.clone(),
        };
        let report = StoredReport {
            key: "session".into(),
            tree: String::new(),
            hash: "h".into(),
            tools: "t".into(),
            report: data.report.clone(),
            text: String::new(),
        };
        let mut count = 0;
        let mut review_json = serde_json::to_value(&review).unwrap();
        old_names(&mut review_json, &mut count);
        let mut report_json = serde_json::to_value(&report).unwrap();
        old_names(&mut report_json, &mut count);
        let text = format!("{review_json}{report_json}");
        assert!(
            count >= 6 && ["\"logic\"", "\"control_flow\"", "\"value\""].iter().all(|name| text.contains(name)) && !text.contains("\"semantics\""),
            "{count}"
        );
        let loaded: StoredReview = serde_json::from_value(review_json).expect("an 8c review loads");
        let stored: StoredReport = serde_json::from_value(report_json).expect("an 8c report loads");
        assert_eq!(serde_json::to_value(&loaded).unwrap(), serde_json::to_value(&review).unwrap());
        assert_eq!(serde_json::to_value(&stored.report).unwrap(), serde_json::to_value(&data.report).unwrap());
        let markdown = semilla_ui::export::render_markdown(&loaded.data, false);
        assert!(
            markdown.contains("\\[semantics · code different\\]")
                && ["logic", "control flow", "value"]
                    .iter()
                    .all(|old| !markdown.contains(&format!("{old} · code")) && !markdown.contains(&format!("category: {old}"))),
            "{markdown}"
        );
    }
}
