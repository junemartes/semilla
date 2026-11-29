//! The phases of the control-flow map (`flowmap::apply`): the entry of each graph change, the
//! tally of the changes of each entry, the lines and the graph part of each fact, and the lines
//! of the bodies whose changes an entry explains.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::Fact;
use semilla_core::report::{EntryGraph, FlowCover, FlowReport, NoEntryGraph};

use super::{Placed, RULE_NO_ENTRY, anchor_places, best, check_words, head_whole, hidden_summary, no_edit, number, rank, summary, units};
use crate::MirPlace;
use crate::flow::{BodyChanges, Element, FACT_LINES, Part};

/// The fact of each edit of the step.
#[derive(Clone, Copy)]
struct FactOf<'a> {
    facts: &'a [Fact],
    fact_of: &'a [Option<usize>],
}

impl FactOf<'_> {
    /// The fact of an edit, if the edit has a fact of the report.
    fn get(self, edit: usize) -> Option<usize> {
        self.fact_of.get(edit).copied().flatten().filter(|fact| *fact < self.facts.len())
    }
}

/// The tables that give each graph change its entry.
pub(super) struct Placing<'a> {
    facts: &'a [Fact],
    of: FactOf<'a>,
    /// The owners of each element place: the edits whose nodes own it (design 90).
    owners: BTreeMap<(usize, &'a MirPlace), Vec<usize>>,
    map: crate::mirmap::MirMap<'a>,
    /// [R98.6-1] The places of the code that a transformation does not explain, with its entry.
    lefts: Vec<(usize, &'a MirPlace, usize)>,
}

impl<'a> Placing<'a> {
    pub(super) fn new(input: &'a crate::StepInput, outcome: &'a crate::StepOutcome) -> Placing<'a> {
        let facts = &outcome.report.facts;
        let mut owners: BTreeMap<(usize, &MirPlace), Vec<usize>> = BTreeMap::new();
        for (edit, mir) in &outcome.report.node_mir {
            for (side, places) in mir.places.iter().enumerate() {
                for place in places {
                    owners.entry((side, place)).or_default().push(*edit);
                }
            }
        }
        let of = FactOf {
            facts,
            fact_of: &outcome.fact_of,
        };
        let map = crate::mirmap::MirMap::new(input.before, input.after, &outcome.edits);
        let by_id: BTreeMap<&str, usize> = facts.iter().enumerate().map(|(at, fact)| (fact.id.as_str(), at)).collect();
        let lefts: Vec<(usize, &MirPlace, usize)> = outcome
            .transforms
            .left
            .iter()
            .filter_map(|left| by_id.get(left.fact.as_str()).map(|fact| (left, *fact)))
            .flat_map(|(left, fact)| (0..2).flat_map(move |side| left.places[side].iter().map(move |place| (side, place, fact))))
            .collect();
        Placing {
            facts,
            of,
            owners,
            map,
            lefts,
        }
    }

    /// The entry of each element of each body (steps 1 to 5 of the module text).
    pub(super) fn place(&mut self, bodies: &[BodyChanges]) -> Vec<Vec<Option<Placed>>> {
        let mut placed: Vec<Vec<Option<Placed>>> = Vec::with_capacity(bodies.len());
        for body in bodies {
            let list: Vec<Option<Placed>> = body.elements.iter().map(|element| self.place_element(body, element)).collect();
            placed.push(list);
        }
        for (body, list) in bodies.iter().zip(placed.iter_mut()) {
            self.body_entry(body, list);
        }
        for (body, list) in bodies.iter().zip(placed.iter_mut()) {
            self.explain(body, list);
        }
        placed
    }

    /// The entry of one element by its own places. An element with no part has no entry.
    fn place_element(&mut self, body: &BodyChanges, element: &Element) -> Option<Placed> {
        if element.parts.is_empty() {
            return None;
        }
        let of = self.of;
        let implicit = element.anchor.implicit;
        // [R98.4-1] A body with no edit has no node: its entry of the section of R92.4-1.
        // [R100.7-1] A change whose point comes from the expansion of a macro whose definition
        // the step changes goes to the entry of the changed node of the definition (the tokens
        // of the point are in the definition): no search for another cause.
        if !body.edit {
            let by_macro = element
                .anchor
                .macro_tokens
                .iter()
                .find_map(|(side, place)| self.map.holder(*side, place).and_then(|edit| of.get(edit)));
            return Some(Placed {
                fact: by_macro,
                implicit: implicit && by_macro.is_none(),
                explained: None,
            });
        }
        // 1. The projection of design 90.
        let projected: Vec<usize> = element
            .anchor
            .elements
            .iter()
            .filter_map(|(side, place)| self.owners.get(&(*side, place)))
            .flatten()
            .filter_map(|edit| of.get(*edit))
            .collect();
        let mut found = best(self.facts, &projected).map(|fact| Placed {
            fact: Some(fact),
            implicit,
            explained: None,
        });
        // 2. [R98.3-1] The smallest changed node that holds the place. A point whose MIR elements
        // have no owner in an aligned body has no source node of its own: the change is
        // implicit. With no table (a body that one tree has, an equal MIR), the place gives the
        // node.
        let unowned = implicit || (body.aligned && !element.anchor.elements.is_empty());
        if found.is_none() {
            found = anchor_places(element)
                .find_map(|(side, place)| self.map.holder(*side, place).and_then(|edit| of.get(edit)))
                .map(|fact| Placed {
                    fact: Some(fact),
                    implicit: unowned,
                    explained: None,
                });
        }
        Some(found.unwrap_or(Placed {
            fact: None,
            implicit: true,
            explained: None,
        }))
    }

    /// Steps 3 and 4: the entry of the body for a change with no entry yet, and the section of
    /// R92.4-1.
    fn body_entry(&self, body: &BodyChanges, list: &mut [Option<Placed>]) {
        let facts = self.facts;
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        for found in list.iter().flatten() {
            if let Some(fact) = found.fact {
                *counts.entry(fact).or_default() += 1;
            }
        }
        let own_no_edit = facts.iter().position(|fact| no_edit(fact) && fact.affected.contains(&body.name));
        let most = counts
            .iter()
            .max_by_key(|(fact, count)| (**count, std::cmp::Reverse(number(&facts[**fact]))))
            .map(|(fact, _)| *fact);
        for found in list.iter_mut().flatten().filter(|found| found.fact.is_none()) {
            found.fact = if body.edit { own_no_edit.or(most) } else { own_no_edit };
        }
    }

    /// Step 5 [R98.6-1]: a transformation explains its changes, except the code that its check
    /// does not explain (R94.1-2). The equal MIR of a body explains each change of the body.
    fn explain(&self, body: &BodyChanges, list: &mut [Option<Placed>]) {
        for (element, found) in body.elements.iter().zip(list.iter_mut()) {
            let Some(found) = found.as_mut() else { continue };
            // An equal MIR after the deeper normal form (a level above `n1`: the inlined helpers
            // and callees) explains the graph of the MIR at N0. An equal text at `n0` or `n1` (equal
            // under the rename map) explains a changed source text and a changed label of an arrow
            // (a rename), not a changed call target (a new resolved callee, design 61.10) and not
            // an added or a removed point.
            if let Some(level) = &body.level {
                let deep = !matches!(level.as_str(), "n0" | "n1");
                let textual = element.parts.iter().all(|part| match part.group {
                    2 => !matches!(part.label.as_str(), "changed call target" | "changed panic call"),
                    3 | 4 => true,
                    _ => false,
                });
                if deep || textual {
                    found.explained = Some(format!("the equal MIR at `{level}`"));
                    continue;
                }
            }
            let Some(fact) = found.fact else { continue };
            if rank(&self.facts[fact]) != 3 {
                continue;
            }
            match self.left_of(element) {
                Some(left) => found.fact = Some(left),
                None => found.explained = Some(check_words(&self.facts[fact])),
            }
        }
    }

    /// The entry of the code that a transformation does not explain, at a place of the element.
    fn left_of(&self, element: &Element) -> Option<usize> {
        anchor_places(element).find_map(|(side, place)| {
            self.lefts
                .iter()
                .find(|(found, at, _)| found == side && (*at == place || (at.0 == place.0 && at.1 <= place.1 && place.2 <= at.2)))
                .map(|(_, _, fact)| *fact)
        })
    }
}

