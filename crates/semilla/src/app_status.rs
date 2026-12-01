//! The command `semilla status`: the state of the background check of the session, or of a
//! tagged commit.

use semilla_core::text::put_line;

use anyhow::Result;
use semilla_core::{ChangeSet, Report};

use super::{App, CheckResult, after_commit_lines, config_lines, no_note, result_word, short_text, with_tag_problems};
use crate::background::{State, StoredReport};

/// The change set of a `status`, or the full text of a `status` that has no change set to show.
enum StatusTarget {
    Set(String, Box<ChangeSet>),
    Done(String),
}

/// The parts of the command that the text of the result uses.
struct StatusView<'a> {
    key: String,
    commit: Option<&'a str>,
    verbose: bool,
    wait: Option<u64>,
    state: State,
    /// [R112.2-12] The wait ended because a fact of phase 1 rejects its step.
    stopped: bool,
}

impl App {
    /// The state of the background check of the session, or of a tagged commit.
    pub(crate) fn status(&mut self, commit: Option<&str>, wait: Option<u64>, verbose: bool) -> Result<String> {
        let (key, set) = match self.status_target(commit)? {
            StatusTarget::Set(key, set) => (key, *set),
            StatusTarget::Done(text) => return Ok(text),
        };
        let hash = crate::background::changeset_hash(&set);
        // A process with no cache that stays (`--fresh`, or no cache folder that Semilla can
        // write) has no worker: it runs the check itself.
        let wait = if self.repo.store.is_temporary() {
            Some(wait.unwrap_or(600))
        } else {
            wait
        };
        // [R127-11] With no wait, the output is the state of the store at the start of the
        // command: a check that this command starts, or that ends while it computes phase 1,
        // is not in it. The same store gives the same output at each speed of the machine.
        let early = wait.is_none().then(|| crate::background::stored_for(self, &key, &hash));
        let (state, stopped) = self.status_state(&key, &hash, &set, wait, commit.is_some())?;
        // Rule T6: no result comes from a git note or from a stored text. Phase 1 runs again now.
        // Phase 2 comes only from a report that this machine computed for this change set.
        let phase1 = self.phase1(&set, commit.is_some())?;
        let stored = match early {
            Some(found) => found,
            None => crate::background::stored_for(self, &key, &hash),
        };
        let view = StatusView {
            key,
            commit,
            verbose,
            wait,
            state,
            stopped,
        };
        let mut text = view.first_line(stored.is_some());
        self.put_status_notices(&mut text, &set, &view);
        if let Some(stored) = stored {
            view.put_stored(&mut text, stored);
        } else {
            view.put_phase1(&mut text, phase1, &self.repo.cache_dir().join("worker.log"));
            // [R112.2-9] The records of each build of the background check that runs now.
            let trees: Vec<(usize, String)> = set.steps.iter().map(|step| (step.index, step.tree_after.clone())).collect();
            for line in crate::live::progress_lines(&self.repo.cache_dir(), &trees) {
                put_line(&mut text, &line);
            }
        }
        // Batch 5k, D8: the problems of the present state that `semilla tag` rejects. They are
        // before the result line, and the result word is `rejected`.
        if commit.is_none() {
            let problems = self.tag_problems(&set)?;
            if !problems.is_empty() {
                text = with_tag_problems(&text, &problems);
            }
        }
        Ok(view.agreed_first_line(text))
    }

    /// The key and the change set of the check: a tagged commit, or the session.
    fn status_target(&mut self, commit: Option<&str>) -> Result<StatusTarget> {
        if let Some(commit) = commit {
            let commit = self.repo.git(&["rev-parse", commit])?;
            let note = self.repo.read_note(&commit).map_err(|error| no_note(&commit, error))?;
            let set: ChangeSet = serde_json::from_str(&note)?;
            if let Err(error) = self.check_binding(&commit, &set) {
                let error = error.to_string();
                // A5: the note problem is the first line.
                if error.starts_with("the note does not agree") {
                    return Ok(StatusTarget::Done(format!("{error}\n{commit}: rejected\nresult: rejected\n")));
                }
                return Ok(StatusTarget::Done(format!("{commit}: rejected\nresult: rejected · {error}\n")));
            }
            return Ok(StatusTarget::Set(commit, Box::new(set)));
        }
        let session = self.load_session()?;
        // B1: a tagged change set is closed. It is not the session.
        if let (Some(tagged), None, None) = (&session.tagged, &session.open, &session.replay) {
            // Batch 5y, A1: the session file is not a git object. The commit is "tagged"
            // only if git has a note that belongs to it.
            if self.note_set(tagged).is_none() {
                return Ok(StatusTarget::Done(format!(
                    "no open change set; the session names commit {tagged}, but that commit has no Semilla check\n{}The next `semilla step` starts a new change set at HEAD.\n",
                    self.head_check_line(None)
                )));
            }
            return Ok(StatusTarget::Done(format!(
                "no open change set; the last tagged commit is {tagged}\n{}For its result, run `semilla status {}`. The next `semilla step` starts a new change set at HEAD.\n",
                self.head_check_line(Some(tagged)),
                &tagged[..tagged.len().min(7)]
            )));
        }
        if session.changeset.steps.is_empty() && session.open.is_none() && session.replay.is_none() {
            // No step and no tagged change set (a new clone, or a session with no step).
            return Ok(StatusTarget::Done(format!(
                "no open change set\n{}The next `semilla step` starts a change set at HEAD.\n",
                self.head_check_line(None)
            )));
        }
        Ok(StatusTarget::Set("session".to_string(), Box::new(session.changeset)))
    }

