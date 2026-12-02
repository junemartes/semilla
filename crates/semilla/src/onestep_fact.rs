//! `semilla fact`: the facts, the tags, and the reasons that the agent adds to a stored step.

use semilla_core::text::put_line;
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};

use super::{FactOptions, missing_reasons, remaining_end};
use crate::app::{App, CheckResult, Session};

/// The state of one `semilla fact` command: the session before the command, the session with the
/// additions, and the counts of the additions.
struct FactAdd<'f> {
    facts: FactOptions<'f>,
    again: bool,
    /// The index of the stored step that gets the additions.
    index: usize,
    /// The session before the command. A rejected command saves it again.
    previous: Session,
    /// The session with the additions.
    session: Session,
    /// The options of the key and the text of each reason.
    splits: Vec<Vec<(String, String)>>,
    /// The reasons of the step before the command.
    base_reasons: BTreeMap<String, String>,
    /// The intent of the step.
    intent: String,
    count: usize,
    tag_count: usize,
    reason_count: usize,
    /// [R130-18] The line of each reason on Rust code: the step keeps no such text.
    removed_reasons: Vec<String>,
}

impl App {
    /// Adds facts of the agent to a stored step (design 54.4): `semilla fact`. The trees of
    /// the step do not change, so the stored result of the build check stays, and no build
    /// check runs. Only the check of the facts runs again. A false fact stores nothing.
    /// Returns the text, and true if the facts are stored.
    pub(crate) fn add_facts(&mut self, step: Option<usize>, facts: &FactOptions<'_>, again: bool) -> Result<(String, bool)> {
        let mut add = self.fact_add(step, *facts, again)?;
        add.merge();
        self.save_session(&add.session)?;
        let mut result = add.check(self)?;
        if !add.facts.reasons.is_empty()
            && let Some(text) = add.apply_reasons(self, &mut result)?
        {
            return Ok((text, false));
        }
        let report = result.report.steps.first().cloned().unwrap_or_default();
        add.finish(self, &report)
    }

    /// Checks the input of `semilla fact` against the session, and gives the state of the
    /// command with no addition.
    fn fact_add<'f>(&self, step: Option<usize>, facts: FactOptions<'f>, again: bool) -> Result<FactAdd<'f>> {
        let previous = self.load_session()?;
        if previous.open.is_some() || previous.replay.is_some() {
            bail!("a step of the old protocol or a replay is open; `semilla fact` adds facts to a stored step of `semilla step`");
        }
        if previous.tagged.is_some() {
            bail!("the change set is tagged and closed; a fact cannot go to a tagged step");
        }
        let last = previous
            .changeset
            .steps
            .len()
            .checked_sub(1)
            .context("no stored step; give the facts to the step: `semilla step \"<intent>\" --intent FILE --same '…'`")?;
        let index = step.unwrap_or(last);
        if index > last {
            bail!("no step {index}; the last stored step is step {last}");
        }
        let added = semilla_core::AgentFacts {
            same: facts.same.to_vec(),
            change: facts.change.to_vec(),
            intent: facts.intent.to_vec(),
            ..Default::default()
        };
        if added.is_empty() && facts.tags.is_empty() && facts.reasons.is_empty() && !again {
            bail!(
                "give one fact or more: `semilla fact --intent FILE` or `semilla fact --same 'rewrite FROM => TO'`; or give a tag: `semilla fact --tag 'PLACE=NAME'`; or give a reason: `semilla fact --reason 'KEY=TEXT'`"
            );
        }
        // R68.11-1: a reason for a spotlight of a stored step, as `semilla step --reason`.
        let splits = crate::aftertag::reason_splits(facts.reasons)?;
        if let Err(message) = semilla_verify::agent::check_form(&added) {
            bail!("{message}");
        }
        if let Some((tag, message)) = facts
            .tags
            .iter()
            .find_map(|tag| semilla_core::report::parse_tag(tag).err().map(|message| (tag, message)))
        {
            bail!("`--tag '{tag}'`: {message}");
        }
        let session = previous.clone();
        Ok(FactAdd {
            facts,
            again,
            index,
            previous,
            session,
            splits,
            base_reasons: BTreeMap::new(),
            intent: String::new(),
            count: 0,
            tag_count: 0,
            reason_count: 0,
            removed_reasons: Vec::new(),
        })
    }
}

