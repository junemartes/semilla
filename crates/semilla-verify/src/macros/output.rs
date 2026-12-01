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
//!   open line of the step with its cause from the data of the record (R119-13), or with the
//!   data that the record does not have.
//!
//! A consequence has no line of the git diff: it adds no line to the count of the changed
//! lines. The count line gets the count of the consequences and of the open differences.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::explain::State;
use semilla_syntax::{EditKind, Workspace};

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
    /// [R119-23] The changed ranges of each edit that hold a token of the parser library that is
    /// not trivia: a comment is no token of the input of a call.
    tokens: Vec<Ranges>,
}

/// The place of a difference in the output: the entry (its index in the facts), or the step.
type At = Option<usize>;

impl<'a> Edits<'a> {
    fn new(trees: [&'a Workspace; 2], outcome: &'a crate::StepOutcome) -> Edits<'a> {
        let ranges = outcome
            .edits
            .iter()
            .map(|edit| [0, 1].map(|side| super::ranges::Part { trees, edit, side }.ranges()))
            .collect::<Vec<Ranges>>();
        let mut files: BTreeMap<(usize, String), Vec<(usize, usize)>> = BTreeMap::new();
        let tokens = ranges
            .iter()
            .map(|edit| {
                [0, 1].map(|side| {
                    let (file, list) = edit[side].as_ref()?;
                    let found = files.entry((side, file.clone())).or_insert_with(|| Self::token_ranges(trees[side], file));
                    let kept = list
                        .iter()
                        .copied()
                        .filter(|(from, to)| {
                            found
                                .get(found.partition_point(|token| token.1 <= *from))
                                .is_some_and(|token| token.0 < *to)
                        })
                        .collect();
                    Some((file.clone(), kept))
                })
            })
            .collect();
        Edits {
            trees,
            outcome,
            ranges,
            tokens,
        }
    }