    /// Phase 1 of the change set, with the records that are there now (no body check).
    fn phase1(&mut self, set: &ChangeSet, commit: bool) -> Result<CheckResult> {
        let saved = self.no_bodies;
        self.no_bodies = true;
        let phase1 = self.check_set(set, commit);
        self.no_bodies = saved;
        phase1
    }

    /// [R112.2-12] True when a fact of phase 1 rejects its step, with the records that are there
    /// now.
    /// Phase 1 runs again only when the records of a live build of a tree of the change set
    /// change (`seen` keeps the last lines of the builds; `None` before the first run).
    fn phase1_rejects(&mut self, set: &ChangeSet, commit: bool, seen: &mut Option<Vec<String>>) -> bool {
        let trees: Vec<(usize, String)> = set.steps.iter().map(|step| (step.index, step.tree_after.clone())).collect();
        let lines = crate::live::progress_lines(&self.repo.cache_dir(), &trees);
        if seen.as_ref() == Some(&lines) {
            return false;
        }
        *seen = Some(lines);
        self.phase1(set, commit).is_ok_and(|phase1| rejects(&phase1.report))
    }

    /// The state of the background check of the key: starts the check if no check exists, and
    /// waits for it if `wait` has a time. [R112.2-12] The wait of the session ends when a fact
    /// of phase 1 rejects its step: a false statement rejects the step when its records are
    /// written. The flag is true when the wait ended so.
    fn status_state(&mut self, key: &str, hash: &str, set: &ChangeSet, wait: Option<u64>, commit: bool) -> Result<(State, bool)> {
        let mut state = crate::background::state(self, key, hash);
        // No check for this change set exists on this machine (a stale report, a forged or copied
        // report note, a new clone): start the check now.
        if matches!(state, State::Stale | State::Missing) && !set.steps.is_empty() {
            crate::background::enqueue(self, &self.status_job(key, hash, set))?;
            crate::background::spawn_worker(self)?;
            // [R127-11] The job of this command is in the queue: the state is not read again
            // (the worker can end it before a second read).
            state = State::Queued;
        }
        let mut rejected = false;
        if let Some(seconds) = wait {
            let timeout = std::time::Duration::from_secs(seconds);
            let started = std::time::Instant::now();
            let mut seen = None;
            // A commit waits for the full result: a reviewer has no use for a part of it.
            state = crate::background::wait_until(self, key, hash, timeout, |app| {
                rejected = !commit && app.phase1_rejects(set, commit, &mut seen);
                rejected
            })?;
            // A lost or failed job: start it again, and run it in this process (M1).
            if state != State::Ready && !rejected && !set.steps.is_empty() && started.elapsed() < timeout {
                crate::background::enqueue(self, &self.status_job(key, hash, set))?;
                state = crate::background::wait(self, key, hash, timeout.saturating_sub(started.elapsed()))?;
            }
        }
        Ok((state, rejected))
    }

    /// The job of the background check of the key.
    fn status_job(&self, key: &str, hash: &str, set: &ChangeSet) -> crate::background::Job {
        crate::background::Job {
            key: key.to_string(),
            hash: hash.to_string(),
            changeset: (key == "session" || crate::configs::override_list().is_some()).then(|| crate::configs::listed(set)),
            mode: self.mode,
        }
    }

    /// The lines of the base, of a tag after the commit, and of the stored build checks.
    fn put_status_notices(&mut self, text: &mut String, set: &ChangeSet, view: &StatusView) {
        let scope = view.commit.is_some().then_some(view.key.as_str());
        if let Some(notice) = self.base_notice(set, scope).filter(|_| !set.steps.is_empty()) {
            put_line(text, &notice.clone());
        }
        // The build code of the base comes next to the base line (design 28.5).
        if let Some(notice) = self.base_build_code_notice(set, scope) {
            put_line(text, &notice);
        }
        // Design 62: a change set of a tag after the commit says so.
        for line in after_commit_lines(set) {
            put_line(text, &line);
        }
        // Design 53: the stored result of the build check of each step.
        for line in semilla_core::claim::build_check_lines(&set.steps) {
            put_line(text, &line);
        }
    }
}

