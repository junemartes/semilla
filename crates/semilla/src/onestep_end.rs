//! The end of the check of a step: the build check, and the parts of the text that the reject
//! and the accept print.

use semilla_core::text::put_line;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Result, bail};

use super::EarlyTask;
use super::run::StepRun;
use crate::app::{App, CheckResult};

/// The parts of the result of a step that the reject and the accept print.
pub(super) struct StepEnd {
    pub(super) result: CheckResult,
    pub(super) report: semilla_core::report::StepReport,
    /// The step that the check used (the open step of the session).
    pub(super) checked: Option<semilla_core::Step>,
    pub(super) accepted: bool,
    pub(super) build_record: Option<semilla_core::BuildCheck>,
    pub(super) build_lines: Vec<String>,
    /// The cause that stops the step after the build check: true when the code does not build,
    /// false when the check cannot run, with the text of the check.
    pub(super) build_stop: Option<(bool, String)>,
    /// The start of the printed text.
    pub(super) text: String,
    /// The text of the report of the step.
    pub(super) body: String,
    /// Each reason that no fact and no claim uses.
    pub(super) unused: Vec<(String, String, String)>,
    /// The unused keys that are a module path or a crate name.
    pub(super) wide_keys: BTreeMap<String, &'static str>,
    pub(super) base_line: String,
    pub(super) sandbox_line: String,
    /// The lines of the step outside its report.
    pub(super) outside: Vec<String>,
}

