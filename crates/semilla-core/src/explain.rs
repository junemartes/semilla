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

mod proves;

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
}

/// [R106.4-3] The source of a spotlight with a reason. Semilla does not check a reason, so its
/// lines count as "sentence only", not as a form that holds.
pub const REASON_SOURCE: &str = "the reason of the agent";

/// [R130-1] The message of a text statement on Rust code: it is no statement of the language.
pub const REMOVED_TEXT: &str = "a text on Rust code is not a statement of the language (R130-1): it states no line and Semilla does not check it; state each edit with its form (the statement that the proposal of the place prints), or with `s.new_construct` when no form exists; a text states only a file that is not Rust code (R130-2)";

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
    /// [R134-4] The label of a tie that the compiled code finds: a proposal names each
    /// candidate after its cause, and the hunk of a remaining entry gives each candidate as a
    /// statement that explains it. A statement or a guarantee keeps its line.
    pub fn label_tie(&mut self, candidates: &[String]) {
        match self.state {
            State::Proposed => {
                self.why = format!(
                    "{}; the compiled code gives a tie of {} candidate(s) (R134-4): {}",
                    self.why,
                    candidates.len(),
                    candidates.join("; ")
                );
            }
            State::Remaining => self.hints.extend(candidates.iter().cloned()),
            _ => {}
        }
    }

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

/// [R130-1] What a statement on a scope covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    /// A text of the agent: it covers only the lines of a file that is not Rust code. On Rust
    /// code it is a note: it covers no line (R130-1).
    #[default]
    Text,
    /// [R130-3] A fact of a manifest that holds (a dependency, a feature): a form that Semilla
    /// checks on the two parsed manifests. Its lines are stated by a form.
    Form,
    /// [R130-4] A new construct that the agent proposes for a change that no form can state:
    /// its lines are never stated and never checked.
    Construct,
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
    /// [R122-2] The items that the scope names in the two trees (not the items in them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    /// [R130-1] What the statement covers.
    #[serde(default, skip_serializing_if = "is_default")]
    pub cover: Cover,
    /// [R130-1] The lines of the scope in a Rust file: the text is a note there, and it covers
    /// none of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Position>,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Sentence {
    /// [R130-3] The order of the kinds of cover for one line: a form, a text, a new construct.
    fn rank(cover: Cover) -> u8 {
        match cover {
            Cover::Form => 0,
            Cover::Text => 1,
            Cover::Construct => 2,
        }
    }

    /// The count of the lines of the scope: the narrowest sentence wins (R102.6-1).
    pub fn width(&self) -> usize {
        self.lines.iter().map(Position::lines).sum()
    }

    fn holds(&self, line: &Position) -> bool {
        self.lines.iter().any(|range| range.contains(line))
    }

    /// [R130-1] True if the note of the sentence is on the line (a line of Rust code of its
    /// scope).
    #[must_use]
    pub fn notes(&self, line: &Position) -> bool {
        self.notes.iter().any(|range| range.contains(line) || line.contains(range))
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
    /// Only a sentence explains the line: "stated, not checked". [R130-1] A sentence covers only
    /// a line of a file that is not Rust code.
    Sentence,
    /// [R130-4] A new construct of the agent has the line: no form states it, and Semilla does
    /// not check it.
    Construct,
    /// [R106.4-1] A proposal of Semilla that the agent did not confirm: not explained.
    Proposed,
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
    /// [R123-11] True for a line that a second entry or statement explains too: no single
    /// statement explains it alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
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
        self.lines.iter().filter(|line| line.by == id && line.group != Group::Remaining).count()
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

/// The states of the entries that hold one changed line.
#[derive(Default)]
struct Holders<'a> {
    /// The group, the explainer, and the follow mark that explain the line.
    best: Option<(Group, String, bool)>,
    /// [R123-11] Each explainer of the line: a statement, or an entry that explains alone.
    explainers: Vec<String>,
    /// The first entry that leaves the line open.
    open: Option<String>,
    /// The first entry that proposes the line.
    proposed: Option<String>,
    /// [R122-2] The proposals of the line: a sentence explains a line of moved code only when
    /// its scope names the item of a site.
    proposals: Vec<&'a Fact>,
}

