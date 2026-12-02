//! The spotlight of the dead edits: the identity claims, the facts around a dead line, and the
//! new facts for the dead lines with no fact.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, Category, ClaimStatus, Compare, Fact, Step, StepReport};
use semilla_syntax::{Edit, Renames, Workspace};

use super::{Dead, NO_COMPARE, START, span_of, spotlight_text};

/// A range of lines: the file, the first line, and the last line.
type Span = (String, usize, usize);

/// The dead line of `dead` on the side `side` in the range `span`.
fn hit<'d>(dead: &'d [Dead], side: usize, span: &Span) -> Option<&'d Dead> {
    dead.iter()
        .find(|entry| entry.side == side && entry.file == span.0 && span.1 <= entry.line && entry.line <= span.2)
}

/// Adds `cause` to the list if the list does not have it.
fn add_cause(list: &mut Vec<String>, cause: &str) {
    if !list.iter().any(|known| known == cause) {
        list.push(cause.to_string());
    }
}

/// The reason of the step for a fact.
fn reason_of(step: &Step, fact: &Fact) -> Option<String> {
    match &fact.at {
        Some(at) => step.reasons.get(&at.to_string()).or_else(|| step.reasons.get(&at.item)).cloned(),
        None => step.reasons.get(&fact.part).cloned(),
    }
}

/// Sets the compare result `no compare` of a fact, with its note.
fn no_compare(fact: &mut Fact) {
    let place = fact
        .at
        .as_ref()
        .map(|at| at.item.clone())
        .or_else(|| fact.file.clone())
        .unwrap_or_default();
    let note = format!("{NO_COMPARE} no checked configuration compiles `{place}`");
    fact.compare = Compare::NoCompare;
    fact.note = Some(match fact.note.take() {
        Some(old) if old.contains(&note) => old,
        Some(old) => format!("{old}; {note}"),
        None => note,
    });
}

/// Puts each dead edit in the spotlight (the rule of this module).
///
/// 1. An identity claim on an item with a dead edit has no proof.
/// 2. The fact with the smallest edit range around a dead line gets the spotlight, and it is
///    not neutral.
/// 3. A dead line with no fact gets a new fact.
pub(crate) fn apply(
    dead: &[Dead],
    sides: [&Workspace; 2],
    step: &Step,
    edits: &[Edit],
    fact_of: &[Option<usize>],
    renames: &Renames,
    report: &mut StepReport,
) {
    if dead.is_empty() {
        return;
    }
    refute_identity_claims(dead, sides, step, renames, report);
    let spans = fact_spans(sides, edits, fact_of, report);
    let Marks {
        causes,
        free,
        quiet,
        whole_files,
    } = Marks::of(dead, &spans, sides, report);
    quiet_facts(&quiet, &causes, report);
    spotlight_causes(causes, step, report);
    whole_file_lines(sides, &whole_files, report);
    new_facts(free, &whole_files, step, report);
}

/// Part 1 of the rule: the identity claims on an item with a dead edit are refuted. A derived identity (design 38.10) is no claim of the agent: its facts get `no compare`
/// below, and the rename or the move stays one fact.
fn refute_identity_claims(dead: &[Dead], sides: [&Workspace; 2], step: &Step, renames: &Renames, report: &mut StepReport) {
    for claim in step
        .claims
        .iter()
        .filter(|claim| matches!(claim.op.as_str(), "rename" | "move-item") && !claim.id.starts_with("derived-identity-"))
    {
        let Some(at) = &claim.at else { continue };
        let new = renames.items.get(&at.item).cloned().unwrap_or_else(|| at.item.clone());
        let found = span_of(sides[0], &Anchor::item(&at.item))
            .and_then(|span| hit(dead, 0, &span))
            .or_else(|| span_of(sides[1], &Anchor::item(&new)).and_then(|span| hit(dead, 1, &span)));
        let Some(found) = found else { continue };
        for result in report
            .claims
            .iter_mut()
            .filter(|result| result.claim == claim.id && result.status.is_verified())
        {
            result.status = ClaimStatus::Refuted {
                reason: format!("{}, so Semilla cannot compare the code of `{}`", found.cause, at.item),
            };
            result.hint = Some("Remove the claim. Semilla derives the facts of the edit. They need a reason.".into());
        }
    }
}

