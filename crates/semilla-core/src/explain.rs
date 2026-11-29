//! [R102.2-1] One definition of "explained" for each changed line of a step (design 102).
//!
//! The statements of the agent and the entries that Semilla derives are one list (R102.1-1).
//! Each entry has one state ([`State`]). The function [`explain`] decides, for each changed
//! line of the line diff of the step, if it is explained and by which entry or statement. Each
//! count, each list, the remaining diff, the JSON, the MCP tools, and the review read it.
//!
//! A line is explained when it is in:
//! - an entry that Semilla derives (R102.3-1);
//! - a site of a statement whose form holds;
//! - an entry that follows another entry (R102.5-1);
//! - the scope of a sentence of the agent (R102.6-1): the state "stated, not checked".
//!
//! Each changed line is in exactly one group: derived (with the lines that follow), form,
//! sentence, or remaining (R102.8-1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::report::{Fact, Position, StepReport};

/// [R102.1-1] The state of one entry of the one list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// [R102.3-1] Semilla derives the entry alone.
    #[default]
    Derived,
    /// [R102.5-1] The entry is only the consequence of another entry.
    Follows,
    /// A statement of the agent states the entry, and its form holds.
    Form,
    /// [R102.4-1] Semilla does not explain the entry alone: its lines are in the remaining diff
    /// unless a sentence explains them.
    Remaining,
    /// [R106.4-1] Semilla derives the entry, and it is no guarantee (a pair by similarity, an added
    /// or a removed item, an edit inside a body, a spotlight): a proposal that the agent
    /// confirms with a statement (design 106). Its lines are not explained.
    Proposed,
    /// [R106.21-3] A statement that pass A places states the entry, and no compiled code is
    /// compared (a step of `--fast`): the entry waits for the compiled check. Its lines are
    /// stated, and they are not explained.
    Pending,
}

/// [R106.4-3] The source of a spotlight with a reason. Semilla does not check a reason, so its
/// lines count as "sentence only", not as a form that holds.
pub const REASON_SOURCE: &str = "the reason of the agent";

impl State {
    /// The word of the state in an output.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            State::Derived => "guaranteed by Semilla",
            State::Proposed => "proposed by Semilla",
            State::Follows => "follows",
            State::Form => "stated: the form holds",
            State::Remaining => "remaining",
            State::Pending => "stated: waits for the compiled check",
        }
    }
}

/// [R102.1-1] The state of an entry, its source, and what Semilla found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryState {
    pub state: State,
    /// The source: `Semilla`, a statement (`a1`, `i2`), or the entry that it follows (`f3`).
    pub by: String,
    /// What Semilla found: the rule of R102.3-1, or the cause of R102.4-1.
    pub why: String,
    /// [R102.5-1] The lines of the entry that follow another part of the entry (the calls of a
    /// changed signature). Each other line has the state of the entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follows: Vec<Position>,
    /// [R102.7-2] The statements that explain the entry, each one checked (a tie: one for each
    /// candidate, with the candidate first: `CANDIDATE: STATEMENT`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
    /// [R102.7-1] The nearest statement of the step and the cause of its miss.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nearest: String,
    /// [R102.6-1] The sentence that explains each changed line of a remaining entry: the entry is
    /// "stated, not checked".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sentence: String,
    /// [R106.2-3] The statement that names the item of the entry and is false: it covers no
    /// place, so the entry is a part of the rest that Semilla works on (design 106).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub false_statement: String,
    /// [R106.4-2] The pairing that Semilla chose for a proposal (empty: no pairing).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chosen: String,
    /// [R106.5-1] The statement that confirms a proposal, in the form of the intent file, with
    /// an empty reason.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub statement: String,
}

impl EntryState {
    /// The line below an entry: the state, the source, and what Semilla found.
    #[must_use]
    pub fn line(&self) -> String {
        let line = self.state_line();
        match self.state {
            // [R106.2-3] A false statement covers no place: the entry is what Semilla gives alone.
            State::Derived | State::Follows | State::Proposed if !self.false_statement.is_empty() => format!(
                "{line}; the statement {} that names it is false: its places are a part of the rest (R106.2-3)",
                self.false_statement
            ),
            _ => line,
        }
    }