impl FactAdd<'_> {
    /// Adds the facts, the intent files, the tags, and the reasons to the stored step of the
    /// session, and counts the new ones.
    fn merge(&mut self) {
        let facts = self.facts;
        let stored = &mut self.session.changeset.steps[self.index];
        // A fact that the step has is not a new fact.
        self.count = [(&mut stored.agent.same, facts.same), (&mut stored.agent.change, facts.change)]
            .into_iter()
            .map(|(list, texts)| texts.iter().filter(|text| push_new(list, text)).count())
            .sum();
        // Design 67: an intent file with the path of a stored file replaces it.
        self.count += facts
            .intent
            .iter()
            .filter(|file| match stored.agent.intent.iter_mut().find(|known| known.path == file.path) {
                Some(known) if known.text == file.text => false,
                Some(known) => {
                    *known = (*file).clone();
                    true
                }
                None => {
                    stored.agent.intent.push((*file).clone());
                    true
                }
            })
            .count();
        // Design 55.3: a tag is not a fact. It has its own list and its own count.
        self.tag_count = facts.tags.iter().filter(|tag| push_new(&mut stored.tags, tag)).count();
        self.base_reasons = stored.reasons.clone();
        // A new text for a key replaces the old text, as a new `semilla step --reason` does.
        stored.reasons.extend(self.splits.iter().flatten().cloned());
        self.intent = stored.intent.clone();
    }

    /// Checks the step with the saved session. An error saves the session from before the
    /// command again.
    fn check(&self, app: &mut App) -> Result<CheckResult> {
        match app.check(Some(self.index), false) {
            Ok(result) => Ok(result),
            Err(error) => {
                app.save_session(&self.previous)?;
                Err(error)
            }
        }
    }

    /// Keeps the key of each reason in the step, and checks the step again when the reasons
    /// change. Gives the text of the reject when a reason belongs to no fact.
    fn apply_reasons(&mut self, app: &mut App, result: &mut CheckResult) -> Result<Option<String>> {
        let report = result.report.steps.first().cloned().unwrap_or_default();
        match crate::aftertag::chosen_reasons(&report, &self.base_reasons, self.facts.reasons, &self.splits) {
            Ok(chosen) => {
                self.reason_count = chosen.count;
                self.removed_reasons = chosen.removed;
                // The step keeps only the key of each text. The check runs again with them.
                if chosen.reasons != self.session.changeset.steps[self.index].reasons {
                    self.session.changeset.steps[self.index].reasons = chosen.reasons;
                    app.save_session(&self.session)?;
                    *result = self.check(app)?;
                }
                Ok(None)
            }
            Err(unused) => {
                app.save_session(&self.previous)?;
                Ok(Some(self.unused_reasons_text(&unused, &report)))
            }
        }
    }

    /// The text of the reject of reasons that belong to no fact of the step.
    fn unused_reasons_text(&self, unused: &[String], report: &semilla_core::report::StepReport) -> String {
        let index = self.index;
        let mut text = String::new();
        put_line(
            &mut text,
            &format!("rejected: nothing is added to step {index} {}", semilla_core::text::quoted(&self.intent)),
        );
        for reason in unused {
            put_line(
                &mut text,
                &format!("  ✗ the reason `--reason '{reason}'` belongs to no fact of step {index}: its key is not the key of a spotlight"),
            );
        }
        let open: Vec<String> = missing_reasons(report);
        if !open.is_empty() {
            put_line(
                &mut text,
                &format!(
                    "the keys of the open spotlights: {}",
                    open.iter()
                        .map(|entry| format!("`{}`", entry.trim_end_matches("=<why>")))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        }
        text
    }

    /// Rejects or stores the additions after the check of `report`.
    fn finish(&self, app: &mut App, report: &semilla_core::report::StepReport) -> Result<(String, bool)> {
        let mut lines = semilla_verify::views::agent_lines(report, Some(semilla_core::report::GAP_LIMIT), &|_| Vec::new());
        // [R92.5-1] The line "not stated" of each entry (design 92).
        lines.extend(semilla_verify::views::not_stated_lines(report));
        // The head line, the notes, and the error of each tag. The facts of a tag show in
        // `semilla status --verbose`.
        lines.extend(semilla_verify::views::tag_lines(report, &|_| Vec::new()));
        if let Some(text) = self.rejection(app, report, &lines)? {
            return Ok((text, false));
        }
        Ok((self.store(app, report, &lines)?, true))
    }

    /// The text of the reject of the additions, or `None` when the check accepts them. A reject
    /// saves the session from before the command again.
    fn rejection(&self, app: &App, report: &semilla_core::report::StepReport, lines: &[String]) -> Result<Option<String>> {
        let index = self.index;
        let intent = semilla_core::text::quoted(&self.intent);
        if let Some(error) = report.tags.iter().filter(|tag| tag.form).find_map(|tag| tag.error.clone()) {
            app.save_session(&self.previous)?;
            bail!("{error}");
        }
        if report.tags.iter().any(|tag| tag.error.is_some()) {
            app.save_session(&self.previous)?;
            return Ok(Some(reject_text(
                &format!("rejected: no fact and no tag is added to step {index} {intent}"),
                &[],
                lines,
                "correct the positions of the tag, then run the command again.",
            )));
        }
        // Design 67: a false claim or an error of an intent file stores nothing.
        if report.intent_claims.iter().any(semilla_core::IntentClaim::blocks) {
            app.save_session(&self.previous)?;
            return Ok(Some(reject_text(
                &format!("rejected: nothing is added to step {index} {intent}"),
                &[],
                lines,
                "correct each false claim and each error of the intent file (or the code), then run the command again. `semilla intent check FILE` checks the references and the types.",
            )));
        }
        if report.agent_facts.iter().any(semilla_core::AgentFact::rejects) {
            app.save_session(&self.previous)?;
            let marks: Vec<String> = report
                .agent_facts
                .iter()
                .filter(|fact| fact.rejects())
                .map(|fact| format!("  ✗ {}", fact.false_line()))
                .collect();
            return Ok(Some(reject_text(
                &format!("rejected: no fact is added to step {index} {intent}"),
                &marks,
                lines,
                "correct each false fact, then run the command again. A missing fact is not a reject: the gap list names the items.",
            )));
        }
        Ok(None)
    }

    /// Stores the result of the session with the additions, and gives the text of the command.
    fn store(&self, app: &mut App, report: &semilla_core::report::StepReport, lines: &[String]) -> Result<String> {
        let index = self.index;
        let mut text = String::new();
        // The stored result of a step is for the old record: this process stores the result of
        // the new record (R77.3-3), else the background check makes it.
        if app.no_bodies || app.store_session_result(&self.session.changeset).is_err() {
            app.queue_session(&self.session.changeset)?;
        }
        put_line(&mut text, &self.stored_line());
        for line in &self.removed_reasons {
            put_line(&mut text, line);
        }
        for line in lines {
            put_line(&mut text, line);
        }
        if !report.intent_claims.is_empty() {
            let mut session = app.load_session()?;
            if let Some(step) = session.changeset.steps.get_mut(index) {
                step.agent.intent_reads = crate::app::intent_reads(report);
            }
            app.save_session(&session)?;
        }
        // R76.1-1: the record of the printed text of the step with its new facts, and the
        // command of the full text of the step.
        if let Some(step) = app.load_session()?.changeset.steps.get(index) {
            app.store_printed(step, report, &[]);
        }
        put_line(
            &mut text,
            &format!("For each fact of the step, run `{}`.", semilla_core::budget::step_text_command(index)),
        );
        // [R102.7-3] The last line: the size of the remaining diff (design 102).
        if let Some(line) = remaining_end(report) {
            put_line(&mut text, &line);
        }
        Ok(text)
    }

    /// The line `stored: …` with the counts of the additions.
    fn stored_line(&self) -> String {
        let new_tags = if self.facts.tags.is_empty() {
            String::new()
        } else {
            format!(" and {} new tag(s)", self.tag_count)
        };
        let new_reasons = if self.facts.reasons.is_empty() {
            String::new()
        } else {
            format!(", {} new reason(s)", self.reason_count)
        };
        let new_tags = if self.again {
            format!("{new_tags}; the claims of the intent files are checked again")
        } else {
            new_tags
        };
        format!(
            "stored: {} new fact(s) of the agent{new_reasons}{new_tags} in step {} {}; no build check runs again (the trees of the step are the same)",
            self.count,
            self.index,
            semilla_core::text::quoted(&self.intent)
        )
    }
}

/// Adds `text` to `list` when the list does not have it. Gives true when it adds it.
fn push_new(list: &mut Vec<String>, text: &str) -> bool {
    let new = !list.iter().any(|known| known == text);
    if new {
        list.push(text.to_string());
    }
    new
}

/// The text of a reject: the head line, the marks, the lines of the step, and the last line.
fn reject_text(head: &str, marks: &[String], lines: &[String], last: &str) -> String {
    let mut text = String::new();
    put_line(&mut text, head);
    for line in marks.iter().chain(lines) {
        put_line(&mut text, line);
    }
    put_line(&mut text, last);
    text
}
