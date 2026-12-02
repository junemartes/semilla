//! A tag after the commit (design 62): `semilla tag <rev>` and `semilla tag A..B` on commits
//! with no change set of the agent.
//!
//! Semilla makes one step for each commit: the tree before is the tree of the first parent (the
//! empty tree for a root commit), and the tree after is the tree of the commit. The check of the
//! step is the check of `semilla step` ([`App::check_step_of`]), and the build check is the
//! build check of `semilla step`. The trees come from the git objects: the command changes no
//! file of the working tree, not the index, not `HEAD`, not the branch, and not the session of
//! the agent. The only writes to the repository are the git notes.

use anyhow::{Context, Result, bail};
use semilla_core::text::put_line;
use semilla_core::{AfterCommit, ChangeSet, Group, GroupKind};
use std::fmt::Write as _;

use crate::app::{App, OpenItems};

#[path = "aftertag_commit.rs"]
mod commit;

#[path = "aftertag_tag.rs"]
mod tag;

use commit::{CommitPlace, StepInput, agent_lines};
use std::ops::ControlFlow;
use tag::{TagNames, TagTrees, failed_configs};

/// The options of a tag after the commit.
#[derive(Clone, Debug, Default)]
pub(crate) struct TagOptions {
    /// Make the note of a commit again (rule R62.7-2).
    pub again: bool,
}

/// The tag of one commit after the commit.
struct CommitTag {
    /// The short hash of the commit, for the commands.
    short: String,
    /// The text of the commit: its head line, then the lines of the step.
    text: String,
    /// The count of the steps and of the facts that the command stored (0 for a commit that
    /// keeps its note).
    steps: usize,
    facts: usize,
    /// The facts part of the result line of one commit: `14 facts`, or the counts of the
    /// compare results with the compiled check.
    facts_line: String,
    open: OpenItems,
    /// The reason entries (`KEY=<why>`) for each open spotlight.
    reasons: Vec<String>,
}

impl App {
    /// `semilla tag [REV | A..B]`. Returns the text and true if no commit has an open item.
    ///
    /// The change set of the session is used when it belongs to the commit (rule R62.8-1): the
    /// session has stored steps that are not tagged and no commit is given, or the change set
    /// starts at the tree of the first parent of the commit, or the session is the tagged change
    /// set of the commit. An open step or a replay with no commit given keeps the behavior of
    /// today. Each other commit gets a tag after the commit.
    pub(crate) fn tag_command(&mut self, spec: Option<&str>, options: &TagOptions) -> Result<(String, bool)> {
        if let Some((from, to)) = spec.and_then(|spec| spec.split_once("..")) {
            return self.tag_range(from, to, options);
        }
        let rev = spec.unwrap_or("HEAD");
        if self.session_owns(spec)? {
            if options.again {
                bail!("the change set of the session has the steps of the agent for this commit; `--again` is for a tag after the commit");
            }
            return Ok((self.tag(rev)?, true));
        }
        let tag = self.tag_after(rev, options)?;
        let mut text = String::new();
        let open = tag.open.texts();
        if tag.steps == 0 {
            // The commit keeps its note, or it has no change.
            text.push_str(&tag.text);
            return Ok((text, true));
        }
        put_line(&mut text, &result_line(tag.steps, None, &tag.facts_line, &open));
        text.push_str(&tag.text);
        text.push_str(&reason_commands(std::slice::from_ref(&tag)));
        Ok((text, open.is_empty()))
    }

    /// True if the change set of the session belongs to the commit (rule R62.8-1).
    fn session_owns(&mut self, spec: Option<&str>) -> Result<bool> {
        let session = self.load_session()?;
        let open_set = !session.changeset.steps.is_empty() && session.tagged.is_none();
        if spec.is_none() && (open_set || session.open.is_some() || session.replay.is_some()) {
            return Ok(true);
        }
        let Ok(commit) = self
            .repo
            .git(&["rev-parse", "--verify", &format!("{}^{{commit}}", spec.unwrap_or("HEAD"))])
        else {
            return Ok(false);
        };
        if session.tagged.as_deref() == Some(commit.as_str()) && !session.changeset.steps.is_empty() {
            return Ok(true);
        }
        let parent = self.repo.commit_tree(&format!("{commit}^")).ok();
        Ok(open_set && parent.as_deref() == Some(session.changeset.base_tree.as_str()))
    }