impl StepRun<'_> {
    /// Runs the build check, and gives the parts of the text of the step. Stores the record of
    /// the printed text of the step.
    pub(super) fn step_end(&self, app: &mut App, result: CheckResult, early: &mut EarlyTask) -> Result<StepEnd> {
        let report = result.report.steps.first().cloned().unwrap_or_default();
        // R76.1-1: the step that the check used (the open step of the session), for the record
        // of the printed text and for the full-text commands after a rejected step.
        let checked = app
            .current_changeset()
            .ok()
            .and_then(|set| set.steps.last().cloned())
            .filter(|step| step.index == self.index);
        // Design 55.3: a line number of a tag after the last line of its file is an error of
        // the form of the command, as a tag with no name.
        if let Some(error) = report.tags.iter().filter(|tag| tag.form).find_map(|tag| tag.error.clone()) {
            app.save_session(&self.restore())?;
            bail!("{error}");
        }
        let accepted = report.accepted();
        // Design 53: the build check of the new tree, after the syntax phase. It runs also for a
        // step that the syntax phase does not accept, so that one result shows each cause. The
        // result of a tree that builds is in the cache: the next command does not build again.
        // Rule 9: a compiled check of this command that does not accept the step built the new
        // tree, or it has a different cause for the reject. No second build runs.
        let build = if !self.request.fast && !accepted {
            app.note_compiled_build(&self.before, &self.tree);
            None
        } else {
            Some(app.build_check_with(&self.before, &self.tree, early.take()))
        };
        let (build_record, build_lines, build_stop) = match build {
            None => (None, Vec::new(), None),
            Some(crate::buildcheck::Outcome::Stored { record, lines }) => (Some(record), lines, None),
            Some(crate::buildcheck::Outcome::Fails { text, .. }) => (None, Vec::new(), Some((true, text))),
            Some(crate::buildcheck::Outcome::CannotRun { text }) => (None, Vec::new(), Some((false, text))),
        };
        let body = body_text(&report, accepted);
        let mut text = String::new();
        if let Some(commit) = &self.closed {
            put_line(
                &mut text,
                &format!("the change set of {commit} is tagged and closed; a new change set starts at HEAD"),
            );
        }
        let unused = self.unused_reasons(&report);
        let wide_keys = self.wide_keys(app, &unused);
        // The first step of a change set states its base commit after the result line (design
        // 25.2). A change set with no step: its base commit is HEAD.
        let base_line = if self.index == 0 {
            app.base_notice(&semilla_core::ChangeSet::default(), None)
                .map_or_default(|notice| format!("{notice}\n"))
        } else {
            String::new()
        };
        // A build with a limit of the sandbox missing (design 27), and a file of the records
        // folder that is not a record (design 28.8): each result says so.
        let sandbox_line: String = crate::oracle::build_warnings().iter().fold(String::new(), |mut out, warning| {
            let _ = writeln!(out, "  ! {warning}");
            out
        });
        let outside = outside_lines(self.index, &result);
        // R76.1-1: a cut line names the command of the full text of the step.
        let step_command = semilla_core::budget::step_text_command(self.index);
        let sandbox_line = format!(
            "{sandbox_line}{}",
            outside.iter().fold(String::new(), |mut out, line| {
                let _ = writeln!(out, "{}", semilla_verify::views::fit_line(line, &step_command));
                out
            })
        );
        // R76.1-1: the record of the printed text of the step, stored or rejected.
        if let Some(step) = &checked {
            app.store_printed(step, &report, &outside);
        }
        Ok(StepEnd {
            result,
            report,
            checked,
            accepted,
            build_record,
            build_lines,
            build_stop,
            text,
            body,
            unused,
            wide_keys,
            base_line,
            sandbox_line,
            outside,
        })
    }

    /// A reason that no fact and no claim uses (brief 5f, A4): a partial or wrong anchor. The
    /// step tells it, and the command to run again omits it.
    fn unused_reasons(&self, report: &semilla_core::report::StepReport) -> Vec<(String, String, String)> {
        self.reason_keys
            .iter()
            // Design 37.19: a kind reason is in use only if it covers a spotlight.
            .filter(|(_, key, reason)| {
                if key.starts_with(semilla_core::report::KIND_KEY) {
                    !report.facts.iter().any(|fact| fact.reason_key.as_ref() == Some(key))
                } else {
                    !report.facts.iter().any(|fact| fact.reason.as_ref() == Some(reason)) && !self.claim_anchors.contains(key)
                }
            })
            .cloned()
            .collect()
    }

    /// The unused keys that are a module path or a crate name.
    fn wide_keys(&self, app: &mut App, unused: &[(String, String, String)]) -> BTreeMap<String, &'static str> {
        let mut wide_keys: BTreeMap<String, &'static str> = BTreeMap::new();
        if !unused.is_empty()
            && let Ok(after_ws) = app.workspace(&self.tree)
        {
            for (_, key, _) in unused {
                if after_ws.crates.iter().any(|found| found.name == *key) {
                    wide_keys.insert(key.clone(), "crate");
                } else if after_ws.items.get(key).is_some_and(|item| item.kind == semilla_syntax::ItemKind::Mod) {
                    wide_keys.insert(key.clone(), "module");
                }
            }
        }
        wide_keys
    }
}