    fn state_line(&self) -> String {
        match self.state {
            // [R106.5-1] A proposal that a statement on its scope confirms.
            State::Proposed if !self.sentence.is_empty() => format!(
                "stated by {}, not checked (a sentence on a scope); confirms the proposal of Semilla: {}",
                self.sentence, self.why
            ),
            State::Remaining if !self.sentence.is_empty() => format!(
                "stated by {}, not checked (a sentence on a scope); Semilla alone: {}",
                self.sentence, self.why
            ),
            State::Remaining => format!("remaining: {}", self.why),
            State::Follows => format!("follows {}: {}", self.by, self.why),
            // [R106.4-3] Semilla does not check the reason of a spotlight.
            State::Form if self.by == REASON_SOURCE => format!("stated by {}: Semilla does not check it ({})", self.by, self.why),
            State::Form => format!("stated by {}: the form holds ({})", self.by, self.why),
            State::Pending => format!("stated by {}: waits for the compiled check ({})", self.by, self.why),
            State::Derived if self.follows.is_empty() => format!("guaranteed by Semilla: {}", self.why),
            State::Derived => format!(
                "guaranteed by Semilla: {}; {} line(s) follow it: {}",
                self.why,
                self.follows.iter().map(Position::lines).sum::<usize>(),
                Position::list(&self.follows)
            ),
            State::Proposed => {
                let chosen = if self.chosen.is_empty() {
                    String::new()
                } else {
                    format!("; pair chosen by Semilla: {}", self.chosen)
                };
                let follows = if self.follows.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; {} line(s) follow it: {}",
                        self.follows.iter().map(Position::lines).sum::<usize>(),
                        Position::list(&self.follows)
                    )
                };
                // [R106.5-1] The statement that confirms it, with an empty reason.
                let confirm = if self.statement.is_empty() {
                    String::new()
                } else {
                    format!("; to confirm it: `{}`", self.statement)
                };
                format!("proposed by Semilla, not confirmed by the agent: {}{chosen}{follows}{confirm}", self.why)
            }
        }
    }
}

/// [R102.6-1] A sentence of the agent on a scope: `#[change(SCOPE, reason = "…")]` with no body,
/// or a `--change 'SCOPE=TEXT'` option. Semilla never checks a sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sentence {
    /// The statement: `a2` (a fact of the agent) or `i3` (a claim of an intent file).
    pub id: String,
    /// The scope as the agent wrote it.
    pub scope: String,
    /// The sentence.
    pub text: String,
    /// The lines of the scope in the two trees.
    pub lines: Vec<Position>,
}

impl Sentence {
    /// The count of the lines of the scope: the narrowest sentence wins (R102.6-1).
    pub fn width(&self) -> usize {
        self.lines.iter().map(Position::lines).sum()
    }

    fn holds(&self, line: &Position) -> bool {
        self.lines.iter().any(|range| range.contains(line))
    }
}

/// [R102.8-1] The group of one changed line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// [R106.4-1] A guarantee of Semilla (compared and equal code, syntax only, a line that
    /// follows), or a line that follows another entry.
    Derived,
    /// A site of a statement whose form holds.
    Form,
    /// Only a sentence explains the line: "stated, not checked".
    Sentence,
    /// [R106.4-1] A proposal of Semilla that the agent did not confirm: not explained.
    Proposed,
    /// [R106.21-3] A site of a statement that waits for the compiled check: stated, not
    /// explained.
    Pending,
    /// Nothing explains the line, and Semilla has no proposal for it.
    Remaining,
}

/// One changed line and what explains it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub file: String,
    /// True for a line of the old tree.
    pub old: bool,
    pub line: usize,
    pub group: Group,
    /// The entry (`f3`) or the statement (`a1`, `i2`) that explains the line. A remaining line:
    /// the entry that does not explain it (empty: no entry has the line).
    pub by: String,
    /// True for a line that follows another entry (R102.5-1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follows: bool,
}

impl Line {
    fn position(&self) -> Position {
        Position {
            file: self.file.clone(),
            old: self.old,
            start: self.line,
            end: self.line,
        }
    }
}

/// [R102.2-1] The result of [`explain`]: each changed line with its group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Explained {
    pub lines: Vec<Line>,
}

impl Explained {
    /// The count of the lines of one group.
    #[must_use]
    pub fn count(&self, group: Group) -> usize {
        self.lines.iter().filter(|line| line.group == group).count()
    }

    /// The count of the lines that follow another entry (a part of the group "derived").
    #[must_use]
    pub fn follows(&self) -> usize {
        self.lines.iter().filter(|line| line.follows).count()
    }

    /// The lines of one group, as normal positions.
    pub fn positions(&self, group: Group) -> Vec<Position> {
        Position::normal(self.lines.iter().filter(|line| line.group == group).map(Line::position).collect())
    }

