//! The parts of `semilla fact --commit REV`: the check of the input, the merge of the input into
//! the stored step, the texts of a reject, and the text of a stored note.

use anyhow::{Context, Result, bail};
use semilla_core::report::StepReport;
use semilla_core::text::put_line;
use semilla_core::{ChangeSet, Report, Step};

use super::with_commit_command;
use crate::app::{App, OpenItems};

/// The step of a commit note that the command changes.
pub(super) struct CommitPlace<'a> {
    /// The short hash of the commit, for the texts and the commands.
    pub(super) short: &'a str,
    /// The index of the step in the note.
    pub(super) index: usize,
}

/// The input of the agent for one step: facts, tags, and the key options of each reason.
pub(super) struct StepInput<'a> {
    pub(super) same: &'a [String],
    pub(super) change: &'a [String],
    pub(super) tags: &'a [String],
    pub(super) splits: &'a [Vec<(String, String)>],
}

impl<'a> CommitPlace<'a> {
    /// The place of the step `step` (the last step if `None`) in the note `set`.
    pub(super) fn of(set: &ChangeSet, step: Option<usize>, short: &'a str) -> Result<Self> {
        let last = set
            .steps
            .len()
            .checked_sub(1)
            .with_context(|| format!("the note of commit {short} has no step"))?;
        let index = step.unwrap_or(last);
        if index > last {
            bail!("no step {index} in the note of commit {short}; the last step is step {last}");
        }
        Ok(Self { short, index })
    }

    /// Fails if the input has no item, or if a fact or a tag has a bad form.
    pub(super) fn check_input(&self, added: &semilla_core::AgentFacts, tags: &[String], reasons: &[String]) -> Result<()> {
        let short = self.short;
        if added.is_empty() && tags.is_empty() && reasons.is_empty() {
            bail!(
                "give a reason, a fact, or a tag: `semilla fact --commit {short} --reason 'KEY=TEXT'`, `--same '…'`, `--change 'ITEM=TEXT'`, or `--tag 'PLACE=NAME'`"
            );
        }
        if let Err(message) = semilla_verify::agent::check_form(added) {
            bail!("{message}");
        }
        for tag in tags {
            if let Err(message) = semilla_core::report::parse_tag(tag) {
                bail!("`--tag '{tag}'`: {message}");
            }
        }
        Ok(())
    }