/// The graph part of each entry, the lines of each fact, the bodies with no entry, and the
/// counts.
#[derive(Default)]
pub(super) struct Tally {
    parts: BTreeMap<usize, Vec<(Part, bool)>>,
    explained: BTreeMap<usize, (usize, String)>,
    fact_lines: BTreeMap<usize, Vec<String>>,
    whole: BTreeMap<usize, Vec<String>>,
    no_entry: Vec<NoEntryGraph>,
    cover: FlowCover,
}

/// The changes of one body with no entry and no explanation.
#[derive(Default)]
struct Alone {
    parts: Vec<(Part, bool)>,
    lines: Vec<String>,
}

impl Tally {
    /// Adds the changes of one body.
    pub(super) fn add_body(&mut self, facts: &[Fact], body: &BodyChanges, list: &[Option<Placed>]) {
        let mut alone = Alone::default();
        for (element, found) in body.elements.iter().zip(list) {
            let Some(found) = found else { continue };
            self.add_element(facts, body, list, element, found, &mut alone);
        }
        if !alone.parts.is_empty() {
            let owners: Vec<String> = facts
                .iter()
                .filter(|fact| fact.affected.contains(&body.name))
                .map(|fact| fact.id.clone())
                .collect();
            let changes = alone.parts.len();
            alone.lines.truncate(semilla_core::report::FLOW_NO_ENTRY_LINES);
            self.no_entry.push(NoEntryGraph {
                body: body.shown.clone(),
                place: body.place.clone(),
                summary: summary(&alone.parts),
                changes,
                owners,
                lines: alone.lines,
            });
        }
    }