impl<'a> Holders<'a> {
    /// Reads the state of each holder of the line at `position`.
    fn read(holders: &[&'a Fact], position: &Position) -> Self {
        let mut found = Holders::default();
        for fact in holders {
            let state = fact.state.clone().unwrap_or_default();
            let follows = state.follows.iter().any(|range| range.contains(position));
            let (group, by, follow) = match state.state {
                // [R106.4-1] A line of a proposal (also a line that follows it) is not explained.
                State::Proposed => {
                    found.proposed.get_or_insert_with(|| fact.id.clone());
                    found.proposals.push(fact);
                    continue;
                }
                _ if follows => (Group::Derived, fact.id.clone(), true),
                State::Remaining => {
                    found.open.get_or_insert_with(|| fact.id.clone());
                    continue;
                }
                State::Form if state.by == REASON_SOURCE => (Group::Sentence, state.by.clone(), false),
                State::Form => (Group::Form, if state.by.is_empty() { fact.id.clone() } else { state.by.clone() }, false),
                State::Follows => (Group::Derived, fact.id.clone(), true),
                State::Derived => (Group::Derived, fact.id.clone(), false),
            };
            if !found.explainers.contains(&by) {
                found.explainers.push(by.clone());
            }
            // A statement wins over a derived entry: the line counts as stated.
            let statement = |group: Group| group == Group::Form;
            if found.best.as_ref().is_none_or(|(known, ..)| statement(group) && !statement(*known)) {
                found.best = Some((group, by, follow));
            }
        }
        found
    }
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
        let Holders {
            best,
            explainers,
            open,
            proposed,
            proposals,
        } = Holders::read(&holders, &position);
        // [R106.4-1] A statement wins over a proposal of the same line.
        let stated = best.as_ref().is_some_and(|(group, ..)| *group == Group::Form);
        let found = match (open, best) {
            (None, Some((group, by, follows))) if proposed.is_none() || stated => Line {
                file: position.file.clone(),
                old: position.old,
                line: position.start,
                group,
                by,
                follows,
                shared: explainers.len() > 1,
            },
            (open, _) => {
                // [R102.6-1] The narrowest sentence explains a line that nothing else explains.
                // [R130-3] A fact of a manifest comes first (a form), then a text, then a new
                // construct (R130-4).
                let sentence = step
                    .sentences
                    .iter()
                    .filter(|sentence| sentence.holds(&position) && proposals.iter().all(|fact| fact.sentence_explains(&sentence.items)))
                    .min_by_key(|sentence| (Sentence::rank(sentence.cover), sentence.width(), sentence.id.clone()));
                match sentence {
                    Some(sentence) => Line {
                        file: position.file.clone(),
                        old: position.old,
                        line: position.start,
                        group: match sentence.cover {
                            Cover::Text => Group::Sentence,
                            Cover::Form => Group::Form,
                            Cover::Construct => Group::Construct,
                        },
                        by: sentence.id.clone(),
                        follows: false,
                        shared: false,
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
                            shared: false,
                        },
                        (open, _) => Line {
                            file: position.file.clone(),
                            old: position.old,
                            line: position.start,
                            group: Group::Remaining,
                            by: open.unwrap_or_default(),
                            follows: false,
                            shared: false,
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
/// line is in exactly one group: T = S + C + R, S = F + Q, R = G + P + U. [R130-4] The part
/// `; no form (a new construct is proposed by the agent): C` follows the stated part when C > 0.
/// [R130-1] Q counts only lines of files that are not Rust code.
#[must_use]
pub fn coverage_line(step: &StepReport, explained: &Explained) -> String {
    let total = explained.lines.len();
    let derived = explained.count(Group::Derived);
    let form = explained.count(Group::Form);
    let sentence = explained.count(Group::Sentence);
    let proposed = explained.count(Group::Proposed);
    let remaining = explained.count(Group::Remaining);
    let entries = explained.sources(Group::Derived).len();
    let mut statements = explained.sources(Group::Form);
    for id in explained.sources(Group::Sentence).into_iter().chain(explained.sources(Group::Construct)) {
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
    let follows = explained.follows();
    let follows = if follows == 0 {
        String::new()
    } else {
        format!(", {follows} follow other entries")
    };
    // [R130-4] The lines of a new construct: a group of their own, only when it has a line.
    let construct = match explained.count(Group::Construct) {
        0 => String::new(),
        lines => format!("; no form (a new construct is proposed by the agent): {lines}"),
    };
    format!(
        "changed lines: {total}; stated: {} (form: {form}, sentence only: {sentence}; {}{silent}){construct}; for Semilla: {}; guaranteed by Semilla: {derived} ({}{follows}); proposed by Semilla: {proposed} ({}); no proposal: {remaining} ({}){}",
        form + sentence,
        plural(count, "statement"),
        after_intent(explained),
        plural(entries, "entry").replace("entrys", "entries"),
        plural(proposal_count(explained), "statement"),
        plural(step.remaining.len(), "hunk"),
        step.expanded_counts.count_part(),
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
    explained.lines.len() - explained.count(Group::Form) - explained.count(Group::Sentence) - explained.count(Group::Construct)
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
/// note for a sentence that explains no line. [R119-11] A statement whose form holds explains
/// its lines as a form (an added or a removed thing): with no line as a sentence, it has no
/// line here, and the block of its statement gives it.
#[must_use]
pub fn sentence_lines(step: &StepReport, explained: &Explained) -> Vec<String> {
    step.sentences
        .iter()
        .filter_map(|sentence| {
            let only = explained
                .lines
                .iter()
                .filter(|line| matches!(line.group, Group::Sentence | Group::Construct) && line.by == sentence.id)
                .count();
            let form = explained.lines.iter().any(|line| line.group == Group::Form && line.by == sentence.id);
            (only > 0 || !form).then_some((sentence, only))
        })
        .filter(|(sentence, _)| sentence.cover != Cover::Form)
        .map(|(sentence, only)| {
            // [R130-4] A new construct: its lines have no form and no check.
            if sentence.cover == Cover::Construct {
                return format!(
                    "{} new construct on `{}`: no form states its {}; Semilla does not check them (R130-4); the construct: {}",
                    sentence.id,
                    sentence.scope,
                    plural(only, "changed line"),
                    sentence.text
                );
            }
            // [R130-1] A removed fact of the agent is a text on Rust code also when its place
            // names no item or two items: the place has no line, but it is no file.
            let removed = step.agent_facts.iter().any(|agent| agent.id == sentence.id && agent.removed());
            let rust_only = removed || (only == 0 && sentence.lines.is_empty() && !sentence.notes.is_empty());
            // A claim that is not proved is stated, not checked: its scope is its anchors.
            // [R130-1] It states no line of Rust code.
            if let Some(word) = sentence.text.strip_prefix("a claim that is ") {
                if rust_only {
                    return format!("{} `{}` ({word}): a claim that is not proved states no line of Rust code (R130-1)", sentence.id, sentence.scope);
                }
                return match only {
                    0 => format!("{} `{}` ({word}): stated, not checked; note: it explains no line (each changed line of its anchors has another explanation)", sentence.id, sentence.scope),
                    _ => format!("{} `{}` ({word}): stated, not checked; only it explains {}", sentence.id, sentence.scope, plural(only, "changed line")),
                };
            }
            // [R130-1] A text on Rust code only is no statement of the language: it covers no line.
            if rust_only {
                return format!("{} removed: {} (`{}`)", sentence.id, REMOVED_TEXT, sentence.scope);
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
        proves::StatementEntry::new(report, &explained, statement).push_to(&mut out);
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
    use crate::report::{DiffHunk, EntryKind, Fact, RULE_CONTROL_MOVE};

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
                items: Vec::new(),
                ..Default::default()
            },
            Sentence {
                id: "a2".into(),
                scope: "depot::shop::pick".into(),
                text: "the item".into(),
                lines: vec![at(true, 2, 2), at(false, 2, 2)],
                items: Vec::new(),
                ..Default::default()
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
            items: Vec::new(),
            lines: vec![at(true, 1, 9), at(false, 1, 9)],
            ..Default::default()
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

    #[test]
    fn a_text_covers_no_line_of_rust_code_and_a_construct_and_a_manifest_form_have_their_groups() {
        // R130-4 (positive): the lines of a new construct have their own group: not stated, not
        // for Semilla, and the count line names them.
        let mut report = step(vec![fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed)]);
        report.sentences = vec![Sentence {
            id: "a1".into(),
            scope: "x".into(),
            text: "a new bound".into(),
            lines: vec![at(true, 1, 9), at(false, 1, 9)],
            cover: Cover::Construct,
            ..Default::default()
        }];
        let found = explain(&report);
        assert_eq!((found.count(Group::Construct), found.count(Group::Proposed)), (6, 0));
        let line = coverage_line(&report, &found);
        assert!(
            line.contains(
                "stated: 0 (form: 0, sentence only: 0; 1 statement); no form (a new construct is proposed by the agent): 6; for Semilla: 0;"
            ),
            "{line}"
        );
        assert_eq!(after_intent(&found), 0);
        let lines = sentence_lines(&report, &found);
        assert_eq!(
            lines,
            ["a1 new construct on `x`: no form states its 6 changed lines; Semilla does not check them (R130-4); the construct: a new bound"]
        );
        // R130-3 (positive): a fact of a manifest is a form, and it wins over a text.
        report.sentences[0].cover = Cover::Form;
        report.sentences.push(Sentence {
            id: "a2".into(),
            lines: vec![at(true, 1, 9), at(false, 1, 9)],
            ..Default::default()
        });
        let found = explain(&report);
        assert_eq!((found.count(Group::Form), found.count(Group::Sentence)), (6, 0));
        // R130-4 (negative): with no construct the count line has no such part.
        assert!(!coverage_line(&report, &found).contains("no form"));
        // R130-1: a text with only lines of Rust code is a note: no line, and its line says so.
        let note = Sentence {
            id: "a3".into(),
            scope: "shop::total".into(),
            notes: vec![at(false, 2, 5)],
            ..Default::default()
        };
        assert!(note.notes(&at(false, 3, 3)) && !note.notes(&at(false, 7, 7)));
        report.sentences = vec![note];
        let found = explain(&report);
        assert_eq!((found.count(Group::Sentence), found.count(Group::Proposed)), (0, 6));
        assert_eq!(sentence_lines(&report, &found), [format!("a3 removed: {REMOVED_TEXT} (`shop::total`)")]);
        // R130-1: a removed fact whose place names no item has no line, and it is still removed.
        report.sentences = vec![Sentence {
            id: "a4".into(),
            scope: "nothing_here".into(),
            ..Default::default()
        }];
        let found = explain(&report);
        assert!(sentence_lines(&report, &found)[0].starts_with("a4 sentence on"));
        report.agent_facts = vec![crate::report::AgentFact {
            id: "a4".into(),
            result: crate::report::REMOVED_FACT.into(),
            ..Default::default()
        }];
        assert_eq!(sentence_lines(&report, &found), [format!("a4 removed: {REMOVED_TEXT} (`nothing_here`)")]);
        // Negative: the entry of the place shows no line of the removed text.
        let state = EntryState {
            state: State::Proposed,
            why: "an edit".into(),
            ..Default::default()
        };
        assert!(!state.line().contains("a3") && !state.line().contains("R130-1"), "{}", state.line());
    }

    #[test]
    fn a_sentence_on_a_wider_scope_does_not_explain_a_line_of_moved_code() {
        let sentence = Sentence {
            id: "a1".into(),
            scope: "k::impl <Big as Roots>".into(),
            text: "t".into(),
            lines: vec![at(true, 1, 9), at(false, 1, 9)],
            items: vec!["k::impl <Big as Roots>".into()],
            ..Default::default()
        };
        // Positive: under a sentence on the impl block, the lines of a proposal of moved code in a
        // method of the block stay proposed.
        let mut moved = fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed);
        moved.kind = Some(EntryKind::Extract);
        moved.at = Some(crate::anchor::Anchor::item("k::<Big as Roots>::cbrt"));
        let mut report = step(vec![moved.clone()]);
        report.sentences = vec![sentence.clone()];
        let found = explain(&report);
        assert_eq!((found.count(Group::Proposed), found.count(Group::Sentence)), (6, 0));
        // Negative: a sentence whose scope names the item of the site (the method itself)
        // confirms the proposal: it explains the lines.
        let mut report = step(vec![moved]);
        report.sentences = vec![Sentence {
            scope: "k::<Big as Roots>::cbrt".into(),
            items: vec!["k::<Big as Roots>::cbrt".into()],
            ..sentence.clone()
        }];
        assert_eq!(explain(&report).count(Group::Sentence), 6);
        // Negative: the sentence explains the lines of a proposal of a different kind.
        let mut replace = fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed);
        replace.kind = Some(EntryKind::Replace);
        let mut report = step(vec![replace]);
        report.sentences = vec![sentence.clone()];
        assert_eq!(explain(&report).count(Group::Sentence), 6);
        // Negative: a move under a new control dependence changes the behavior: the sentence
        // explains its lines.
        let mut control = fact("f1", vec![at(true, 2, 3), at(false, 2, 5)], State::Proposed);
        control.kind = Some(EntryKind::Move);
        control.check = format!("{RULE_CONTROL_MOVE}, equal MIR of the node");
        let mut report = step(vec![control]);
        report.sentences = vec![sentence];
        assert_eq!(explain(&report).count(Group::Sentence), 6);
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

    #[test]
    fn a_tie_of_the_compiled_code_is_a_label_and_keeps_the_state() {
        // [R134-4] A proposal names the candidates after its cause; a remaining entry gives them
        // as hints; a statement keeps its line.
        let candidates = vec!["candidate 1: `a`".to_string(), "candidate 2: `b`".to_string()];
        let mut proposed = EntryState {
            state: State::Proposed,
            why: "added code".into(),
            ..Default::default()
        };
        proposed.label_tie(&candidates);
        assert_eq!(proposed.state, State::Proposed);
        assert!(
            proposed
                .why
                .ends_with("a tie of 2 candidate(s) (R134-4): candidate 1: `a`; candidate 2: `b`"),
            "{}",
            proposed.why
        );
        let mut remaining = EntryState {
            state: State::Remaining,
            ..Default::default()
        };
        remaining.label_tie(&candidates);
        assert_eq!(remaining.hints, candidates);
        let form = EntryState {
            state: State::Form,
            why: "a form".into(),
            ..Default::default()
        };
        let mut labeled = form.clone();
        labeled.label_tie(&candidates);
        assert_eq!(labeled, form);
    }
}