    /// The text of a reject for reasons that belong to no fact of the step.
    pub(super) fn unused_reasons_text(&self, unused: &[String], report: &StepReport) -> String {
        let mut text = String::new();
        put_line(&mut text, &format!("rejected: nothing is added to the note of commit {}", self.short));
        for reason in unused {
            put_line(
                &mut text,
                &format!(
                    "  ✗ the reason `--reason '{reason}'` belongs to no fact of step {}: its key is not the key of a spotlight",
                    self.index
                ),
            );
        }
        let open: Vec<String> = crate::onestep::missing_reasons(report);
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

    /// The text of a reject if a fact of the agent is false or a tag has an error, else `None`.
    pub(super) fn false_facts_text(&self, report: &StepReport, lines: &[String]) -> Option<String> {
        let false_facts: Vec<&semilla_core::AgentFact> = report.agent_facts.iter().filter(|fact| fact.rejects()).collect();
        if false_facts.is_empty() && !report.tags.iter().any(|tag| tag.error.is_some()) {
            return None;
        }
        let mut text = String::new();
        put_line(&mut text, &format!("rejected: nothing is added to the note of commit {}", self.short));
        for fact in false_facts {
            put_line(
                &mut text,
                &format!(
                    "  ✗ fact {} of the agent is false: `--{} '{}'`",
                    fact.id,
                    fact.kind,
                    fact.options.join("', '")
                ),
            );
        }
        for line in lines {
            put_line(&mut text, line);
        }
        put_line(
            &mut text,
            "correct each false fact and each tag, then run the command again. A missing fact is not a reject: the gap list names the items.",
        );
        Some(text)
    }

    /// The head line of a stored note and the lines of the step, with the commit in each
    /// command.
    pub(super) fn stored_text(&self, counts: [usize; 3], intent: &str, lines: &[String]) -> String {
        let (short, index) = (self.short, self.index);
        let mut text = String::new();
        put_line(
            &mut text,
            &format!(
                "stored: {} new fact(s) of the agent, {} new tag(s), and {} new reason(s) in step {index} {} of the note of commit {short}; no build check runs again (the trees of the step are the same)",
                counts[0],
                counts[1],
                counts[2],
                semilla_core::text::quoted(intent)
            ),
        );
        for line in lines {
            put_line(&mut text, &with_commit_command(line, short, index));
        }
        text
    }

    /// The line of the open items after the commit, and the command for the missing reasons.
    pub(super) fn put_after_commit(&self, text: &mut String, full: &Report, set: &ChangeSet, report: &StepReport) {
        let open = OpenItems::of(full, set).texts();
        put_line(
            text,
            &format!(
                "{}: {}",
                semilla_core::report::AFTER_COMMIT,
                if open.is_empty() {
                    "no open item".to_string()
                } else {
                    open.join(" · ")
                }
            ),
        );
        let missing = crate::onestep::missing_reasons(report);
        if !missing.is_empty() {
            let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
            put_line(
                text,
                &format!(
                    "to give the other reasons, run: semilla fact --commit {} {}",
                    self.short,
                    missing
                        .iter()
                        .map(|reason| format!("--reason {}", quote(reason)))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            );
        }
    }
}

impl StepInput<'_> {
    /// Adds the new facts, tags, and reasons to `stored`. `counts` gets the count of the new
    /// facts and tags. Returns the reasons of the step before the merge.
    pub(super) fn merge_into(&self, stored: &mut Step, counts: &mut [usize; 3]) -> std::collections::BTreeMap<String, String> {
        for (list, texts) in [(&mut stored.agent.same, self.same), (&mut stored.agent.change, self.change)] {
            for text in texts {
                if !list.contains(text) {
                    list.push(text.clone());
                    counts[0] += 1;
                }
            }
        }
        for tag in self.tags {
            if !stored.tags.contains(tag) {
                stored.tags.push(tag.clone());
                counts[1] += 1;
            }
        }
        let base_reasons = stored.reasons.clone();
        for options in self.splits {
            for (key, reason) in options {
                stored.reasons.entry(key.clone()).or_insert_with(|| reason.clone());
            }
        }
        base_reasons
    }
}

/// The lines of the agent facts, the "not stated" lines, and the tag lines of a step.
pub(super) fn agent_lines(report: &StepReport) -> Vec<String> {
    let mut lines = semilla_verify::views::agent_lines(report, Some(semilla_core::report::GAP_LIMIT), &|_| Vec::new());
    // [R92.5-1] The line "not stated" of each entry (design 92).
    lines.extend(semilla_verify::views::not_stated_lines(report));
    lines.extend(semilla_verify::views::tag_lines(report, &|_| Vec::new()));
    lines
}

impl App {
    /// Stores the report of the compiled check for the new note of `commit`, and returns the
    /// report with the marks of the tag after the commit.
    pub(super) fn store_commit_report(&self, report: &Report, set: &ChangeSet, commit: &str, compiled: bool) -> Report {
        let mut full = report.clone();
        if set.after_commit.is_some() {
            crate::app::mark_after_commit(&mut full, set);
        }
        if compiled && full.phase == "full" {
            let hash = crate::background::changeset_hash(set);
            let full_text = format!("{}{}", semilla_verify::views::text_report(&full.steps), crate::app::summary_line(&full));
            let stored = crate::background::StoredReport {
                key: commit.to_string(),
                tree: set.head_tree.clone(),
                hash,
                tools: self.tools_key(),
                report: full.clone(),
                text: full_text,
            };
            let _ = crate::background::store(self, &stored);
        }
        full
    }
}