    /// Adds one change of a body: its counts, its line of the full text, and its entry.
    fn add_element(&mut self, facts: &[Fact], body: &BodyChanges, list: &[Option<Placed>], element: &Element, found: &Placed, alone: &mut Alone) {
        let cover = &mut self.cover;
        let count = units(element);
        cover.total += count;
        let section_one = found.fact.is_none_or(|fact| no_edit(&facts[fact]));
        if section_one {
            cover.no_edit += count;
        } else {
            cover.entries += count;
            if found.implicit {
                cover.implicit += count;
            }
            if found.explained.is_some() {
                cover.explained += count;
            }
        }
        let entry = entry_words(facts, found);
        for detail in &element.details {
            cover
                .list
                .push(format!("g{} {detail} in `{}`: {entry}", cover.list.len() + 1, body.shown));
        }
        match (found.fact, &found.explained) {
            (Some(fact), Some(by)) => {
                let slot = self.explained.entry(fact).or_insert((0, by.clone()));
                slot.0 += count;
            }
            (Some(fact), None) => {
                self.parts
                    .entry(fact)
                    .or_default()
                    .extend(element.parts.iter().map(|part| (part.clone(), found.implicit)));
                // A full graph of a body that one tree has is one line with the counts when the
                // entry has each of its changes (design 60, B5).
                let whole_body = body.word.starts_with("graph added") || body.word.starts_with("graph removed");
                let all = whole_body && list.iter().flatten().all(|other| other.fact == Some(fact) && other.explained.is_none());
                if all {
                    self.whole.entry(fact).or_default().push(body.name.clone());
                } else {
                    self.fact_lines.entry(fact).or_default().push(element.text.clone());
                }
            }
            // A change that the equal MIR explains needs no line of its own.
            (None, Some(_)) => {}
            (None, None) => {
                alone.parts.extend(element.parts.iter().map(|part| (part.clone(), found.implicit)));
                alone.lines.push(element.text.clone());
            }
        }
    }

    /// The lines and the graph part of each fact. The lines that the step gave before (the
    /// changed instances of a generic body, design 61) come after the graph lines.
    pub(super) fn fact_entries(&self, facts: &[Fact], bodies: &[BodyChanges], flow: &mut FlowReport, full_step: &str) {
        // The bodies of each fact for "same graph".
        let with_graph: BTreeMap<&str, &str> = bodies.iter().map(|body| (body.name.as_str(), body.word.as_str())).collect();
        let earlier: BTreeMap<String, Vec<String>> = std::mem::take(&mut flow.facts);
        for (at, fact) in facts.iter().enumerate() {
            let found = self.fact_text(at, fact, flow, &earlier, full_step);
            if !found.is_empty() {
                flow.facts.insert(fact.id.clone(), found);
            }
            if let Some(graph) = self.entry_graph(at, fact, &with_graph) {
                flow.entries.insert(fact.id.clone(), graph);
            }
        }
    }