    /// [R119-23] The byte range of each token of a file that is not trivia, in the order of the
    /// file.
    fn token_ranges(tree: &Workspace, file: &str) -> Vec<(usize, usize)> {
        use semilla_syntax::rs::{self, AstNode, Edition, SyntaxElement};
        let Some(text) = tree.rust_files.get(file) else {
            return Vec::new();
        };
        rs::parse_checked(text, Edition::CURRENT)
            .0
            .syntax()
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| !token.kind().is_trivia())
            .map(|token| (usize::from(token.text_range().start()), usize::from(token.text_range().end())))
            .collect()
    }

    /// [R119-22] The edits that a difference comes from: the edits whose changed ranges hold a
    /// source of it (a copy of a changed token, a node of a changed token of a definition). A
    /// difference with a node that the macro makes also comes from each edit with a changed
    /// token in the input of the macro that makes the node (R119-30; R119-23: a comment is no
    /// token).
    fn sources(&self, difference: &Difference) -> BTreeSet<usize> {
        let mut found = self.touched(false, difference.sources.iter());
        if difference.made {
            found.extend(self.touched(true, difference.made_at.iter()));
        }
        found
    }

    /// [R119-22] The move of a call, for a difference with a node that the macro makes: code
    /// that the compiler makes at a call can hold the place of the call. [R119-31] Only when each
    /// token that differs in the printed texts is a number literal: else an edit makes it.
    fn moved(call: &CallResult, difference: &Difference) -> Option<String> {
        match &call.places {
            [Some(old), Some(new)] if difference.made && old != new && difference.numbers_only() => {
                Some(format!("the move of the call from {old} to {new}"))
            }
            _ => None,
        }
    }

    /// [R119-17] The entries of the edits whose changed ranges hold a node of the difference
    /// (not an input of its chain).
    /// With no such edit (a name that only a pair of items changes), the entries whose lines
    /// hold a node of the difference (R119-12).
    fn copied(&self, difference: &Difference) -> BTreeSet<usize> {
        let touched = self.touched(false, difference.sources.iter());
        let renamed = self.renamed(difference);
        if touched.is_empty() && renamed.is_empty() {
            return self.holding(difference.sources.iter());
        }
        touched.into_iter().filter_map(|edit| self.entry(edit)).chain(renamed).collect()
    }

    /// [R119-24] The entries of the renames of the step whose item is the definition of a copied
    /// name that no edit of the step holds: the renames change the name, so the copy comes from
    /// the entry of the rename (as the pairs of the calls follow the renames, R119-12). The
    /// resolver gives the definition (R119-9); a path of a variant or a member of the renamed
    /// item names it too. With no such entry, the entries by the lines hold the copy (R119-12).
    fn renamed(&self, difference: &Difference) -> BTreeSet<usize> {
        let renames = &self.outcome.renames.items;
        let free: Vec<&Source> = difference
            .sources
            .iter()
            .filter(|source| self.touched(false, std::iter::once(*source)).is_empty())
            .collect();
        let items: BTreeSet<(&str, &str)> = free
            .iter()
            .filter_map(|source| Some((source.side, source.target.as_deref()?)))
            .flat_map(|(side, target)| {
                renames
                    .iter()
                    .filter(move |(old, new)| {
                        let path = if side == 0 { old.as_str() } else { new.as_str() };
                        target == path || target.strip_prefix(path).is_some_and(|rest| rest.starts_with("::"))
                    })
                    .map(|(old, new)| (old.as_str(), new.as_str()))
            })
            .collect();
        self.outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| {
                fact.kind == Some(semilla_core::EntryKind::Rename)
                    && fact
                        .at
                        .as_ref()
                        .is_some_and(|at| items.iter().any(|(old, new)| at.item == *old || at.item == *new) && self.declares(fact, &at.item))
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// [R119-24] True when an entry has a changed line in the node of its item (the version
    /// that has the path of the item): the entry of the rename itself, not a line of the public
    /// API of the pair.
    fn declares(&self, fact: &semilla_core::Fact, item: &str) -> bool {
        (0..2).any(|side| {
            self.trees[side].items.get(item).is_some_and(|node| {
                fact.positions.iter().any(|position| {
                    position.old == (side == 0) && position.file == node.file && position.start <= node.line_end && node.line_start <= position.end
                })
            })
        })
    }

    /// The edits whose changed ranges hold one of the source ranges: with `tokens`, only the
    /// changed ranges that hold a token (R119-23).
    fn touched<'s>(&self, tokens: bool, all: impl Iterator<Item = &'s Source>) -> BTreeSet<usize> {
        let ranges = if tokens { &self.tokens } else { &self.ranges };
        let touches = |edit: &Ranges, source: &Source| {
            edit[source.side].as_ref().is_some_and(|(file, list)| {
                *file == source.file
                    && list
                        .iter()
                        .any(|(from, to)| *from < source.range.1.max(source.range.0 + 1) && source.range.0 < *to)
            })
        };
        let all: Vec<&Source> = all.collect();
        ranges
            .iter()
            .enumerate()
            .filter(|(_, edit)| all.iter().any(|source| touches(edit, source)))
            .map(|(index, _)| index)
            .collect()
    }

    /// [R119-12] The entries whose changed lines hold a source or an input of a difference, for
    /// a difference that no edit of pass A holds: a pair of items (a rename, a move) has an
    /// entry and its lines, and no edit at a name that only the pair changes.
    fn held(&self, difference: &Difference) -> BTreeSet<usize> {
        let inputs = if difference.made { difference.made_at.as_slice() } else { &[] };
        self.holding(difference.sources.iter().chain(inputs))
    }

    /// The entries whose changed lines hold one of the source ranges.
    fn holding<'s>(&self, sources: impl Iterator<Item = &'s Source>) -> BTreeSet<usize> {
        let lines = |source: &Source| {
            let text = self.trees[source.side].rust_files.get(&source.file)?;
            Some((Lines::pos(text, source.range.0).0, Lines::pos(text, source.range.1).0))
        };
        let all: Vec<(&Source, (usize, usize))> = sources.filter_map(|source| Some((source, lines(source)?))).collect();
        self.outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| {
                fact.positions.iter().any(|position| {
                    all.iter().any(|(source, (start, end))| {
                        position.file == source.file && position.old == (source.side == 0) && position.start <= *end && *start <= position.end
                    })
                })
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// [R119-13] The cause of a difference that no edit of pass A and no entry holds, from the
    /// data of the record and the files of the step: a file that is no Rust source and that the
    /// expansion reads changes; the call moves (code that the compiler makes at a call can hold
    /// the place of the call; R119-31: each changed token is a number); the step changes a file that is no Rust source (a manifest, a lock file: the build reads it).
    /// Else the text says which data the record does not have.
    fn cause(&self, call: &CallResult, difference: &Difference) -> String {
        let changed =
            |file: &String| self.trees[0].files.get(file).map(|entry| &entry.hash) != self.trees[1].files.get(file).map(|entry| &entry.hash);
        let rust = |file: &String| self.trees.iter().any(|tree| tree.rust_files.contains_key(file));
        if let Some(file) = difference.reads.iter().find(|file| !rust(file) && changed(file)) {
            return format!("the expansion reads `{file}`, and the step changes it");
        }
        if let [Some(old), Some(new)] = &call.places
            && old != new
            && difference.numbers_only()
        {
            return format!("the call moves from {old} to {new}, and code that the compiler makes at a call can hold the place of the call");
        }
        let settings: BTreeSet<&String> = self
            .trees
            .iter()
            .flat_map(|tree| tree.files.keys())
            .filter(|file| !rust(file) && changed(file))
            .collect();
        if settings.is_empty() {
            "the record has no other data of the expansion (the environment and the settings of the build are not in it)".to_string()
        } else {
            let list: Vec<String> = settings.iter().map(|file| format!("`{file}`")).collect();
            format!(
                "the step changes {}, a file that is no Rust source and that the build can read",
                list.join(", ")
            )
        }
    }

    /// [R119-29] True for a call of one version only whose range is in the node of an item that
    /// the step adds or removes (an edit of pass A of the kind `ItemAdded` or `ItemRemoved`).
    fn in_item(&self, call: &CallResult) -> bool {
        let side = match &call.ranges {
            [None, Some(_)] => 1,
            [Some(_), None] => 0,
            _ => return false,
        };
        let Some((file, start, end)) = call.ranges[side].as_ref() else {
            return false;
        };
        let kind = if side == 1 { EditKind::ItemAdded } else { EditKind::ItemRemoved };
        self.outcome.edits.iter().zip(&self.ranges).any(|(edit, ranges)| {
            edit.kind == kind
                && ranges[side]
                    .as_ref()
                    .is_some_and(|(at, list)| at == file && list.iter().any(|(from, to)| from <= start && end <= to))
        })
    }

    /// True when the entry of an edit is stated by a fact that holds, or Semilla guarantees it.
    fn explained(&self, edit: usize) -> bool {
        self.entry(edit).is_some_and(|fact| self.stated(fact))
    }

    /// True when an entry is stated by a fact that holds, or Semilla guarantees it.
    fn stated(&self, fact: usize) -> bool {
        self.outcome.report.facts[fact].state.as_ref().is_some_and(|state| match state.state {
            State::Form => state.by != semilla_core::explain::REASON_SOURCE,
            State::Derived | State::Follows => true,
            State::Remaining | State::Proposed => false,
        })
    }

    /// [R119-25] True when a sentence of the agent states an entry: Semilla does not check a
    /// sentence, so it explains no difference of expanded code.
    fn sentence(&self, fact: usize) -> bool {
        self.outcome.report.facts[fact]
            .state
            .as_ref()
            .is_some_and(|state| !state.sentence.is_empty() || (state.state == State::Form && state.by == semilla_core::explain::REASON_SOURCE))
    }

    /// [R119-25] Why the entries of a difference explain nothing: no fact explains an entry, or
    /// only a sentence states it.
    fn why_open(&self, unexplained: &[usize]) -> String {
        let (said, none): (Vec<usize>, Vec<usize>) = unexplained.iter().partition(|fact| self.sentence(**fact));
        let mut out = Vec::new();
        if !none.is_empty() {
            out.push(format!("no fact explains {}", self.ids(none.into_iter())));
        }
        if !said.is_empty() {
            out.push(format!(
                "only a sentence states {} (Semilla does not check a sentence)",
                self.ids(said.into_iter())
            ));
        }
        out.join("; ")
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

    /// The ids of entries.
    fn ids(&self, facts: impl Iterator<Item = usize>) -> String {
        let ids: BTreeSet<&str> = facts.map(|fact| self.outcome.report.facts[fact].id.as_str()).collect();
        ids.into_iter().collect::<Vec<_>>().join(", ")
    }

    /// The body that holds a call on its newest side, and the judgment of pass B for it. An item
    /// with no compiled body (the struct of a derive) gives the bodies that the expansion makes:
    /// each compiled body from a macro expansion whose place is the line of the call.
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
        if let Some(body) = self.outcome.bodies.iter().find(|body| body.name == holder) {
            return format!("; pass B for `{holder}`: {}", Self::judgment(&body.status));
        }
        let place = call.places[1].clone().or_else(|| call.places[0].clone()).unwrap_or_default();
        let made: Vec<&crate::BodyComparison> = self
            .outcome
            .bodies
            .iter()
            .filter(|body| body.range.is_none() && body.span.as_ref().is_some_and(|(file, line)| format!("{file}:{line}") == place))
            .collect();
        let judgments: BTreeSet<&str> = made.iter().map(|body| Self::judgment(&body.status)).collect();
        match judgments.into_iter().collect::<Vec<_>>().as_slice() {
            [] => format!("; pass B for `{holder}`: no compiled compare of the body"),
            [one] => format!("; pass B for the {} body(ies) of the expansions at {place}: {one}", made.len()),
            _ => format!(
                "; pass B for the bodies of the expansions at {place}: {}",
                made.iter()
                    .map(|body| format!("`{}`: {}", body.name, Self::judgment(&body.status)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// The judgment of pass B for one body.
    fn judgment(status: &crate::BodyStatus) -> &'static str {
        match status {
            crate::BodyStatus::Equal { .. } => "the compiled code is equal",
            crate::BodyStatus::Different { .. } => "the compiled code differs",
            crate::BodyStatus::BeforeOnly | crate::BodyStatus::AfterOnly => "the body is in one version only",
        }
    }
}

/// The mark of the place of a call in a line, before the join of equal lines.
const PLACE: &str = "\u{1}";

/// The most places of calls in one joined line.
const PLACES: usize = 3;

/// [R119-14] The lines of one place of the output: equal lines at many calls (the same text
/// with another place of the call) join into one line with the count of the calls and the
/// first places, in the order of the first line of each; equal lines at one call join into one
/// line with their count.
fn joined(list: &[(String, String)]) -> Vec<String> {
    let places: BTreeMap<&str, Vec<&str>> = list.iter().fold(BTreeMap::new(), |mut places, (line, place)| {
        places.entry(line.as_str()).or_default().push(place.as_str());
        places
    });
    let mut seen = BTreeSet::new();
    list.iter()
        .filter(|(line, _)| seen.insert(line))
        .map(|(line, _)| {
            let found = &places[line.as_str()];
            let mut seen = BTreeSet::new();
            let calls: Vec<&str> = found.iter().copied().filter(|place| seen.insert(*place)).collect();
            let text = match (calls.len(), found.len()) {
                (1, 1) => calls[0].to_string(),
                (1, times) => format!("{} ({times} times)", calls[0]),
                (count, times) => {
                    let rest = if count > PLACES { ", …" } else { "" };
                    let more = if times > count { format!(" ({times} times)") } else { String::new() };
                    format!("{count} calls: {}{rest}{more}", calls[..count.min(PLACES)].join(", "))
                }
            };
            line.replace(PLACE, &text)
        })
        .collect()
}

/// The words of a difference: its code, its call, and the mark of its place. [R119-32] The code
/// is the first line of each side after the lines that the two sides share at the start and at
/// the end (`(no line)`: the other side adds lines there; `(no node)`: the side has no node),
/// after the first line of the node when the two differ. A
/// pass of the compiler over the syntax tree has no call site in the source, so the line names
/// the pass and says so.
fn words(call: &CallResult, difference: &Difference) -> String {
    let lines = difference.texts.each_ref().map(|text| text.lines().map(str::trim).collect::<Vec<&str>>());
    let start = lines[0].iter().zip(&lines[1]).take_while(|(old, new)| old == new).count();
    let rest = lines.each_ref().map(|list| &list[start.min(list.len())..]);
    let end = rest[0].iter().rev().zip(rest[1].iter().rev()).take_while(|(old, new)| old == new).count();
    // After the first line of the node, the line that differs: the node of the difference
    // stays known.
    let head = |side: usize| if start == 0 { String::new() } else { format!("{} … ", lines[side][0]) };
    let text = |side: usize| {
        let middle = &rest[side][..rest[side].len() - end];
        match (middle.first(), lines[side].is_empty()) {
            (_, true) => "(no node)".to_string(),
            (Some(line), false) => format!("`{}{line}`", head(side)),
            (None, false) => format!("`{}(no line)`", head(side)),
        }
    };
    if call.kind == "pass" {
        return format!(
            "{} → {} in the code of the compiler pass `{}` (a pass has no call site in the source){PLACE}",
            text(0),
            text(1),
            call.name
        );
    }
    format!("{} → {} in the expanded code of `{}!` at {PLACE}", text(0), text(1), call.name)
}

/// [R119-10] The lines of G2 and G3 of a step, under the entries and in the step.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(found) = outcome.macros.clone() else { return };
    let edits = Edits::new([input.before, input.after], outcome);
    let mut lines: BTreeMap<At, Vec<(String, String)>> = BTreeMap::new();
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
        // The entries of the source edits; with no source edit, the entries whose lines hold a
        // source (R119-12). An edit with no entry is never explained.
        let renamed = edits.renamed(difference);
        let entries: BTreeSet<usize> = if sources.is_empty() && renamed.is_empty() {
            edits.held(difference)
        } else {
            sources.iter().filter_map(|edit| edits.entry(*edit)).chain(renamed).collect()
        };
        // [R119-29] The code of a call in an item that the step adds or removes is a part of the
        // entry of the item, as its source text is: no line, with no changed definition.
        if difference.definitions.is_empty() && edits.in_item(call) {
            counts.in_items += 1;
            continue;
        }
        let lost = sources.iter().any(|edit| edits.entry(*edit).is_none());
        // [R119-17] Each node copies a changed source token of one entry, with no changed
        // definition on the chain: the difference is the edit of that entry, seen through the
        // macro. The entry already shows it, also when the input of an outer expansion (the
        // item of `#[test]`) holds the edits of other entries.
        if difference.copies && difference.definitions.is_empty() && !lost && edits.copied(difference).len() == 1 {
            counts.repeats += 1;
            continue;
        }
        let unexplained: Vec<usize> = entries.iter().copied().filter(|fact| !edits.stated(*fact)).collect();
        let at = unexplained.first().or(entries.first()).copied();
        let what = words(call, difference);
        // [R119-22] A node that the macro makes can also come from the move of its call: the
        // line names it, and the move is no edit, so it needs no fact.
        let moved = Edits::moved(call, difference);
        let or_moved = moved
            .as_ref()
            .map_or_default(|text| format!(" or from {text} (the macro makes the node)"));
        let also_moved = moved
            .as_ref()
            .map_or_default(|text| format!("or from {text}: the macro makes the node; "));
        let line = if !difference.definitions.is_empty() {
            counts.open += 1;
            format!(
                "open: a changed definition on its chain ({}): {what}; a proposal, not a guarantee ({RULE})",
                difference.definitions.join("; ")
            )
        } else if entries.is_empty() && !lost {
            counts.open += 1;
            format!(
                "open: no source edit: {} (R119-13; chain: {}): {what} ({RULE})",
                edits.cause(call, difference),
                difference.chain.join(" < ")
            )
        } else if unexplained.is_empty() && !lost {
            counts.consequences += 1;
            format!(
                "consequence: follows from {} ({also_moved}the definition of each macro on its chain is equal): {what}{} ({RULE})",
                edits.ids(entries.iter().copied()),
                edits.body(call)
            )
        } else if entries.is_empty() {
            counts.open += 1;
            format!("open: it comes from an edit of pass A with no entry: {what} ({RULE})")
        } else {
            counts.open += 1;
            format!(
                "open: it comes from {}{or_moved}, and {}: {what} ({RULE})",
                edits.ids(entries.iter().copied()),
                edits.why_open(&unexplained)
            )
        };
        let place = call.places[1].clone().or_else(|| call.places[0].clone()).unwrap_or_default();
        lines.entry(at).or_default().push((line, place));
    }
    outcome.report.expanded_counts = counts;
    for (at, list) in lines {
        let mut list = joined(&list);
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