    /// `semilla tag A..B`: a tag after the commit for each commit of the first-parent chain from
    /// `A` (not included) to `B`, in order (rule R62.2-1).
    fn tag_range(&mut self, from: &str, to: &str, options: &TagOptions) -> Result<(String, bool)> {
        let (from, to) = (if from.is_empty() { "HEAD" } else { from }, if to.is_empty() { "HEAD" } else { to });
        let start = self
            .repo
            .git(&["rev-parse", "--verify", &format!("{from}^{{commit}}")])
            .with_context(|| format!("`{from}` is not a commit"))?;
        let end = self
            .repo
            .git(&["rev-parse", "--verify", &format!("{to}^{{commit}}")])
            .with_context(|| format!("`{to}` is not a commit"))?;
        // The first-parent chain from the end back to the start. The start must be on it.
        let mut chain = Vec::new();
        let mut at = end.clone();
        while at != start {
            chain.push(at.clone());
            match self.repo.parents(&at)?.into_iter().next() {
                Some(parent) => at = parent,
                None => bail!(
                    "`{from}` is not on the first-parent chain of `{to}`; a range `A..B` needs a commit `A` that is a first-parent ancestor of `B`"
                ),
            }
        }
        chain.reverse();
        if chain.is_empty() {
            bail!("the range `{from}..{to}` has no commit");
        }
        let started = std::time::Instant::now();
        let mut tags = Vec::new();
        for commit in &chain {
            // R68.10-1: a tool error stops the tag of one commit, not the range. The commit gets
            // a note with the error, and the range continues with the next commit.
            match self.tag_after(commit, options) {
                Ok(tag) => tags.push(tag),
                Err(error) => tags.push(self.error_tag(commit, &format!("{error:#}"))),
            }
        }
        crate::timing("tag a range after the commit", started);
        let mut open = OpenItems::default();
        let (mut steps, mut facts) = (0, 0);
        for tag in &tags {
            open.add(&tag.open);
            steps += tag.steps;
            facts += tag.facts;
        }
        let texts = open.texts();
        let mut text = String::new();
        put_line(&mut text, &result_line(steps, Some(chain.len()), &facts_text(facts), &texts));
        for tag in &tags {
            text.push_str(&tag.text);
        }
        text.push_str(&reason_commands(&tags));
        Ok((text, texts.is_empty()))
    }