    /// The count of the lines that a statement (or an entry) explains.
    #[must_use]
    pub fn by(&self, id: &str) -> usize {
        self.lines
            .iter()
            .filter(|line| line.by == id && !matches!(line.group, Group::Remaining | Group::Pending))
            .count()
    }

    /// The distinct sources of the lines of one group, in the order of the lines.
    #[must_use]
    pub fn sources(&self, group: Group) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for line in self.lines.iter().filter(|line| line.group == group && !line.by.is_empty()) {
            if !out.contains(&line.by) {
                out.push(line.by.clone());
            }
        }
        out
    }
}

/// The changed lines of a step, one position for each line: the lines of the hunks of the line
/// diff command (design 55.8), the coordinates of the positions of the facts.
#[must_use]
pub fn changed_lines(step: &StepReport) -> Vec<Position> {
    let ranges: Vec<Position> = step
        .hunks
        .iter()
        .flat_map(|hunk| {
            [true, false].into_iter().filter_map(move |old| {
                let (start, count) = hunk.side(old);
                (count > 0).then(|| Position {
                    file: hunk.file.clone(),
                    old,
                    start,
                    end: start + count - 1,
                })
            })
        })
        .collect();
    let mut out: Vec<Position> = Position::normal(ranges)
        .into_iter()
        .flat_map(|range| {
            (range.start..=range.end).map(move |line| Position {
                file: range.file.clone(),
                old: range.old,
                start: line,
                end: line,
            })
        })
        .collect();
    out.dedup();
    out
}

/// True if a fact has the line in its positions.
fn has_line(fact: &Fact, line: &Position) -> bool {
    fact.positions.iter().any(|position| position.contains(line))
}

