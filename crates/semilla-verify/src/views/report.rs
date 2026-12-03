//! The text of one step of the text report.

use std::fmt::Write as _;

use semilla_core::report::TagGroup;
use semilla_core::{ClaimStatus, StepReport, text};

use super::{Block, REMAINING_LIMIT, agent_lines, body_list, fit_line, remaining_command, short_cause, tag_lines};

/// The writer of the lines of one step into the text report.
pub(super) struct StepWriter<'a> {
    pub(super) out: &'a mut String,
    step: &'a StepReport,
    /// True for each name of a long list and each full line (no cut).
    names: bool,
    /// R76.1-1: a cut line of the step names the command of the step.
    command: String,
}

impl<'a> StepWriter<'a> {
    pub(super) fn new(out: &'a mut String, step: &'a StepReport, names: bool) -> Self {
        let command = semilla_core::budget::step_text_command(step.step);
        StepWriter { out, step, names, command }
    }

    /// Each line of the report can hold text of the agent or of the repository: `put` shows
    /// each hidden character of a line as an escape, so no text starts a new line (5k, A2).
    /// Design 38.5: each line has at most `LINE_MAX` characters (`status --verbose`: each
    /// full line).
    pub(super) fn put(&mut self, line: &str) {
        text::put_line(self.out, &if self.names { line.to_string() } else { fit_line(line, &self.command) });
    }

    /// Puts a line with no cut.
    fn put_full(&mut self, line: &str) {
        text::put_line(self.out, line);
    }

    /// The lines of each claim of the step. `property` is true for a proof whose claim states
    /// its scope.
    pub(super) fn claims(&mut self, short_failures: bool, property: &impl Fn(&ClaimStatus) -> bool) {
        let step = self.step;
        for claim in &step.claims {
            let mark = match &claim.status {
                ClaimStatus::Verified { .. } => "✓",
                ClaimStatus::Pending { .. } => "…",
                ClaimStatus::NotChecked { .. } => "–",
                _ => "✗",
            };
            if short_failures && !claim.status.is_verified() {
                self.put(&format!("  {mark} {} {}", claim.claim, short_cause(&claim.status)));
                continue;
            }
            let detail = claim.status.text();
            let class = claim.category.map_or_default(|c| format!(" [{}]", c.name()));
            let effect = claim.effect.map_or_default(|e| format!(" effect hint: {e:?}").to_lowercase());
            let witness = claim.witness.as_ref().map_or_default(|w| format!(" (example: {w})"));
            self.put(&format!("  {mark} {} {detail}{}{class}{effect}{witness}", claim.claim, claim.mark()));
            if !claim.affected.is_empty() {
                let list = body_list(&claim.affected, self.names, &self.command);
                self.put(&format!("      changed bodies: {list}"));
            }
            // A property claim states its scope (what Semilla examined, and what it did not).
            let property = property(&claim.status);
            if let Some(scope) = claim.after.as_ref().filter(|_| property) {
                self.put(&format!("      scope: {scope}"));
            }
            if let Some(hint) = &claim.hint {
                self.put(&format!("      hint: {hint}"));
            }
        }
    }

    /// True if each fact shows in the group of its tag (design 55.3).
    fn tagged(&self) -> bool {
        !self.step.tags.is_empty()
    }

    /// [R90.5-1] True if the facts of the step are in the one list of the entries.
    fn sectioned(&self) -> bool {
        self.step.facts.iter().any(|fact| fact.section().is_some())
    }

    /// Design 54.5, the order of the result: the facts of the agent with the facts below
    /// them, the gap list, then the facts that Semilla filled in, in groups.
    /// Design 55.3: in a step with tags, each fact shows in the group of its tag. The fact
    /// of the agent names its facts.
    pub(super) fn agent(&mut self, facts: &[Block]) {
        let step = self.step;
        let tagged = self.tagged();
        // [R90.5-1] A fact of the agent is the source of its entries: the entries are in the one
        // list below, and the fact names them.
        let sectioned = self.sectioned();
        let below = |agent: usize| -> Vec<String> {
            if tagged {
                let ids = &step.agent_facts[agent].facts;
                return if ids.is_empty() {
                    Vec::new()
                } else {
                    vec![format!("      facts, in the groups of the tags below: {}", ids.join(", "))]
                };
            }
            if sectioned {
                let ids = &step.agent_facts[agent].facts;
                return if ids.is_empty() {
                    Vec::new()
                } else {
                    vec![format!("      entries, in the list below: {}", ids.join(", "))]
                };
            }
            facts
                .iter()
                .filter(|block| block.place == Ok(agent))
                .flat_map(|block| block.text.lines().map(|line| format!("  {line}")))
                .collect()
        };
        for line in agent_lines(step, if self.names { None } else { Some(semilla_core::report::GAP_LIMIT) }, &below) {
            // Design 54.7: a line with a fact text has no cut.
            self.put_full(&line);
        }
    }

