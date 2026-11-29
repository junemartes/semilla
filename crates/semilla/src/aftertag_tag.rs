//! The parts of the tag of one commit after the commit: the kept note, the new change set, the
//! checks of the step, and the lines of the commit.

use std::fmt::Write as _;
use std::ops::ControlFlow;

use anyhow::{Result, bail};
use semilla_core::report::StepReport;
use semilla_core::text::put_line;
use semilla_core::{AfterCommit, ChangeSet, FailedConfig, Report, Step};

use super::{CommitTag, TagOptions, line_counts, step_body, with_commit_command};
use crate::app::{App, OpenItems};

/// The trees of one commit for its new note.
pub(super) struct TagTrees<'a> {
    pub(super) before: &'a str,
    pub(super) after: &'a str,
    /// True for a merge commit.
    pub(super) merge: bool,
}

/// The names of one commit for the lines of its tag.
pub(super) struct TagNames<'a> {
    pub(super) commit: &'a str,
    pub(super) short: &'a str,
    pub(super) parents: &'a [String],
    pub(super) intent: &'a str,
    /// The lines of the build check.
    pub(super) build_text: &'a str,
}

impl CommitTag {
    /// The tag of a commit that stores no step.
    pub(super) fn no_step(short: String, text: String, open: OpenItems) -> Self {
        CommitTag {
            short,
            text,
            steps: 0,
            facts: 0,
            facts_line: String::new(),
            open,
            reasons: Vec::new(),
        }
    }
}

impl App {
    /// Rule R62.7-1: a commit with a note keeps the note, and `--again` makes it again. Breaks
    /// with the tag of a kept note; else continues with the step of the note to make again.
    pub(super) fn kept_step(&self, commit: &str, short: &str, options: &TagOptions) -> Result<ControlFlow<CommitTag, Option<Step>>> {
        let Ok(note) = self.repo.read_note(commit) else {
            return Ok(ControlFlow::Continue(None));
        };
        let set = serde_json::from_str::<ChangeSet>(&note).ok();
        // R68.10-1: a kept note with a tool error stays an open item.
        let tool_error = set
            .as_ref()
            .and_then(|set| set.after_commit.as_ref())
            .and_then(|after| after.tool_error.clone());
        let what = match &set {
            Some(_) if tool_error.is_some() => format!("a note with a tool error ({})", tool_error.as_deref().unwrap_or_default()),
            Some(set) if set.after_commit.is_some() => "a note of a tag after the commit".to_string(),
            Some(set) => format!("a note with {} step(s) of the agent", set.steps.len()),
            None => "a note that Semilla cannot read".to_string(),
        };
        match &set {
            _ if !options.again => {
                let text = format!(
                    "commit {short} has {what}; the note stays. `semilla tag {short} --again` makes it again; `semilla status {short}` shows its result\n"
                );
                let open = OpenItems {
                    errors: usize::from(tool_error.is_some()),
                    ..Default::default()
                };
                Ok(ControlFlow::Break(CommitTag::no_step(short.to_string(), text, open)))
            }
            Some(set) if set.after_commit.is_none() => {
                bail!("commit {short} has {what}; `--again` makes only a note of a tag after the commit again, so the steps of the agent stay");
            }
            Some(set) => Ok(ControlFlow::Continue(set.steps.first().cloned())),
            None => Ok(ControlFlow::Continue(None)),
        }
    }

    /// The change set of the tag: one step from the tree before to the tree after.
    pub(super) fn tag_set(&self, trees: &TagTrees, intent: &str, kept: Option<Step>) -> ChangeSet {
        // Rule R62.7-2: `--again` keeps the facts, the tags, and the reasons of the agent. The
        // check shows each one that does not hold.
        let (agent, tags, reasons) = kept.map_or_default(|step| (step.agent, step.tags, step.reasons));
        let step = Step {
            index: 0,
            intent: intent.to_string(),
            claims: Vec::new(),
            tree_before: trees.before.to_string(),
            tree_after: trees.after.to_string(),
            reasons,
            syntax_only: false,
            build_check: None,
            agent,
            tags,
            configurations: Some(self.new_list.clone()),
        };
        let after_commit = AfterCommit {
            merge: trees.merge,
            ..Default::default()
        };
        ChangeSet {
            base_tree: trees.before.to_string(),
            head_tree: trees.after.to_string(),
            steps: vec![step],
            after_commit: Some(after_commit),
            ..Default::default()
        }
    }

