//! [R119-10] G2 and G3 in the output of a step (design 119).
//!
//! Each difference of expanded code comes from the edits of pass A whose changed ranges are its
//! sources (a copy of a changed source range, a node of a changed token of a definition) or the
//! input of an expansion of its chain (the call site, or the item of an attribute or a derive).
//! An edit is explained when its entry is stated by a fact that holds, or when Semilla
//! guarantees it. A changed node of a macro (a changed token of a definition, a changed call, a
//! node in the token tree of a call) that a fact states covers its differences (G1): the fact
//! has them, so they get no line here. Each other difference gets one line under the entry of
//! its first source edit:
//!
//! - a consequence (G2): each definition on the chain is equal, and each source edit is
//!   explained;
//! - an open difference (G3): a changed definition on the chain (never a consequence), or a
//!   source edit that no fact explains. A difference with no source edit has no entry: it is an
//!   open line of the step with its data (no cause found).
//!
//! A consequence has no line of the git diff: it adds no line to the count of the changed
//! lines. The count line gets the count of the consequences and of the open differences.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::explain::State;
use semilla_syntax::Workspace;

use super::class::Source;
use super::{CallResult, Difference, Lines};

/// The most lines of expanded code under one entry; a last line gives the count of the rest.
const LINES: usize = 3;

/// The file and the changed ranges of an edit on each side.
type Ranges = [Option<(String, Vec<(usize, usize)>)>; 2];

/// The rule of the lines.
const RULE: &str = "R119-10";

/// The edits of pass A of a step with their changed ranges and their entries.
struct Edits<'a> {
    trees: [&'a Workspace; 2],
    outcome: &'a crate::StepOutcome,
    /// The file and the changed ranges of each edit on each side.
    ranges: Vec<Ranges>,
}

/// The place of a difference in the output: the entry (its index in the facts), or the step.
type At = Option<usize>;

impl<'a> Edits<'a> {
    fn new(trees: [&'a Workspace; 2], outcome: &'a crate::StepOutcome) -> Edits<'a> {
        let ranges = outcome
            .edits
            .iter()
            .map(|edit| [0, 1].map(|side| super::ranges::Part { trees, edit, side }.ranges()))
            .collect();
        Edits { trees, outcome, ranges }
    }

    /// The edits whose changed ranges hold a source or an input of a difference.
    fn sources(&self, difference: &Difference) -> BTreeSet<usize> {
        let touches = |edit: &Ranges, source: &Source| {
            edit[source.side].as_ref().is_some_and(|(file, list)| {
                *file == source.file
                    && list
                        .iter()
                        .any(|(from, to)| *from < source.range.1.max(source.range.0 + 1) && source.range.0 < *to)
            })
        };
        let all: Vec<&Source> = difference.sources.iter().chain(&difference.input_at).collect();
        self.ranges
            .iter()
            .enumerate()
            .filter(|(_, edit)| all.iter().any(|source| touches(edit, source)))
            .map(|(index, _)| index)
            .collect()
    }

    /// True when the entry of an edit is stated by a fact that holds, or Semilla guarantees it.
    fn explained(&self, edit: usize) -> bool {
        self.entry(edit)
            .and_then(|fact| self.outcome.report.facts[fact].state.as_ref())
            .is_some_and(|state| match state.state {
                State::Form => state.by != semilla_core::explain::REASON_SOURCE,
                State::Derived | State::Follows => true,
                State::Remaining | State::Proposed => false,
            })
    }

    fn entry(&self, edit: usize) -> Option<usize> {
        self.outcome.fact_of.get(edit).copied().flatten()
    }

    /// True for a changed node of a macro: an edit of a macro definition, or a node inside a
    /// macro call (a changed call too) of the step.
    fn of_macro(&self, edit: usize, calls: &[CallResult]) -> bool {
        let found = &self.outcome.edits[edit];
        (0..2).any(|side| {
            let Some(anchor) = [&found.before, &found.after][side].as_ref() else {
                return false;
            };
            if self.trees[side].items.get(&anchor.item).is_some_and(|item| item.macro_definition) {
                return true;
            }
            Lines::edit(self.trees[side], found, side).is_some_and(|(file, (start, end))| {
                calls.iter().any(|call| {
                    call.ranges[side]
                        .as_ref()
                        .is_some_and(|(at, from, to)| *at == file && *from <= start && end <= *to)
                })
            })
        })
    }