/// [R102.2-1] The one definition of "explained" (design 102). For each changed line: the
/// entries that hold it; the line is explained when each such entry is explained (derived,
/// follows, form). Else the narrowest sentence whose scope has the line explains it ("stated,
/// not checked"). Else the line is remaining. A line that no entry holds is remaining too: no
/// changed line goes away from the two parts (the soundness rule of design 102).
#[must_use]
pub fn explain(step: &StepReport) -> Explained {
    let changed = changed_lines(step);
    // The entries of each file, so that a large step does not compare each line with each fact.
    let mut by_file: BTreeMap<&str, Vec<&Fact>> = BTreeMap::new();
    for fact in &step.facts {
        let mut files: Vec<&str> = fact.positions.iter().map(|position| position.file.as_str()).collect();
        files.dedup();
        for file in files {
            by_file.entry(file).or_default().push(fact);
        }
    }
    let mut lines = Vec::with_capacity(changed.len());
    for position in changed {
        let holders: Vec<&Fact> = by_file
            .get(position.file.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|fact| has_line(fact, &position))
            .collect();
        // The state of each holder for this line.
        let mut best: Option<(Group, String, bool)> = None;
        let mut open: Option<String> = None;
        let mut proposed: Option<String> = None;
        for fact in &holders {
            let state = fact.state.clone().unwrap_or_default();
            let follows = state.follows.iter().any(|range| range.contains(&position));
            let (group, by, follow) = match state.state {
                // [R106.4-1] A line of a proposal (also a line that follows it) is not explained.
                State::Proposed => {
                    proposed.get_or_insert_with(|| fact.id.clone());
                    continue;
                }
                _ if follows => (Group::Derived, fact.id.clone(), true),
                State::Remaining => {
                    open.get_or_insert_with(|| fact.id.clone());
                    continue;
                }
                State::Form if state.by == REASON_SOURCE => (Group::Sentence, state.by.clone(), false),
                State::Form => (Group::Form, if state.by.is_empty() { fact.id.clone() } else { state.by.clone() }, false),
                State::Pending => (
                    Group::Pending,
                    if state.by.is_empty() { fact.id.clone() } else { state.by.clone() },
                    false,
                ),
                State::Follows => (Group::Derived, fact.id.clone(), true),
                State::Derived => (Group::Derived, fact.id.clone(), false),
            };
            // A statement wins over a derived entry: the line counts as stated.
            let statement = |group: Group| matches!(group, Group::Form | Group::Pending);
            if best.as_ref().is_none_or(|(known, ..)| statement(group) && !statement(*known)) {
                best = Some((group, by, follow));
            }
        }
        // [R106.4-1] A statement wins over a proposal of the same line.
        let stated = best.as_ref().is_some_and(|(group, ..)| matches!(group, Group::Form | Group::Pending));
        let found = match (open, best) {
            (None, Some((group, by, follows))) if proposed.is_none() || stated => Line {
                file: position.file.clone(),
                old: position.old,
                line: position.start,
                group,
                by,
                follows,
            },
            (open, _) => {
                // [R102.6-1] The narrowest sentence explains a line that nothing else explains.
                let sentence = step
                    .sentences
                    .iter()
                    .filter(|sentence| sentence.holds(&position))
                    .min_by_key(|sentence| (sentence.width(), sentence.id.clone()));
                match sentence {
                    Some(sentence) => Line {
                        file: position.file.clone(),
                        old: position.old,
                        line: position.start,
                        group: Group::Sentence,
                        by: sentence.id.clone(),
                        follows: false,
                    },
                    // A proposal only: the group "proposed"; a line of no entry or of an entry with
                    // no proposal: the group "no proposal".
                    None => match (open, proposed) {
                        (None, Some(by)) => Line {
                            file: position.file.clone(),
                            old: position.old,
                            line: position.start,
                            group: Group::Proposed,
                            by,
                            follows: false,
                        },
                        (open, _) => Line {
                            file: position.file.clone(),
                            old: position.old,
                            line: position.start,
                            group: Group::Remaining,
                            by: open.unwrap_or_default(),
                            follows: false,
                        },
                    },
                }
            }
        };
        lines.push(found);
    }
    Explained { lines }
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// [R106.6-1] The count line of a step (design 106, F6): `changed lines: T; stated: S (form: F,
/// sentence only: Q; N statements); for Semilla: R; guaranteed by Semilla: G (E entries, J follow
/// other entries); proposed by Semilla: P (K statements); no proposal: U (H hunks)`. Each changed
/// line is in exactly one group: T = S + R, S = F + Q (+ the pending lines of R106.21-3), R = G + P + U.
#[must_use]
pub fn coverage_line(step: &StepReport, explained: &Explained) -> String {
    let total = explained.lines.len();
    let derived = explained.count(Group::Derived);
    let form = explained.count(Group::Form);
    let sentence = explained.count(Group::Sentence);
    let proposed = explained.count(Group::Proposed);
    let remaining = explained.count(Group::Remaining);
    // [R106.21-3] The lines of a statement that waits for the compiled check are stated, and
    // they are not a form that holds: the part `pending: P` shows them (only when P > 0).
    let pending = explained.count(Group::Pending);
    let entries = explained.sources(Group::Derived).len();
    let mut statements = explained.sources(Group::Form);
    for id in explained.sources(Group::Sentence).into_iter().chain(explained.sources(Group::Pending)) {
        if !statements.contains(&id) {
            statements.push(id);
        }
    }
    // [R107.3-2] With the statements of an intent file, the count is each statement of the file
    // (not the intent) and each other source that explains a line; a statement that explains no
    // line is in the count, and the line says how many explain no line.
    let listed: Vec<&crate::report::MethodStatement> = step.method_calls.iter().filter(|statement| statement.result != "shown").collect();
    let (count, silent) = if listed.is_empty() {
        (statements.len(), 0)
    } else {
        let others = statements
            .iter()
            .filter(|id| !listed.iter().any(|statement| statement.id == **id))
            .count();
        let silent = listed
            .iter()
            .filter(|statement| statement.id.is_empty() || !statements.contains(&statement.id))
            .count();
        (listed.len() + others, silent)
    };
    let silent = if silent == 0 {
        String::new()
    } else {
        format!(", {silent} explain no line")
    };
    let pending = if pending == 0 { String::new() } else { format!(", pending: {pending}") };
    let follows = explained.follows();
    let follows = if follows == 0 {
        String::new()
    } else {
        format!(", {follows} follow other entries")
    };
    format!(
        "changed lines: {total}; stated: {} (form: {form}, sentence only: {sentence}{pending}; {}{silent}); for Semilla: {}; guaranteed by Semilla: {derived} ({}{follows}); proposed by Semilla: {proposed} ({}); no proposal: {remaining} ({})",
        form + sentence + explained.count(Group::Pending),
        plural(count, "statement"),
        after_intent(explained),
        plural(entries, "entry").replace("entrys", "entries"),
        plural(proposal_count(explained), "statement"),
        plural(step.remaining.len(), "hunk"),
    )
}

/// [R106.5-1] The count of the proposals of a step: each entry with a proposed line is one
/// statement that the agent confirms.
#[must_use]
pub fn proposal_count(explained: &Explained) -> usize {
    explained.sources(Group::Proposed).len()
}

/// [R106.1-2] The count of the changed lines that no statement explains: the rest after phase 1
/// of a step (design 106). Semilla works on these lines only (`for Semilla: R` of the count line).
#[must_use]
pub fn after_intent(explained: &Explained) -> usize {
    explained.lines.len() - explained.count(Group::Form) - explained.count(Group::Sentence) - explained.count(Group::Pending)
}

/// [R106.6-1] The last line of `semilla step` and `semilla fact`: `remaining diff: H hunk(s), U of
/// T changed line(s) with no proposal; P proposed by Semilla (K statements)`.
#[must_use]
pub fn remaining_line(step: &StepReport, explained: &Explained) -> String {
    format!(
        "remaining diff: {} hunk(s), {} of {} changed line(s) with no proposal; {} proposed by Semilla ({}){}",
        step.remaining.len(),
        explained.count(Group::Remaining),
        explained.lines.len(),
        explained.count(Group::Proposed),
        plural(proposal_count(explained), "statement"),
        incomplete_tail(step.mismatch_count())
    )
}

/// [R106.23-1] The end of the last line of a step with a mismatch of the map check: the map is
/// not complete. The step is not rejected.
#[must_use]
pub fn incomplete_tail(mismatches: usize) -> String {
    if mismatches == 0 {
        String::new()
    } else {
        format!("; the map is not complete: {mismatches} mismatch(es) of the map check")
    }
}

/// [R102.7-1] One hunk of the remaining diff: a normal unified diff hunk with context, its
/// cause, the nearest statement, and the statements that explain it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemainingHunk {
    pub file: String,
    /// The item of the hunk (empty: no item).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item: String,
    /// The header: `@@ -A,B +C,D @@`. The old side counts the lines of the old tree after the
    /// explained edits.
    pub header: String,
    /// The lines with their mark: ` ` (context), `-` (old), `+` (new).
    pub lines: Vec<String>,
    /// The count of the remaining changed lines of the hunk.
    pub changed: usize,
    /// The entries whose lines the hunk has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<String>,
    /// [R102.4-1] The cause of each entry (or "no entry").
    pub cause: String,
    /// [R102.7-1] The nearest statement and the cause of its miss.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nearest: String,
    /// [R102.7-2] The statements that explain the hunk (a tie: one for each candidate).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
}