/// Part 2 of the rule, the ranges of each fact: (the fact, the side, the range). A fact with no edit has the
/// ranges of its anchor.
fn fact_spans(sides: [&Workspace; 2], edits: &[Edit], fact_of: &[Option<usize>], report: &StepReport) -> Vec<(usize, usize, Span)> {
    let mut spans: Vec<(usize, usize, Span)> = Vec::new();
    for (edit, fact) in edits
        .iter()
        .zip(fact_of)
        .filter_map(|(edit, fact)| fact.filter(|fact| *fact < report.facts.len()).map(|fact| (edit, fact)))
    {
        for (side, anchor) in [&edit.before, &edit.after].into_iter().enumerate() {
            match anchor {
                Some(anchor) => spans.extend(span_of(sides[side], anchor).map(|span| (fact, side, span))),
                None if edit.before.is_none() && edit.after.is_none() => {
                    spans.extend(edit.file.clone().map(|file| (fact, side, (file, edit.line, edit.line))));
                }
                None => {}
            }
        }
    }
    for (index, fact) in report.facts.iter().enumerate() {
        if spans.iter().any(|(owner, _, _)| *owner == index) {
            continue;
        }
        let Some(at) = &fact.at else { continue };
        for (side, tree) in sides.iter().enumerate() {
            spans.extend(span_of(tree, at).map(|span| (index, side, span)));
        }
    }
    spans
}

/// The facts and the files of the dead lines.
struct Marks {
    /// The causes of each fact with a dead line.
    causes: BTreeMap<usize, Vec<String>>,
    /// The dead lines with no fact, by the item (or the file) and the side.
    free: BTreeMap<(Option<String>, String), Vec<String>>,
    /// The facts of a file that no checked unit reads.
    quiet: BTreeSet<usize>,
    /// The files that no checked unit reads.
    whole_files: BTreeSet<String>,
}

impl Marks {
    /// The marks of each dead line: the facts with the smallest range around it, else the facts
    /// of its item.
    fn of(dead: &[Dead], spans: &[(usize, usize, Span)], sides: [&Workspace; 2], report: &StepReport) -> Self {
        let mut marks = Self {
            causes: BTreeMap::new(),
            free: BTreeMap::new(),
            quiet: BTreeSet::new(),
            whole_files: BTreeSet::new(),
        };
        for entry in dead {
            let around: Vec<&(usize, usize, Span)> = spans
                .iter()
                .filter(|(_, side, span)| *side == entry.side && span.0 == entry.file && span.1 <= entry.line && entry.line <= span.2)
                .collect();
            let least = around.iter().map(|(_, _, span)| span.2 - span.1).min();
            let mut owners: Vec<usize> = around
                .iter()
                .filter(|(_, _, span)| Some(span.2 - span.1) == least)
                .map(|(fact, _, _)| *fact)
                .collect();
            let item = sides[entry.side].item_at(&entry.file, entry.line).map(|item| item.path.clone());
            if owners.is_empty() {
                owners = report
                    .facts
                    .iter()
                    .enumerate()
                    .filter(|(_, fact)| item.is_some() && fact.at.as_ref().map(|at| &at.item) == item.as_ref())
                    .map(|(index, _)| index)
                    .collect();
            }
            owners.sort_unstable();
            owners.dedup();
            marks.add(entry, item, &owners);
        }
        marks
    }

    /// Adds the cause of one dead line to its facts, or to the list of the free lines.
    fn add(&mut self, entry: &Dead, item: Option<String>, owners: &[usize]) {
        // A file that no checked unit reads (design 37.3): the file gets one spotlight. Each
        // fact of the file keeps its text and gets the compare result `no compare`.
        if entry.whole {
            self.quiet.extend(owners.iter().copied());
            add_cause(self.free.entry((None, entry.file.clone())).or_default(), &entry.cause);
            self.whole_files.insert(entry.file.clone());
            return;
        }
        for owner in owners {
            add_cause(self.causes.entry(*owner).or_default(), &entry.cause);
        }
        if owners.is_empty() {
            add_cause(self.free.entry((item, entry.file.clone())).or_default(), &entry.cause);
        }
    }
}