    /// The ids of the entries of edits.
    fn ids(&self, edits: impl Iterator<Item = usize>) -> String {
        let ids: BTreeSet<&str> = edits
            .filter_map(|edit| self.entry(edit))
            .map(|fact| self.outcome.report.facts[fact].id.as_str())
            .collect();
        ids.into_iter().collect::<Vec<_>>().join(", ")
    }

    /// The body that holds a call on its newest side, and the judgment of pass B for it.
    fn body(&self, call: &CallResult) -> String {
        let holder = (0..2).rev().find_map(|side| {
            let (file, start, end) = call.ranges[side].as_ref()?;
            let tree = self.trees[side];
            tree.items
                .values()
                .filter(|item| item.file == *file)
                .filter_map(|item| Some((item, Lines::item(tree, item)?)))
                .filter(|(_, (from, to))| from <= start && end <= to)
                .min_by_key(|(_, (from, to))| to - from)
                .map(|(item, _)| item.path.clone())
        });
        let Some(holder) = holder else {
            return String::new();
        };
        let judgment = match self.outcome.bodies.iter().find(|body| body.name == holder).map(|body| &body.status) {
            Some(crate::BodyStatus::Equal { .. }) => "the compiled code is equal",
            Some(crate::BodyStatus::Different { .. }) => "the compiled code differs",
            Some(crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly) => "the body is in one version only",
            None => "no compiled compare of the body",
        };
        format!("; pass B for `{holder}`: {judgment}")
    }
}

/// The words of a difference: its code, its call, and its place.
fn words(call: &CallResult, difference: &Difference) -> String {
    let text = |side: usize| {
        let first = difference.texts[side].lines().next().unwrap_or_default();
        if first.is_empty() {
            "(no node)".to_string()
        } else {
            format!("`{first}`")
        }
    };
    let place = call.places[1].clone().or_else(|| call.places[0].clone()).unwrap_or_default();
    format!("{} → {} in the expanded code of `{}!` at {place}", text(0), text(1), call.name)
}

/// [R119-10] The lines of G2 and G3 of a step, under the entries and in the step.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(found) = outcome.macros.clone() else { return };
    let edits = Edits::new([input.before, input.after], outcome);
    let mut lines: BTreeMap<At, Vec<String>> = BTreeMap::new();
    let mut counts = semilla_core::report::ExpandedCounts::default();
    // One call of the source that two units build is one call: its range and its code key it.
    let mut seen = BTreeSet::new();
    let all = found
        .calls
        .iter()
        .flat_map(|call| call.differences.iter().map(move |difference| (call, difference)))
        .filter(|(call, difference)| seen.insert((call.ranges.clone(), difference.texts.clone())));
    for (call, difference) in all {
        let sources = edits.sources(difference);
        let covered = !sources.is_empty()
            && sources.iter().all(|edit| edits.of_macro(*edit, &found.calls) && edits.explained(*edit))
            && (difference.definitions.is_empty() || sources.iter().any(|edit| edits.of_macro(*edit, &found.calls)));
        if covered {
            continue;
        }
        let unexplained: Vec<usize> = sources.iter().copied().filter(|edit| !edits.explained(*edit)).collect();
        let at = unexplained.first().or(sources.first()).and_then(|edit| edits.entry(*edit));
        let what = words(call, difference);
        let line = if !difference.definitions.is_empty() {
            counts.open += 1;
            format!(
                "open: a changed definition on its chain ({}): {what}; a proposal, not a guarantee ({RULE})",
                difference.definitions.join("; ")
            )
        } else if sources.is_empty() {
            counts.open += 1;
            format!(
                "open: no cause found (no changed source range is a source or an input of it; chain: {}): {what} ({RULE})",
                difference.chain.join(" < ")
            )
        } else if unexplained.is_empty() {
            counts.consequences += 1;
            format!(
                "consequence: follows from {} (the definition of each macro on its chain is equal): {what}{} ({RULE})",
                edits.ids(sources.iter().copied()),
                edits.body(call)
            )
        } else {
            counts.open += 1;
            format!(
                "open: it comes from {}, and no fact explains {}: {what} ({RULE})",
                edits.ids(sources.iter().copied()),
                edits.ids(unexplained.iter().copied())
            )
        };
        lines.entry(at).or_default().push(line);
    }
    outcome.report.expanded_counts = counts;
    for (at, mut list) in lines {
        let more = list.len().saturating_sub(LINES);
        list.truncate(LINES);
        if more > 0 {
            list.push(format!("… {more} more (semilla expand --macros --step {})", outcome.report.step));
        }
        match at {
            Some(fact) => outcome.report.facts[fact].expanded = list,
            None => outcome.report.expanded_open = list,
        }
    }
}