impl RemainingHunk {
    /// The lines of the hunk in an output: the head, the diff lines, the cause, the nearest
    /// statement, and the hints.
    #[must_use]
    pub fn text(&self) -> Vec<String> {
        let mut out = vec![
            format!(
                "{} {}",
                self.header,
                if self.item.is_empty() {
                    String::new()
                } else {
                    format!("`{}`", self.item)
                }
            )
            .trim_end()
            .to_string(),
        ];
        out.extend(self.lines.iter().cloned());
        let entries = if self.entries.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.entries.join(", "))
        };
        out.push(format!("  cause{entries}: {}", self.cause));
        if !self.nearest.is_empty() {
            out.push(format!("  nearest statement: {}", self.nearest));
        }
        for hint in &self.hints {
            out.push(format!("  to explain it: {hint}"));
        }
        out
    }
}

/// [R102.7-1] The lines of the remaining diff by file and by item, with at most `limit` diff
/// lines (the cut names the command of the full diff).
#[must_use]
pub fn remaining_lines(step: &StepReport, limit: Option<usize>, command: &str) -> Vec<String> {
    // [R106.23-1] Each mismatch of the map check shows first in the review, with its cause.
    let mut out = step.compiled.as_ref().map_or_default(crate::causes::CompiledCauses::mismatch_lines);
    if step.remaining.is_empty() {
        return out;
    }
    out.push("remaining diff (nothing explains these lines; each hunk has its cause and a statement that explains it):".to_string());
    let mut shown = 0;
    let mut file = "";
    for (at, hunk) in step.remaining.iter().enumerate() {
        if limit.is_some_and(|limit| shown >= limit) {
            let rest: usize = step.remaining[at..].iter().map(|hunk| hunk.changed).sum();
            out.push(format!(
                "… {} more hunk(s) with {rest} changed line(s) ({command})",
                step.remaining.len() - at
            ));
            break;
        }
        if hunk.file != file {
            file = &hunk.file;
            out.push(format!("--- a/{file}"));
            out.push(format!("+++ b/{file}"));
        }
        let text = hunk.text();
        shown += text.len();
        out.extend(text);
    }
    out
}