    /// [R90.5-1] The one list of the entries (design 90): the real edits first, grouped by
    /// item. A record of an earlier version keeps the groups of today.
    pub(super) fn entry_groups(&mut self, facts: &[Block]) {
        let step = self.step;
        let tagged = self.tagged();
        let sectioned = self.sectioned();
        let groups = if sectioned {
            semilla_core::report::ENTRY_SECTIONS
        } else {
            semilla_core::report::FILLED_GROUPS
        };
        // [R98.4-1] The graph changes of a body with no entry are lines of the section "compiled
        // code that changes with no edit" (design 98).
        let no_entry: &[semilla_core::report::NoEntryGraph] = step.flow.as_ref().map_or(&[][..], |flow| flow.no_entry.as_slice());
        for (group, name) in groups.iter().enumerate().filter(|_| !tagged) {
            let blocks: Vec<&Block> = facts.iter().filter(|block| block.place == Err(group)).collect();
            let alone = sectioned && *name == semilla_core::report::NO_EDIT_SECTION && !no_entry.is_empty();
            if blocks.is_empty() && !alone {
                continue;
            }
            if !sectioned {
                self.put(&format!("  {name}, filled in by Semilla:"));
                for block in &blocks {
                    self.out.push_str(&block.text);
                }
                continue;
            }
            self.put(&format!("  {name}:"));
            let mut last = "";
            for block in blocks {
                if block.item != last {
                    self.put(&format!("  {}:", block.item));
                    last = &block.item;
                }
                self.out.push_str(&block.text);
            }
            if alone {
                for body in no_entry {
                    self.put(&format!("  {}", body.line()));
                    for line in &body.lines {
                        self.put(&format!("      control flow: {line}"));
                    }
                }
            }
        }
    }

    /// Design 55.3: the facts in the groups of the tags. Each fact line is the line of a
    /// step with no tag.
    pub(super) fn tags(&mut self, facts: &[Block]) {
        let of_tag = |tag: TagGroup| -> Vec<String> {
            facts
                .iter()
                .filter(|block| block.tag == tag)
                .flat_map(|block| block.text.lines().map(str::to_string))
                .collect()
        };
        for line in tag_lines(self.step, &of_tag) {
            self.put_full(&line);
        }
    }

    /// The lines of the checks of the step: the cover, the compiled differences, the remaining
    /// diff, the causes, the graphs, the expansions, the hunks, and the comments.
    pub(super) fn checks(&mut self) {
        let step = self.step;
        let names = self.names;
        // Design 55.4: the cover check of the step.
        // The list of the lines with no fact has no cut.
        for line in step.cover_lines() {
            self.put_full(&format!("  {line}"));
        }
        // [R106.22-1] The class of the cause of each compiled difference.
        for line in step
            .compiled
            .iter()
            .flat_map(|compiled| compiled.lines(!names, &semilla_core::budget::step_text_command(step.step)))
        {
            self.put_full(&format!("  {line}"));
        }
        // [R102.7-1] The remaining diff of the step (design 102): the full text has each hunk.
        for line in semilla_core::explain::remaining_lines(step, (!names).then_some(REMAINING_LIMIT), &remaining_command(step.step)) {
            self.put_full(&format!("  {line}"));
        }
        // Design 56.4: the cause of each line with no fact, in the full text only.
        if names {
            for line in step.cause_lines() {
                self.put_full(&format!("  {line}"));
            }
            // Design 59, B-e: the lines of the rule of the equal tokens.
            for line in step.equal_token_lines() {
                self.put_full(&format!("  {line}"));
            }
        }
        // Design 60, C2 and C3: the result of the graph of each body; `status --verbose` adds
        // the full diff.
        for line in step.flow_lines(names) {
            self.put(&format!("  {line}"));
        }
        // Design 63: the changed expansions of the macro calls.
        for line in step.expansion_section(names) {
            self.put(&format!("  {line}"));
        }
        // Design 55.1: the command that gives the hunks of the step.
        for line in step.hunk_lines(names) {
            self.put_full(&format!("  {line}"));
        }
        // Design 58.8: the count of the comments of the changed items that have no edit.
        if let Some(line) = step.comment_count_line() {
            self.put_full(&format!("  {line}"));
        }
    }

    /// [R138-2] The lines of a step with a tree intent file: its form, the command that gives
    /// the hunks, and the errors and the notes of the step.
    pub(super) fn tree_form(&mut self, form: &semilla_core::treeform::TreeForm, start: usize) {
        form.lines().iter().for_each(|line| self.put_full(&format!("  {line}")));
        for line in self.step.hunk_lines(self.names) {
            self.put_full(&format!("  {line}"));
        }
        self.ends(start);
    }

    /// The uncovered parts, the spotlights, the errors, and the notes of the step. `start` is
    /// the start of the text of the step in the report.
    pub(super) fn ends(&mut self, start: usize) {
        let step = self.step;
        for uncovered in &step.uncovered {
            let at = uncovered
                .at
                .as_ref()
                .map(std::string::ToString::to_string)
                .or_else(|| uncovered.file.clone())
                .unwrap_or_default();
            self.put(&format!("  ✗ uncovered  {at}"));
            self.put(&format!(
                "       {}: {}",
                format!("{:?}", uncovered.view).to_lowercase(),
                uncovered.description
            ));
            if let Some(hint) = &uncovered.hint {
                self.put(&format!("       hint: add {hint}"));
            }
        }
        for item in &step.spotlight {
            self.put(&format!("  ! spotlight: {item}"));
        }
        for error in &step.errors {
            // The output of a tool has more than one line: each next line gets an indent.
            let _ = writeln!(self.out, "  ✗ error: {}", text::block_indent(error, "      "));
        }
        for note in &step.notes {
            self.put(&format!("  note: {note}"));
        }
        if self.out[start..].contains(text::CHILD_MARK) {
            self.put(&format!("  note: {}", text::CHILD_NOTE));
        }
    }
}