    /// The lines of one fact (design 60, C1).
    fn fact_text(&self, at: usize, fact: &Fact, flow: &FlowReport, earlier: &BTreeMap<String, Vec<String>>, full_step: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for line in self.fact_lines.get(&at).into_iter().flatten() {
            if !found.contains(line) {
                found.push(line.clone());
            }
        }
        let more = found.len().saturating_sub(FACT_LINES);
        found.truncate(FACT_LINES);
        if more > 0 {
            found.push(format!("… {more} more ({full_step})"));
        }
        // A full graph of a body that one tree has: one line with the counts (design 60, B5).
        let mut seen: BTreeSet<&String> = BTreeSet::new();
        for name in self.whole.get(&at).into_iter().flatten() {
            if !seen.insert(name) {
                continue;
            }
            if let Some(body) = flow
                .bodies
                .iter()
                .find(|body| body.name == *name || body.name.starts_with(&format!("{name} ")))
            {
                let sign = if body.line.starts_with("graph removed") { "−" } else { "+" };
                let counts = body
                    .line
                    .split_once(": ")
                    .map_or_default(|(_, rest)| rest.split("; ").next().unwrap_or(rest).to_string());
                found.push(format!("{sign} graph of `{}`: {counts} ({full_step})", body.name));
            }
        }
        if let Some(lines) = earlier.get(&fact.id) {
            for line in lines {
                if !found.contains(line) {
                    found.push(line.clone());
                }
            }
        }
        found
    }

    /// [R98.2-2] The graph part of the entry of one fact.
    fn entry_graph(&self, at: usize, fact: &Fact, with_graph: &BTreeMap<&str, &str>) -> Option<EntryGraph> {
        let own = self.parts.get(&at);
        let (count, by) = self.explained.get(&at).cloned().unwrap_or((0, String::new()));
        let implicit = own.map_or(0, |list| list.iter().filter(|(_, implicit)| *implicit).count());
        let changes = own.map_or(0, Vec::len);
        if changes > 0 {
            let only_changed = own.is_some_and(|list| list.iter().all(|(part, _)| part.group == 2));
            // [R102.3-1] The shape of the control flow of the entry: the points that come, go, or
            // move, and the arrow changes.
            let (added, removed) = (parts_where(own, |part| part.group == 0), parts_where(own, |part| part.group == 1));
            let moved = parts_where(own, |part| part.group == 2 && part.label.contains("moved"));
            let arrows = parts_where(own, |part| matches!(part.group, 3 | 4));
            Some(EntryGraph {
                word: if only_changed { "same structure".into() } else { "graph changes".into() },
                summary: summary(own.expect("parts")),
                hidden: own.map_or_default(|list| hidden_summary(list, true)),
                shown: own.map_or_default(|list| hidden_summary(list, false)),
                changes,
                implicit,
                explained: count,
                by,
                added,
                removed,
                moved,
                arrows,
            })
        } else if count > 0 {
            Some(EntryGraph {
                word: "no change after the check".into(),
                explained: count,
                by,
                ..Default::default()
            })
        } else if matches!(rank(fact), 0..=2) {
            own_graph_word(fact, with_graph)
        } else {
            None
        }
    }

    /// Moves the bodies with no entry and the counts to the flow report.
    pub(super) fn finish(self, flow: &mut FlowReport) {
        flow.no_entry = self.no_entry;
        flow.cover = Some(self.cover);
    }
}