/// [R102.6-2] The line of each sentence: the count of the lines that only it explains, and a
/// note for a sentence that explains no line.
#[must_use]
pub fn sentence_lines(step: &StepReport, explained: &Explained) -> Vec<String> {
    step.sentences
        .iter()
        .map(|sentence| {
            let only = explained.lines.iter().filter(|line| line.group == Group::Sentence && line.by == sentence.id).count();
            // A claim that is not proved is stated, not checked: its scope is its anchors.
            if let Some(word) = sentence.text.strip_prefix("a claim that is ") {
                return match only {
                    0 => format!("{} `{}` ({word}): stated, not checked; note: it explains no line (each changed line of its anchors has another explanation)", sentence.id, sentence.scope),
                    _ => format!("{} `{}` ({word}): stated, not checked; only it explains {}", sentence.id, sentence.scope, plural(only, "changed line")),
                };
            }
            if only == 0 {
                format!("{} sentence on `{}`: stated, not checked; note: the sentence explains no line (each changed line of its scope has another explanation, or the scope has no changed line)", sentence.id, sentence.scope)
            } else {
                format!("{} sentence on `{}`: stated, not checked; only it explains {}", sentence.id, sentence.scope, plural(only, "changed line"))
            }
        })
        .collect()
}

/// [R105.6-1] The block "what it proves" of a step: the messages of a compiler error of the
/// intent files (R105.7-3), then for each statement of each form at most four lines; then the remaining diff before and after the file (`before`: the remaining
/// count of the step with no statement of the file, when the caller has it).
#[must_use]
pub fn proves_lines(report: &StepReport, before: Option<usize>) -> Vec<String> {
    if report.method_calls.is_empty() && report.intent_messages.is_empty() {
        return Vec::new();
    }
    let explained = explain(report);
    let mut out = Vec::new();
    if !report.intent_messages.is_empty() {
        out.push("the errors of the intent files (the compiler; each statement at an error is false):".to_string());
        for message in &report.intent_messages {
            // A mark at the start keeps the columns of the caret lines in each output.
            out.extend(message.trim_end().lines().map(|line| format!("  > {line}")));
        }
    }
    out.push("what each statement proves:".to_string());
    for statement in &report.method_calls {
        let lines: Vec<&crate::explain::Line> = explained
            .lines
            .iter()
            .filter(|line| {
                !statement.id.is_empty()
                    && line.by == statement.id
                    && matches!(
                        line.group,
                        crate::explain::Group::Form | crate::explain::Group::Sentence | crate::explain::Group::Pending
                    )
            })
            .collect();
        let mut places: Vec<String> = lines
            .iter()
            .take(6)
            .map(|line| format!("{}:{}{}", line.file, if line.old { "-" } else { "" }, line.line))
            .collect();
        if lines.len() > 6 {
            places.push(format!("and {} more", lines.len() - 6));
        }
        let names: Vec<String> = [
            (!statement.group.is_empty()).then(|| format!("group `{}`", statement.group)),
            (!statement.id.is_empty()).then(|| statement.id.clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let names = if names.is_empty() {
            String::new()
        } else {
            format!(" ({})", names.join(", "))
        };
        // [R106.21-3] The lines of a statement that waits for the compiled check are not explained.
        let waits = lines.iter().all(|line| line.group == crate::explain::Group::Pending);
        let only = if statement.result == "shown" {
            String::new()
        } else if !places.is_empty() && waits {
            format!(
                "; it explains no line before the compiled check; {} changed line(s) wait for it: {}",
                lines.len(),
                places.join(", ")
            )
        } else if places.is_empty() {
            "; only it explains 0 changed line(s)".to_string()
        } else {
            format!("; only it explains {} changed line(s): {}", lines.len(), places.join(", "))
        };
        out.push(format!(
            "  {} at {}:{}{names}: {}{only}",
            statement.method, statement.file, statement.line, statement.result
        ));
        // At most three lines below the first line.
        let mut below: Vec<String> = Vec::new();
        if !statement.check.is_empty() {
            // The binding of the holes at the first site, from the entry of the statement.
            // Only a pair of code has holes; a binding on one line.
            let binding = report
                .facts
                .iter()
                .filter(|fact| statement.check.contains("closure pair fits") && fact.source.contains(&statement.id))
                .find_map(|fact| {
                    fact.check
                        .split_once("at the first site ")
                        .map(|(_, rest)| rest.split("; ").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))
                });
            let check = match binding {
                Some(binding) if !statement.check.contains("at the first site") && !binding.is_empty() => {
                    match statement.check.split_once("; case table: ") {
                        Some((head, table)) => format!("{head}; at the first site {binding}; case table: {table}"),
                        None => format!("{}; at the first site {binding}", statement.check),
                    }
                }
                _ => statement.check.split_whitespace().collect::<Vec<_>>().join(" "),
            };
            below.push(format!("    check: {check}"));
        }
        if !statement.cause.is_empty() {
            below.push(format!("    cause: {}", statement.cause));
        }
        if !statement.judgment.is_empty() {
            below.push(format!("    judgment: {}", statement.judgment));
        }
        below.extend(statement.notes.iter().map(|note| format!("    {note}")));
        below.truncate(3);
        out.extend(below);
        // [R106.22-2] What the statement causes: after the three lines, so it never hides one.
        if !statement.causes.is_empty() {
            out.push(format!("    causes: {}", statement.causes));
        }
    }
    let remaining = explained.count(crate::explain::Group::Remaining);
    let total = explained.lines.len();
    out.push(match before {
        // [R106.6-1] The words of the count line: the lines with no proposal.
        Some(before) => format!("no proposal: {before} of {total} changed line(s) before the file, {remaining} after it"),
        None => format!("no proposal: {remaining} of {total} changed line(s) after the file"),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{DiffHunk, Fact};

    fn at(old: bool, start: usize, end: usize) -> Position {
        Position {
            file: "src/lib.rs".into(),
            old,
            start,
            end,
        }
    }

    fn fact(id: &str, positions: Vec<Position>, state: State) -> Fact {
        Fact {
            id: id.into(),
            positions,
            state: Some(EntryState {
                state,
                by: "Semilla".into(),
                why: "a test".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// A step with 6 changed lines: old 2-3, new 2-5.
    fn step(facts: Vec<Fact>) -> StepReport {
        StepReport {
            facts,
            hunks: vec![DiffHunk {
                file: "src/lib.rs".into(),
                old_start: 2,
                old_count: 2,
                new_start: 2,
                new_count: 4,
            }],
            ..Default::default()
        }
    }

    // rule+ R102.2-1
    // rule- R102.2-1
    // rule+ R102.8-1
    #[test]
    fn each_changed_line_is_in_exactly_one_group_and_a_line_of_no_entry_is_remaining() {
        // R102.2-1 (positive): a line of a derived entry is explained; a line of a remaining
        // entry is not.
        let report = step(vec![
            fact("f1", vec![at(true, 2, 3), at(false, 2, 3)], State::Derived),
            fact("f2", vec![at(false, 4, 4)], State::Remaining),
        ]);
        let found = explain(&report);
        assert_eq!(found.lines.len(), 6);
        assert_eq!((found.count(Group::Derived), found.count(Group::Remaining)), (4, 2));
        // R102.2-1 (negative): a line that no entry holds (new line 5) is remaining, never lost.
        assert!(
            found
                .lines
                .iter()
                .any(|line| line.line == 5 && !line.old && line.group == Group::Remaining && line.by.is_empty())
        );
        // A line of two entries is explained only when each entry is explained.
        let both = step(vec![
            fact("f1", vec![at(false, 2, 5), at(true, 2, 3)], State::Derived),
            fact("f2", vec![at(false, 2, 2)], State::Remaining),
        ]);
        let found = explain(&both);
        assert!(
            found
                .lines
                .iter()
                .any(|line| line.line == 2 && !line.old && line.group == Group::Remaining && line.by == "f2")
        );
        // R102.8-1: the sum holds: T = D + S + R, and S = F + Q.
        let line = coverage_line(&both, &found);
        assert!(line.starts_with("changed lines: 6; stated: 0 (form: 0, sentence only: 0; 0 statements); for Semilla: 6; guaranteed by Semilla: 5 (1 entry); proposed by Semilla: 0 (0 statements); no proposal: 1 ("), "{line}");
    }

    // rule+ R102.6-1
    // rule- R102.6-1
    // rule+ R102.6-4
    #[test]
    fn the_narrowest_sentence_explains_a_remaining_line_and_never_a_derived_line() {
        let mut report = step(vec![
            fact("f1", vec![at(true, 2, 3), at(false, 2, 3)], State::Remaining),
            fact("f2", vec![at(false, 4, 5)], State::Derived),
        ]);
        report.sentences = vec![
            Sentence {
                id: "a1".into(),
                scope: "depot::shop".into(),
                text: "the module".into(),
                lines: vec![at(true, 1, 30), at(false, 1, 30)],
            },
            Sentence {
                id: "a2".into(),
                scope: "depot::shop::pick".into(),
                text: "the item".into(),
                lines: vec![at(true, 2, 2), at(false, 2, 2)],
            },
        ];
        let found = explain(&report);
        // R102.6-1 (positive): the narrowest sentence wins for its lines; the module sentence
        // explains the rest of the remaining lines.
        assert_eq!(found.lines.iter().filter(|line| line.by == "a2").count(), 2);
        assert_eq!(found.lines.iter().filter(|line| line.by == "a1").count(), 2);
        // R102.6-1 (negative): a derived line stays derived (a sentence explains only the lines
        // that nothing else explains).
        assert!(
            found
                .lines
                .iter()
                .filter(|line| line.line >= 4 && !line.old)
                .all(|line| line.group == Group::Derived)
        );
        // R102.6-4: a sentence is "stated, not checked", never "the form holds".
        assert_eq!(found.count(Group::Form), 0);
        // R102.8-1: the sentence lines are a part of the count "stated".
        let line = coverage_line(&report, &found);
        assert!(line.contains("stated: 4 (form: 0, sentence only: 4; 2 statements)"), "{line}");
        let lines = sentence_lines(&report, &found);
        assert!(lines.iter().all(|line| line.contains("stated, not checked")), "{lines:?}");
        let state = EntryState {
            state: State::Remaining,
            sentence: "a1".into(),
            why: "a new shape".into(),
            ..Default::default()
        };
        assert!(
            state.line().starts_with("stated by a1, not checked (a sentence on a scope)"),
            "{}",
            state.line()
        );
    }

    #[test]
    fn a_line_of_a_proposal_is_not_explained_and_a_statement_or_a_sentence_confirms_it() {
        // R106.4-1 (positive): the line of a proposal is in the group "proposed", not explained.
        let report = step(vec![fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed)]);
        let found = explain(&report);
        assert_eq!((found.count(Group::Proposed), found.count(Group::Derived)), (6, 0));
        // R106.6-1: each line in one group: T = S + R and R = G + P + U.
        let line = coverage_line(&report, &found);
        assert!(line.starts_with("changed lines: 6; stated: 0 (form: 0, sentence only: 0; 0 statements); for Semilla: 6; guaranteed by Semilla: 0 (0 entries); proposed by Semilla: 6 (1 statement); no proposal: 0 ("), "{line}");
        assert!(remaining_line(&report, &found).ends_with("0 of 6 changed line(s) with no proposal; 6 proposed by Semilla (1 statement)"));
        // R106.4-1 (negative): a guarantee is explained; a statement wins over a proposal; a
        // sentence on the scope confirms the proposal.
        let guarantee = step(vec![fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Derived)]);
        assert_eq!(explain(&guarantee).count(Group::Derived), 6);
        let mut stated = step(vec![
            fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed),
            fact("f2", vec![at(false, 2, 2)], State::Form),
        ]);
        assert_eq!(explain(&stated).count(Group::Form), 1);
        stated.sentences = vec![Sentence {
            id: "a1".into(),
            scope: "x".into(),
            text: "t".into(),
            lines: vec![at(true, 1, 9), at(false, 1, 9)],
        }];
        assert_eq!(explain(&stated).count(Group::Proposed), 0);
        // The line below the entry: the proposal, the pairing that Semilla chose, the statement.
        let state = EntryState {
            state: State::Proposed,
            why: "a rename".into(),
            chosen: "`a` → `b`".into(),
            statement: "s.became(before::a, after::b, \"\");".into(),
            ..Default::default()
        };
        assert_eq!(
            state.line(),
            "proposed by Semilla, not confirmed by the agent: a rename; pair chosen by Semilla: `a` → `b`; to confirm it: `s.became(before::a, after::b, \"\");`"
        );
    }

    // rule+ R102.5-1
    #[test]
    fn a_line_that_follows_is_derived_with_its_mark() {
        let mut follows = fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Derived);
        follows.state.as_mut().unwrap().follows = vec![at(false, 4, 5)];
        let found = explain(&step(vec![follows]));
        assert_eq!(found.follows(), 2);
        assert_eq!(found.count(Group::Derived), 6);
    }
}