/// The text of the report of the step, with no head line.
fn body_text(report: &semilla_core::report::StepReport, accepted: bool) -> String {
    // A rejected step prints the full text of each failed claim in its first lines. The claim
    // list then has only the status and a short cause (brief 5g, item 4).
    let body = semilla_verify::views::text_report_with(std::slice::from_ref(report), !accepted);
    let body = body.lines().skip(1).collect::<Vec<_>>().join("\n");
    // Design 54.4: a rejected step is not stored, so `semilla fact` has no step for the
    // gaps. The line gives the options for the command of the step.
    if accepted {
        body
    } else {
        body.lines()
            .map(|line| match line.trim_start().strip_prefix(semilla_core::report::GAP_COMMAND) {
                Some(rest) => format!(
                    "  {} {}",
                    semilla_core::report::GAP_OPTIONS,
                    rest.split_once(' ').map_or_default(|(_, options)| options)
                ),
                None => line.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The lines of the step outside its report, each with no cut (R76.1-1): the record of the
/// printed text keeps them for `semilla expand --step S`.
fn outside_lines(index: usize, result: &CheckResult) -> Vec<String> {
    let mut outside: Vec<String> = Vec::new();
    // Build code that the change set changes (design 28): the step that changes it has the
    // full line, and each later step has the short form.
    outside.extend(
        result
            .report
            .build_code
            .as_ref()
            .and_then(|note| note.step_line_with(index, semilla_normal::sandbox::missing().map(|missing| missing.state()).as_deref()))
            .map(|line| format!("  {line}")),
    );
    // A configuration of the default list with no check in this step (batch 5s, B1): one
    // line. A step with a check in each configuration has no line.
    // [R85.4-3] A step with a list that is not the full list (design 85) has the line of
    // the checked configurations too.
    outside.extend(
        result
            .report
            .configs
            .iter()
            .filter(|note| note.partial)
            .map(|note| format!("  {}", note.checked_line())),
    );
    outside.extend(
        result
            .report
            .configs
            .iter()
            .flat_map(|note| note.gap_lines(1).into_iter().chain(note.feature_line()))
            .map(|line| format!("  {line}")),
    );
    // A configuration that Semilla added for a joint state of this step (batch 5u, part C): one line.
    outside.extend(
        result
            .report
            .configs
            .iter()
            .filter_map(semilla_core::report::ConfigNote::added_line)
            .map(|line| format!("  {line}")),
    );
    outside
}

impl StepEnd {
    /// The line of an unused reason with the key `key`, with a hint for the right key.
    pub(super) fn unused_line(&self, key: &str) -> String {
        let report = &self.report;
        if report.removed_reason(key) {
            return semilla_core::report::removed_reason_line(key);
        }
        // A key that is the name of a body, not the anchor of its fact (batch 5l, B3): the
        // message gives the key of the fact.
        let keys: Vec<String> = report
            .facts
            .iter()
            .filter(|fact| fact.spotlight_why.is_some() && fact.affected.iter().any(|affected| affected == key))
            .map(|fact| {
                format!(
                    "`{}`",
                    fact.at.as_ref().map_or_else(|| fact.part.clone(), std::string::ToString::to_string)
                )
            })
            .collect();
        // Batch 5y, B3: a key that is the file of a fact, or the text of a fact. A message
        // prints these texts, so the message gives the keys that the next call accepts.
        let file_keys: Vec<String> = report
            .facts
            .iter()
            .filter(|fact| fact.spotlight && fact.reason.is_none())
            .filter(|fact| {
                fact.description == key
                    || (fact.at.is_none() && fact.part.strip_prefix(key).is_some_and(|rest| rest.starts_with(':') && rest.len() > 1))
            })
            .map(|fact| format!("`{}`", fact.reason_place()))
            .collect();
        let hint = if !keys.is_empty() {
            format!(
                ". `{key}` is a body of a fact with a spotlight: the key of the reason is {}",
                keys.join(", ")
            )
        } else if !file_keys.is_empty() {
            format!(
                ". `{key}` is not the key of a reason. Each fact has its own key: {}",
                file_keys.join(", ")
            )
        } else if let Some(kind) = key.strip_prefix(semilla_core::report::KIND_KEY) {
            // Design 37.19: a kind reason for a kind with no open spotlight in this step.
            if kind == semilla_core::report::BUILD_CODE_KIND {
                ". A kind reason does not cover build code: each changed file of build code needs its own reason".to_string()
            } else if semilla_core::report::SPOTLIGHT_KINDS.iter().any(|(name, _)| *name == kind) {
                format!(". No open spotlight of this step has the kind `{kind}`")
            } else {
                format!(". `{kind}` is not the name of a kind. The kinds: {}", semilla_core::report::kind_names())
            }
        } else if let Some(kind) = self.wide_keys.get(key) {
            // Batch 5x, part D: a module path and a crate name are not a key of a reason.
            format!(
                ". `{key}` is a {kind}, and a {kind} is not a valid key of a reason. A key is the path of an item (a function, a method, a constant, a static, a type, a trait), the exact key of a spotlight, or a file key (`path/to/file:`)"
            )
        } else {
            String::new()
        };
        format!("  ! the reason for `{key}` belongs to no fact of this step; Semilla does not use it{hint}")
    }

    /// Puts the line of each unused reason in `text`.
    pub(super) fn put_unused_lines(&self, text: &mut String) {
        for (_, key, _) in &self.unused {
            put_line(text, &self.unused_line(key));
        }
    }
}
