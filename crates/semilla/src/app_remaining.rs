//! The command `semilla remaining`: the remaining diff of a stored step.

use semilla_core::report::StepReport;
use semilla_core::text::put_line;

use anyhow::{Context, Result, bail};

use super::{App, false_line, remaining_json};
use crate::buildcode::BuildCode;

/// The report of a step that `semilla remaining` shows, and the intent files of the command.
struct RemainingView<'a> {
    report: StepReport,
    intent: &'a [semilla_core::IntentFile],
    /// [R105.6-1] The remaining count of the stored step before the file (its stored record).
    before: Option<usize>,
}

impl App {
    /// [R102.7-4] `semilla remaining [--step N] [--intent FILE] [--full] [--json]` (design 102):
    /// the remaining diff of a stored step, with no new build. With `--intent`, the step is
    /// checked again with the intent files (a file with the path of a stored file replaces it);
    /// nothing is stored. `--full` adds the one list: each entry with its source and its state.
    /// [R107.6-1] The output ends with the line of [`false_line`] when a statement of the given
    /// intent files is false; the flag is then true.
    pub(crate) fn remaining(&mut self, step: Option<usize>, intent: &[semilla_core::IntentFile], full: bool, json: bool) -> Result<(String, bool)> {
        let (report, before) = if intent.is_empty() {
            (self.remaining_stored(step)?, None)
        } else {
            self.remaining_with_intent(step, intent)?
        };
        let view = RemainingView { report, intent, before };
        if json {
            return view.json();
        }
        Ok(view.text(full))
    }

    /// The report of the named step: its stored record, or a new check with no build.
    fn remaining_stored(&mut self, step: Option<usize>) -> Result<StepReport> {
        let (one, _) = self.named_step(step, None)?;
        let named = one.steps[0].clone();
        // [R107.1-3] An option of the list checks the step again with its configurations.
        let printed = if crate::configs::override_list().is_some() {
            None
        } else {
            self.printed(&named)?
        };
        if let Some(printed) = printed {
            return Ok(printed.report);
        }
        let code = BuildCode {
            base: one.base_tree.clone(),
            ..Default::default()
        };
        let result = self.check_set_with(&one, false, &code)?;
        result.report.steps.into_iter().next().context("the check gives no step")
    }

    /// The report of a stored step, checked again with the intent files, and the remaining
    /// count of its stored record. The session is the same after the check.
    fn remaining_with_intent(&mut self, step: Option<usize>, intent: &[semilla_core::IntentFile]) -> Result<(StepReport, Option<usize>)> {
        let mut before = None;
        let previous = self.load_session()?;
        let last = previous
            .changeset
            .steps
            .len()
            .checked_sub(1)
            .context("no stored step: `semilla remaining --intent FILE` checks a stored step with a new intent file; run `semilla step` first")?;
        let index = step.unwrap_or(last);
        if index > last {
            bail!("no step {index}; the last stored step is step {last}");
        }
        if let Some(printed) = self.printed(&previous.changeset.steps[index])? {
            before = Some(semilla_core::explain::explain(&printed.report).count(semilla_core::explain::Group::Remaining));
        }
        let mut session = previous.clone();
        let stored = &mut session.changeset.steps[index];
        if let Some(file) = &stored.agent.tree_intent {
            bail!(
                "step {index} has the tree intent file `{}`; a step has one form of the intent file: `--intent` takes a typed intent file",
                file.path
            );
        }
        for file in intent {
            match stored.agent.intent.iter_mut().find(|known| known.path == file.path) {
                Some(known) => *known = file.clone(),
                None => stored.agent.intent.push(file.clone()),
            }
        }
        self.save_session(&session)?;
        let result = self.check(Some(index), false);
        self.save_session(&previous)?;
        let report = result?.report.steps.into_iter().next().context("the check gives no step")?;
        Ok((report, before))
    }
}

impl RemainingView<'_> {
    /// The JSON form of the remaining diff, and true when a statement of the files is false.
    fn json(&self) -> Result<(String, bool)> {
        let report = &self.report;
        let mut value = remaining_json(report);
        // [R107.6-1] The places of the false statements of the file (the exit code is 1).
        let wrong: Vec<String> = report
            .method_calls
            .iter()
            .filter(|statement| statement.rejects() && self.intent.iter().any(|file| file.path == statement.file))
            .map(|statement| format!("{}:{}", statement.file, statement.line))
            .collect();
        value["false_statements"] = serde_json::json!(wrong);
        Ok((format!("{}\n", serde_json::to_string_pretty(&value)?), !wrong.is_empty()))
    }

    /// The text form of the remaining diff, and true when a statement of the files is false.
    fn text(&self, full: bool) -> (String, bool) {
        let report = &self.report;
        let mut text = String::new();
        // [R138-3] A step with a tree intent file: an accepted file states each changed line.
        if let Some(form) = &report.tree {
            put_line(
                &mut text,
                &format!("step {}: tree intent file `{}`: {}", report.step, form.path, form.result),
            );
            if full {
                form.frame
                    .lines()
                    .filter(|line| !line.is_empty())
                    .for_each(|line| put_line(&mut text, &format!("  {line}")));
            }
            put_line(&mut text, &form.remaining_line());
            return (text, false);
        }
        let explained = semilla_core::explain::explain(report);
        let nodes = report
            .ast
            .as_ref()
            .map_or_default(|map| format!("; {}", semilla_core::report::map_node_line(map, &report.facts, report.flow.as_ref())));
        put_line(
            &mut text,
            &format!(
                "step {}: {}{nodes}",
                report.step,
                semilla_core::explain::coverage_line(report, &explained)
            ),
        );
        for line in semilla_core::explain::sentence_lines(report, &explained) {
            put_line(&mut text, &format!("  {line}"));
        }
        if full {
            self.put_one_list(&mut text);
        }
        for line in semilla_core::explain::remaining_lines(report, None, "") {
            put_line(&mut text, &line);
        }
        // [R105.6-1] The block "what it proves" of each statement, then the counts.
        let proves = semilla_core::explain::proves_lines(report, self.before);
        if !proves.is_empty() {
            for line in &proves {
                put_line(&mut text, line);
            }
            put_line(
                &mut text,
                &format!("step {}: {}", report.step, semilla_core::explain::coverage_line(report, &explained)),
            );
        }
        put_line(&mut text, &semilla_core::explain::remaining_line(report, &explained));
        // [R107.6-1] A false statement of the file: the last line says so (exit code 1).
        let wrong = false_line(report, self.intent);
        if let Some(line) = &wrong {
            put_line(&mut text, line);
        }
        (text, wrong.is_some())
    }

    /// The one list of `--full`: each entry, its source, and its state.
    fn put_one_list(&self, text: &mut String) {
        put_line(text, "the one list (each entry, its source, and its state):");
        // [R106.21-2] A later entry of a statement names the entry with the full check.
        let order = self.report.output_order();
        let checks = semilla_core::report::Fact::same_checks(order.iter().copied());
        for fact in order {
            let head = fact.entry_head_in(&checks).unwrap_or_default();
            let state = fact.state.as_ref().map_or_default(semilla_core::explain::EntryState::line);
            put_line(text, &format!("  {} {head}: {state}", fact.id));
        }
    }
}