/// The words of the entry of one change in the full text.
fn entry_words(facts: &[Fact], found: &Placed) -> String {
    match found.fact {
        Some(fact) => {
            let mut words = format!("in {}", facts[fact].id);
            if no_edit(&facts[fact]) {
                words.push_str(" (R92.4-1)");
            }
            if found.implicit {
                words.push_str(", implicit");
            }
            if let Some(by) = &found.explained {
                let _ = write!(words, ", explained by {by}");
            }
            words
        }
        None => match &found.explained {
            Some(by) => format!("no entry ({RULE_NO_ENTRY}), in the section of R92.4-1, explained by {by}"),
            None => format!("no entry ({RULE_NO_ENTRY}), in the section of R92.4-1"),
        },
    }
}

/// The count of the parts of an entry that pass a test.
fn parts_where(own: Option<&Vec<(Part, bool)>>, test: impl Fn(&Part) -> bool) -> usize {
    own.map_or(0, |list| list.iter().filter(|(part, _)| test(part)).count())
}

/// The graph part of an entry with no graph change of its own in a body with graph data. A
/// closure or a coroutine body `f::{closure#0}` is a part of `f` (R60.3-6).
fn own_graph_word(fact: &Fact, with_graph: &BTreeMap<&str, &str>) -> Option<EntryGraph> {
    let words: Vec<&str> = with_graph
        .iter()
        .filter(|(name, _)| {
            fact.affected
                .iter()
                .any(|affected| *name == affected || name.starts_with(&format!("{affected}::{{")))
        })
        .map(|(_, word)| *word)
        .collect();
    if words.is_empty() {
        None
    } else if words.iter().all(|word| *word == "same graph") {
        Some(EntryGraph {
            word: "same graph (the edit keeps the control flow)".into(),
            ..Default::default()
        })
    } else if let Some(word) = words
        .iter()
        .find(|word| word.starts_with("graph not shown") || word.starts_with("not compared") || word.starts_with("no graph data"))
    {
        Some(EntryGraph {
            word: (*word).to_string(),
            ..Default::default()
        })
    } else {
        Some(EntryGraph {
            word: "no graph change of its own".into(),
            ..Default::default()
        })
    }
}

/// [R100.9-1] The line of a body whose graph changes a transformation or a statement explains
/// (design 100): the line names the entry and lists only the changes that no entry explains, so
/// one change never shows two times in two forms.
pub(super) fn explained_line(facts: &[Fact], body: &BodyChanges, list: &[Option<Placed>], flow: &mut FlowReport) {
    let mut by: Vec<&str> = Vec::new();
    let mut count = 0usize;
    let mut rest: Vec<(Part, bool)> = Vec::new();
    for (element, found) in body.elements.iter().zip(list) {
        let Some(found) = found else { continue };
        match (found.fact, &found.explained) {
            (Some(fact), Some(_)) if rank(&facts[fact]) == 3 => {
                count += units(element);
                if !by.contains(&facts[fact].id.as_str()) {
                    by.push(facts[fact].id.as_str());
                }
            }
            (_, Some(_)) => {}
            (_, None) => rest.extend(element.parts.iter().map(|part| (part.clone(), found.implicit))),
        }
    }
    if by.is_empty() {
        return;
    }
    let Some(shown) = flow
        .bodies
        .iter_mut()
        .find(|known| known.name == body.shown || known.name == body.name || known.name.starts_with(&format!("{} ", body.name)))
    else {
        return;
    };
    // A body that one tree has keeps its counts: they are one form of the same changes.
    if head_whole(&shown.line) && rest.is_empty() {
        let (head, tail) = shown.line.split_once("; ").map_or((shown.line.clone(), String::new()), |(head, tail)| {
            (head.to_string(), format!("; {tail}"))
        });
        shown.line = format!(
            "{head}; explained by {} ({count} graph change{}){tail}",
            by.join(", "),
            if count == 1 { "" } else { "s" }
        );
        return;
    }
    let Some((head, tail)) = shown.line.split_once(": ") else { return };
    let tail = tail.split_once("; ").map_or_default(|(_, tail)| format!("; {tail}"));
    let explained = format!(
        "explained by {} ({count} graph change{})",
        by.join(", "),
        if count == 1 { "" } else { "s" }
    );
    shown.line = if rest.is_empty() {
        format!("{head}: {explained}{tail}")
    } else {
        format!("{head}: {}; {explained}{tail}", summary(&rest))
    };
}