    /// The check of `semilla step` for the two trees of the tag (rule R62.3-1).
    pub(super) fn tag_check(&mut self, set: &mut ChangeSet) -> Result<Report> {
        let mut result = self.check_step_of(set, 0);
        // Rule R62.5-3: an error that stops the compiled check does not stop the tag. The step
        // gets the facts of the syntax tree (a syntax-only check, R83.1-3), and the error is an
        // open item of the note.
        if let Err(error) = &result {
            let error = format!("{error:#}");
            set.steps[0].syntax_only = true;
            set.after_commit.as_mut().unwrap().compiled_error = Some(error);
            let saved = self.no_bodies;
            self.no_bodies = true;
            result = self.check_step_of(set, 0);
            self.no_bodies = saved;
        }
        Ok(result?.report)
    }

    /// The build check of `semilla step` (design 53): the record of the step and the lines of
    /// the check. A failure is an open item (R62.5-2).
    pub(super) fn tag_build_check(&mut self, before: &str, after: &str) -> (semilla_core::BuildCheck, String) {
        match self.build_check(before, after) {
            crate::buildcheck::Outcome::Stored { record, lines } => (
                record,
                lines.iter().fold(String::new(), |mut out, line| {
                    let _ = writeln!(out, "{line}");
                    out
                }),
            ),
            crate::buildcheck::Outcome::Fails { text, record } => (record, text),
            crate::buildcheck::Outcome::CannotRun { text } => {
                let cause = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .trim_start_matches("! build check: cannot run: ")
                    .to_string();
                (semilla_core::BuildCheck::CannotRun { cause }, text)
            }
        }
    }

    /// The lines of the tagged commit. Stores the record of the printed text of the step.
    pub(super) fn tag_text(&self, names: &TagNames, report: &Report, open: &OpenItems, set: &ChangeSet, step_report: &StepReport) -> String {
        let short = names.short;
        let mut text = String::new();
        let from = match names.parents.first() {
            Some(parent) => format!(
                "the first parent {}",
                self.repo.git(&["rev-parse", "--short", parent]).unwrap_or_else(|_| parent.clone())
            ),
            None => "the empty tree (a root commit)".to_string(),
        };
        put_line(
            &mut text,
            &format!(
                "tagged {} after the commit: one step from {from} to the commit {} · {}",
                names.commit,
                semilla_core::text::quoted(names.intent),
                line_counts(&report.facts_text(), &open.texts())
            ),
        );
        for line in crate::app::after_commit_lines(set).into_iter().skip(1) {
            put_line(&mut text, &line);
        }
        text.push_str(names.build_text);
        // A build with a limit of the sandbox missing, the build code, and the configurations:
        // the lines of `semilla step`.
        for warning in crate::oracle::build_warnings() {
            put_line(&mut text, &format!("  ! {warning}"));
        }
        // The lines of the step outside its report, each with no cut (R76.1-1): the record of
        // the printed text keeps them.
        let mut outside: Vec<String> = Vec::new();
        outside.extend(
            report
                .build_code
                .as_ref()
                .and_then(|note| note.step_line_with(0, semilla_normal::sandbox::missing().map(|missing| missing.state()).as_deref()))
                .map(|line| format!("  {line}")),
        );
        outside.extend(crate::app::config_lines(report).into_iter().map(|line| format!("  {line}")));
        for line in &outside {
            put_line(
                &mut text,
                &with_commit_command(
                    &semilla_verify::views::fit_line(line, &semilla_core::budget::step_text_command(0)),
                    short,
                    0,
                ),
            );
        }
        // R76.1-1: the record of the printed text of the step of the note.
        self.store_printed(&set.steps[0], step_report, &outside);
        text.push_str(&with_commit_command(&step_body(step_report), short, 0));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }
}

/// Rule R62.5-3: each configuration of the compiled check that does not build, or `None` if
/// the report has no note of the configurations.
pub(super) fn failed_configs(report: &Report) -> Option<Vec<FailedConfig>> {
    let note = report.configs.as_ref()?;
    let sides = [crate::oracle::BEFORE_SIDE, crate::oracle::AFTER_SIDE, crate::oracle::BOTH_SIDES];
    Some(
        note.not_checked
            .iter()
            .filter(|gap| sides.iter().any(|side| gap.cause.starts_with(side)))
            .map(|gap| FailedConfig {
                name: gap.name.clone(),
                cause: gap.cause.clone(),
            })
            .collect(),
    )
}