/// [R112.2-12] True when a fact of the agent in phase 1 rejects its step: it is false or not
/// placed with the records that are there (a fact that waits has no result yet).
fn rejects(report: &Report) -> bool {
    report
        .steps
        .iter()
        .flat_map(|step| &step.agent_facts)
        .any(semilla_core::AgentFact::rejects)
}

impl StatusView<'_> {
    /// The first line: the state of the check of this key. The jobs of other keys are not
    /// the business of this result (trial 5: "queued; 1 job(s)" just after `tag`). The line
    /// comes from the result that the command prints: a result that is there is `ready`,
    /// also when the worker stored it after the last look at the queue (batch 5m, B2).
    fn first_line(&self, stored: bool) -> String {
        let key = &self.key;
        match self.state {
            _ if stored => format!("{key}: ready\n"),
            State::Queued => format!("{key}: phase 2 runs in the background\n"),
            // The result went away after the last look (a change of the tools): no result.
            State::Ready => format!("{key}: missing\n"),
            _ => format!("{key}: {}\n", format!("{:?}", self.state).to_lowercase()),
        }
    }

    /// Batch 5y, C4.5. The hint of a result for a commit names the commit: `semilla status
    /// --verbose` with no commit shows the session, which is a different result.
    fn short(&self, report: &Report) -> String {
        let text = short_text(report);
        match self.commit {
            Some(name) => text.replace("`semilla status --verbose`", &format!("`semilla status {name} --verbose`")),
            None => text,
        }
    }

    /// R76.1-1: in the result of a commit, each full-text command names the commit.
    fn scoped(&self, text: String) -> String {
        match self.commit {
            Some(name) => semilla_core::budget::with_commit(&text, name),
            None => text,
        }
    }

    /// The result of phase 2 that this machine computed.
    fn put_stored(&self, text: &mut String, stored: StoredReport) {
        // Design 28.4: a result that ran the changed build code says so first.
        if let Some(line) = App::build_code_notice(&stored.report).filter(|_| !stored.report.not_complete()) {
            put_line(text, &line.clone());
        }
        // The agent gets the short line of the conditions (batch 5x, part E). The
        // reviewer (a `status` with a commit) gets the full lines.
        let lines = match (&stored.report.configs, self.commit) {
            (Some(note), None) => note.agent_lines(stored.report.steps.len(), self.verbose),
            _ => config_lines(&stored.report),
        };
        for line in lines {
            put_line(text, &line);
        }
        text.push_str("phase 2 (computed on this machine):\n");
        text.push_str(&self.scoped(if self.verbose { stored.text } else { self.short(&stored.report) }));
        // Design 40.2: the counts of the map from the MIR elements to the tree.
        if self.verbose {
            for step in stored.report.steps.iter().filter(|step| !step.mir_map.is_empty()) {
                put_line(text, &format!("step {}: {}", step.step, step.mir_map.line()));
            }
        }
    }

    /// The result of phase 1, and the state of phase 2. A wait reads the last error of the
    /// worker from its log.
    fn put_phase1(&self, text: &mut String, phase1: CheckResult, worker_log: &std::path::Path) {
        text.push_str("phase 1 (computed now):\n");
        text.push_str(&self.scoped(if self.verbose { phase1.text } else { self.short(&phase1.report) }));
        if self.stopped {
            // [R112.2-12] The wait ended at the rejection.
            put_line(
                text,
                "phase 2: not ready (queued); the wait ends: a fact of phase 1 rejects its step with the records of the compiler that are there (R112.2-12)",
            );
        } else if self.wait.is_some() {
            let log = std::fs::read_to_string(worker_log).unwrap_or_default();
            let last = log.lines().rev().find(|line| line.contains("failed")).unwrap_or("no message");
            put_line(
                text,
                &format!(
                    "phase 2: not ready ({}); the last error of the worker: {last}",
                    format!("{:?}", self.state).to_lowercase()
                ),
            );
        } else {
            put_line(
                text,
                &format!(
                    "phase 2: not checked on this machine; the check runs now. Wait for it: `semilla status {}`",
                    self.commit.map_or_else(|| "--wait".into(), std::string::ToString::to_string)
                ),
            );
        }
    }

    /// Batch 5y, A3: the first line agrees with the result line. `ready` alone is the first
    /// line of an accepted result only.
    fn agreed_first_line(&self, text: String) -> String {
        let key = &self.key;
        let ready = format!("{key}: ready\n");
        if text.starts_with(&ready)
            && let Some(word) = ["rejected", "not complete"]
                .into_iter()
                .find(|word| result_word(&text).is_some_and(|result| result.starts_with(word)))
        {
            return format!("{key}: ready, {word}\n{}", &text[ready.len()..]);
        }
        text
    }
}