/// The facts of a file that no unit reads, with no dead line of their own: no spotlight of
/// their own, and `no compare` if no body changes.
fn quiet_facts(quiet: &BTreeSet<usize>, causes: &BTreeMap<usize, Vec<String>>, report: &mut StepReport) {
    for index in quiet.iter().copied().filter(|index| !causes.contains_key(index)) {
        let fact = &mut report.facts[index];
        // The spotlight of the file has the cause of this spotlight.
        if fact.spotlight_why.as_deref() == Some(crate::facts::INACTIVE) {
            fact.spotlight = false;
            fact.spotlight_why = None;
        }
        if fact.affected.is_empty() {
            no_compare(fact);
        }
    }
}

/// Puts each fact with a dead line in the spotlight, with the causes.
fn spotlight_causes(causes: BTreeMap<usize, Vec<String>>, step: &Step, report: &mut StepReport) {
    for (index, list) in causes {
        let fact = &mut report.facts[index];
        let text = spotlight_text(&list);
        fact.spotlight_why = Some(match fact.spotlight_why.take() {
            // The old text of a fact in a function with no body record says less.
            Some(why) if why == crate::facts::INACTIVE => text,
            Some(why) => format!("{why}; {text}"),
            None => text,
        });
        fact.spotlight = true;
        // The compare has no data for this code (design 35). A fact with a changed body keeps
        // its result.
        if fact.affected.is_empty() {
            no_compare(fact);
        }
        if fact.reason.is_none() {
            fact.reason = reason_of(step, fact);
        }
    }
}

/// The spotlight list of the report has one line for each file that no unit reads.
fn whole_file_lines(sides: [&Workspace; 2], whole_files: &BTreeSet<String>, report: &mut StepReport) {
    if whole_files.is_empty() {
        return;
    }
    let in_whole = |line: &str| {
        let item = line
            .strip_prefix(START)
            .and_then(|rest| rest.rsplit_once("(no checked configuration compiles `"))
            .and_then(|(_, rest)| rest.strip_suffix("`)"));
        item.is_some_and(|item| {
            sides
                .iter()
                .any(|side| side.items.get(item).is_some_and(|found| whole_files.contains(&found.file)))
        })
    };
    report.spotlight.retain(|line| !in_whole(line));
    report
        .spotlight
        .extend(whole_files.iter().map(|file| format!("{START}{file} (no checked unit reads the file)")));
}

/// Part 3 of the rule, the new facts: one for each item (or file) with dead lines and no fact.
fn new_facts(free: BTreeMap<(Option<String>, String), Vec<String>>, whole_files: &BTreeSet<String>, step: &Step, report: &mut StepReport) {
    for ((item, file), list) in free {
        let mut fact = Fact {
            id: format!("f{}", report.facts.len() + 1),
            at: item.as_ref().map(Anchor::item),
            file: Some(file.clone()),
            part: match &item {
                Some(_) => "inactive code".into(),
                None => file.clone(),
            },
            description: match &item {
                Some(item) => format!("an edit in `{item}`, in code that no checked configuration compiles"),
                None if whole_files.contains(&file) => format!("{file}: each edit of this file is in code that no checked configuration compiles"),
                None => "an edit in code that no checked configuration compiles".into(),
            },
            status: "derived".into(),
            category: Category::Text,
            compare: Compare::NoCompare,
            note: Some(format!(
                "{NO_COMPARE} no checked configuration compiles `{}`",
                item.clone().unwrap_or_else(|| file.clone())
            )),
            spotlight: true,
            // [R130-18] A file that no checked unit reads: the cause is about the file.
            file_cause: item.is_none() && whole_files.contains(&file),
            spotlight_why: Some(spotlight_text(&list)),
            ..Default::default()
        };
        fact.reason = reason_of(step, &fact);
        report.facts.push(fact);
    }
}