    /// R68.10-1: the tag of a commit of a range whose tag stops with a tool error. A commit with
    /// no note gets a note with the error and no step (`semilla tag REV --again` makes it
    /// again). A commit with a note keeps it: the error is only a line of the output. The error
    /// is an open item, so the exit code is 1.
    fn error_tag(&mut self, commit: &str, error: &str) -> CommitTag {
        let short = self
            .repo
            .git(&["rev-parse", "--short", commit])
            .unwrap_or_else(|_| commit[..commit.len().min(12)].to_string());
        let error = semilla_core::text::inline(error);
        let stored = if self.repo.read_note(commit).is_ok() {
            "the note of the commit stays".to_string()
        } else {
            let before = self
                .repo
                .parents(commit)
                .ok()
                .and_then(|parents| parents.first().cloned())
                .and_then(|parent| self.repo.commit_tree(&parent).ok())
                .or_else(|| self.repo.empty_tree().ok())
                .unwrap_or_default();
            let after = self.repo.commit_tree(commit).unwrap_or_default();
            let set = ChangeSet {
                base_tree: before,
                head_tree: after,
                after_commit: Some(AfterCommit {
                    tool_error: Some(error.clone()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            match serde_json::to_string_pretty(&set)
                .map_err(anyhow::Error::from)
                .and_then(|text| self.repo.write_note(commit, &text))
            {
                Ok(()) => format!("the note has the error; `semilla tag {short} --again` makes it again"),
                Err(note_error) => format!(
                    "Semilla cannot store the note: {}",
                    semilla_core::text::inline(&format!("{note_error:#}"))
                ),
            }
        };
        let text = format!("commit {short}: a tool error stops the tag of this commit; the range continues ({stored}): {error}\n");
        CommitTag {
            short,
            text,
            steps: 0,
            facts: 0,
            facts_line: String::new(),
            open: OpenItems {
                errors: 1,
                ..Default::default()
            },
            reasons: Vec::new(),
        }
    }

    /// The tag of one commit after the commit (rules R62.1-1 to R62.7-2).
    fn tag_after(&mut self, rev: &str, options: &TagOptions) -> Result<CommitTag> {
        let commit = self
            .repo
            .git(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])
            .with_context(|| format!("`{rev}` is not a commit"))?;
        let short = self
            .repo
            .git(&["rev-parse", "--short", &commit])
            .unwrap_or_else(|_| commit[..commit.len().min(12)].to_string());
        let kept = match self.kept_step(&commit, &short, options)? {
            ControlFlow::Break(tag) => return Ok(tag),
            ControlFlow::Continue(kept) => kept,
        };
        let parents = self.repo.parents(&commit)?;
        let after = self.repo.commit_tree(&commit)?;
        let before = match parents.first() {
            Some(parent) => self.repo.commit_tree(parent)?,
            None => self.repo.empty_tree()?,
        };
        if before == after {
            let text = format!("commit {short} changes no file (its tree is the tree of its first parent): no note\n");
            return Ok(CommitTag::no_step(short, text, OpenItems::default()));
        }
        // Design 28: the first parent of the commit is the start point of the reviewer.
        self.trusted_bases.borrow_mut().insert(before.clone());
        let subject = self.repo.subject(&commit).unwrap_or_default();
        let intent = if subject.trim().is_empty() {
            format!("commit {short}")
        } else {
            subject.trim().to_string()
        };
        let trees = TagTrees {
            before: &before,
            after: &after,
            merge: parents.len() > 1,
        };
        let mut set = self.tag_set(&trees, &intent, kept);
        let report = self.tag_check(&mut set)?;
        let compiled = !set.steps[0].syntax_only;
        let (record, build_text) = self.tag_build_check(&before, &after);
        set.steps[0].build_check = Some(record);
        if let Some(failed) = failed_configs(&report) {
            set.after_commit.as_mut().unwrap().failed_configs = failed;
        }
        let step_report = report.steps.first().cloned().unwrap_or_default();
        let kind = semilla_verify::organize::derived_kind(&[&step_report]).unwrap_or(GroupKind::Change);
        set.groups = vec![Group {
            id: "G1".into(),
            title: intent.clone(),
            kind,
            why: String::new(),
            steps: vec![0],
        }];
        // Rule R62.5-1: the commit is already there, so the note is always stored.
        self.repo.write_note(&commit, &serde_json::to_string_pretty(&set)?)?;
        // The compiled check ran here: store it as the report of the commit, as `tag` does, so
        // that `status` and `review` need no new run on this machine.
        let report = self.store_commit_report(&report, &set, &commit, compiled);
        let open = OpenItems::of(&report, &set);
        let names = TagNames {
            commit: &commit,
            short: &short,
            parents: &parents,
            intent: &intent,
            build_text: &build_text,
        };
        let text = self.tag_text(&names, &report, &open, &set, &step_report);
        let reasons = crate::onestep::missing_reasons(&step_report);
        let facts = step_report.facts.len();
        Ok(CommitTag {
            short,
            text,
            steps: 1,
            facts,
            facts_line: report.facts_text(),
            open,
            reasons,
        })
    }
}

/// The facts of a step in the text of `semilla step` (rule R62.3-1): the text report of the
/// step without its first line (the step line).
pub(crate) fn step_body(report: &semilla_core::report::StepReport) -> String {
    let body = semilla_verify::views::text_report_with(std::slice::from_ref(report), !report.accepted());
    body.lines().skip(1).fold(String::new(), |mut out, line| {
        let _ = writeln!(out, "{line}");
        out
    })
}

/// The gap list names the command of a stored step of the session. In the output of a commit,
/// the command names the commit: `semilla fact --commit SHORT`. One step of a note is the
/// last step, so the command needs no `--step`; a different step keeps `--step N`. Each
/// full-text command (R76.1-1) gets `--commit SHORT` too: it names the step of the note.
fn with_commit_command(text: &str, short: &str, index: usize) -> String {
    let step_command = format!("{}{index} ", semilla_core::report::GAP_COMMAND);
    let step_option = if index == 0 { String::new() } else { format!("--step {index} ") };
    let commit_command = semilla_core::report::GAP_COMMAND.replace("semilla fact --step ", &format!("semilla fact --commit {short} {step_option}"));
    semilla_core::budget::with_commit(&text.replace(&step_command, &commit_command), short)
}

/// `14 facts`.
fn facts_text(count: usize) -> String {
    format!("{count} fact{}", if count == 1 { "" } else { "s" })
}

/// The counts and the open items: `1 step · 14 facts · 2 open spotlights`.
fn line_counts(facts: &str, open: &[String]) -> String {
    std::iter::once(facts.to_string())
        .chain(open.iter().cloned())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The result line of a tag after the commit (rule R62.5-4).
fn result_line(steps: usize, commits: Option<usize>, facts: &str, open: &[String]) -> String {
    let commits = commits.map_or_default(|count| format!("{count} commit{} · ", if count == 1 { "" } else { "s" }));
    format!(
        "result: {} · {commits}{steps} step{} · {}",
        semilla_core::report::AFTER_COMMIT,
        if steps == 1 { "" } else { "s" },
        line_counts(facts, open)
    )
}

/// The last lines: the exact command that adds the reasons of each commit (rule R62.5-5).
fn reason_commands(tags: &[CommitTag]) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let mut text = String::new();
    let open: Vec<&CommitTag> = tags.iter().filter(|tag| !tag.reasons.is_empty()).collect();
    if open.is_empty() {
        return text;
    }
    put_line(&mut text, "to give the reason for each open spotlight, run:");
    for tag in open {
        let reasons: Vec<String> = tag.reasons.iter().map(|reason| format!("--reason {}", quote(reason))).collect();
        put_line(&mut text, &format!("  semilla fact --commit {} {}", tag.short, reasons.join(" ")));
    }
    text
}

/// Each possible split of each reason text (design 37.6): the check runs with each key, and the
/// longest key that a fact uses is the key of the text. Used by `semilla fact --commit` and by
/// `semilla fact --step` (R68.11-1).
pub(crate) fn reason_splits(reasons: &[String]) -> Result<Vec<Vec<(String, String)>>> {
    let mut splits: Vec<Vec<(String, String)>> = Vec::new();
    for text in reasons {
        let options: Vec<(String, String)> = text
            .match_indices('=')
            .map(|(at, _)| (text[..at].trim().to_string(), text[at + 1..].trim().to_string()))
            .filter(|(key, reason)| !key.is_empty() && !reason.is_empty())
            .collect();
        if options.is_empty() {
            bail!("`--reason {text}` is not KEY=TEXT with a text. The reviewer reads the reason: say why the change is correct");
        }
        splits.push(options);
    }
    Ok(splits)
}

/// The reasons that a step keeps after `chosen_reasons`.
#[derive(Default)]
pub(crate) struct Chosen {
    /// The new reasons of the step: the key of each one and its text.
    pub(crate) reasons: std::collections::BTreeMap<String, String>,
    /// The count of new or changed reasons.
    pub(crate) count: usize,
    /// [R130-18] The line of each reason whose key names only spotlights of Rust code: the step
    /// keeps no such text, and it rejects nothing.
    pub(crate) removed: Vec<String>,
}

/// The key of each reason text: the longest key of its splits that a fact of the step uses with
/// the text. Returns the new reasons of the step (from `base`), or the texts that belong to no
/// fact.
pub(crate) fn chosen_reasons(
    report: &semilla_core::report::StepReport,
    base: &std::collections::BTreeMap<String, String>,
    reasons: &[String],
    splits: &[Vec<(String, String)>],
) -> std::result::Result<Chosen, Vec<String>> {
    let used = |key: &str, reason: &str| {
        report
            .facts
            .iter()
            .any(|fact| fact.reason.as_deref() == Some(reason) && crate::onestep::fact_keys(fact).iter().any(|found| found == key))
    };
    let mut chosen = Chosen {
        reasons: base.clone(),
        ..Chosen::default()
    };
    let mut unused = Vec::new();
    for (text, options) in reasons.iter().zip(splits) {
        let mut fits: Vec<&(String, String)> = options.iter().filter(|(key, reason)| used(key, reason)).collect();
        fits.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
        let removed = options.iter().find(|(key, _)| report.removed_reason(key));
        match (fits.first(), removed) {
            (Some((key, reason)), _) => chosen.count += usize::from(chosen.reasons.insert(key.clone(), reason.clone()).as_ref() != Some(reason)),
            (None, Some((key, _))) => chosen.removed.push(semilla_core::report::removed_reason_line(key)),
            (None, None) => unused.push(text.clone()),
        }
    }
    if unused.is_empty() { Ok(chosen) } else { Err(unused) }
}

impl App {
    /// `semilla fact --commit REV`: adds facts, tags, and reasons of the agent to a step of the
    /// note of a commit (rule R62.6-1). The checks are the checks of `semilla fact`, and a reason
    /// must belong to a spotlight of the step. A false fact, a tag with no edit, or a reason
    /// that belongs to no fact stores nothing. No build check runs again: the trees of the step
    /// do not change. Returns the text and true if the note is stored.
    pub(crate) fn add_to_commit(
        &mut self,
        rev: &str,
        step: Option<usize>,
        same: &[String],
        change: &[String],
        tags: &[String],
        reasons: &[String],
    ) -> Result<(String, bool)> {
        let (commit, mut set) = self.commit_changeset(rev)?;
        let short = self.repo.git(&["rev-parse", "--short", &commit]).unwrap_or_else(|_| commit.clone());
        let place = CommitPlace::of(&set, step, &short)?;
        let index = place.index;
        let added = semilla_core::AgentFacts {
            same: same.to_vec(),
            change: change.to_vec(),
            ..Default::default()
        };
        place.check_input(&added, tags, reasons)?;
        let splits = reason_splits(reasons)?;
        let mut counts = [0usize; 3];
        let mut removed = Vec::new();
        let input = StepInput {
            same,
            change,
            tags,
            splits: &splits,
        };
        let stored = &mut set.steps[index];
        let base_reasons = input.merge_into(stored, &mut counts);
        // R62.5-3: the compiled check of this note stopped, so the step has the facts of the
        // syntax tree (a syntax-only check, R83.1-3).
        stored.syntax_only = set.after_commit.as_ref().is_some_and(|after| after.compiled_error.is_some());
        let (intent, compiled) = (stored.intent.clone(), !stored.syntax_only);
        let saved = self.no_bodies;
        self.no_bodies = saved || !compiled;
        let mut result = self.check_step_of(&set, index);
        if let Ok(found) = &result {
            // The key of each reason text: the longest key that a fact of the step uses.
            let report = found.report.steps.first().cloned().unwrap_or_default();
            match chosen_reasons(&report, &base_reasons, reasons, &splits) {
                Ok(chosen) => {
                    counts[2] += chosen.count;
                    removed = chosen.removed;
                    // The step keeps only the key of each text. The check runs again with these keys.
                    if chosen.reasons != set.steps[index].reasons {
                        set.steps[index].reasons = chosen.reasons;
                        result = self.check_step_of(&set, index);
                    }
                }
                Err(unused) => {
                    self.no_bodies = saved;
                    return Ok((place.unused_reasons_text(&unused, &report), false));
                }
            }
        }
        self.no_bodies = saved;
        let result = result?;
        let report = result.report.steps.first().cloned().unwrap_or_default();
        let lines: Vec<String> = removed.into_iter().chain(agent_lines(&report)).collect();
        if let Some(error) = report.tags.iter().filter(|tag| tag.form).find_map(|tag| tag.error.clone()) {
            bail!("{error}");
        }
        if let Some(text) = place.false_facts_text(&report, &lines) {
            return Ok((text, false));
        }
        self.repo.write_note(&commit, &serde_json::to_string_pretty(&set)?)?;
        // The report of the compiled check is for the old note: store the new one.
        let full = self.store_commit_report(&result.report, &set, &commit, compiled);
        let mut text = place.stored_text(counts, &intent, &lines);
        if set.after_commit.is_some() {
            place.put_after_commit(&mut text, &full, &set, &report);
        }
        // R76.1-1: the record of the printed text of the step with its new facts, and the
        // command of the full text of the step.
        if let Some(step) = set.steps.get(index) {
            self.store_printed(step, &report, &[]);
        }
        put_line(
            &mut text,
            &format!(
                "For each fact of the step, run `{}`.",
                semilla_core::budget::with_commit(&semilla_core::budget::step_text_command(index), &short)
            ),
        );
        Ok((text, true))
    }
}
