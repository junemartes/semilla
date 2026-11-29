//! Design 102: autocomplete and the remaining diff (the loop of the agent).
//!
//! - [R102.3-1] Semilla derives the entries that it can explain alone: same code, syntax only, a
//!   rename or a move whose check holds, an added or a removed item or statement with no
//!   partner, and a self-contained edit that keeps the shape of the control flow.
//! - [R102.4-1] It does not derive a tie, a "not mapped" entry, a region whose control flow has
//!   a new shape, a body that it pairs with low confidence, and a possible move of code across
//!   methods: these stay in the remaining diff, each with its cause.
//! - [R102.5-1] An edit that is only the consequence of another entry follows it: a call of a
//!   changed signature (a part of the entry of the signature), a `use` line whose names follow
//!   the uses.
//! - [R102.6-1] A sentence on a scope explains each changed line of its scope that nothing else
//!   explains: "stated, not checked".
//! - [R102.7-1] The remaining diff is the line diff of the step minus each explained line: a
//!   normal unified diff by file and by item, each hunk with its cause, the nearest statement,
//!   and a statement that explains it.
//!
//! Each rule reads the data of the step: no search, no solver.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::explain::{EntryState, Explained, Group, RemainingHunk, Sentence, State};
use semilla_core::{AstState, Category, Compare, EntryKind, Fact, IntentResult, Position, StepReport};
use semilla_syntax::{ItemKind, Workspace};

use crate::{StepInput, StepOutcome};

/// [R102.4-3] The limit of the low confidence of the pair of a body (Decided by Claude, tuned on
/// the training pull requests): a body whose share of control-flow points with no pair is above
/// `LOW_SHARE.0 / LOW_SHARE.1` is paired with low confidence. Each of its real edits stays in the
/// remaining diff.
pub const LOW_SHARE: (usize, usize) = (1, 2);

/// [R102.4-3] The least count of points of a body pair for the rule of the low confidence: a
/// small body with a few new points is a usual edit.
pub const LOW_POINTS: usize = 8;

/// The count of the lines of context of a hunk of the remaining diff.
const CONTEXT: usize = 3;

/// The name of the phase in the timing of a step.
pub const PHASE: &str = "the remaining diff (design 102)";

/// The rules of design 102.
pub const RULE_DERIVED: &str = "R102.3-1";
pub const RULE_REMAINING: &str = "R102.4-1";
pub const RULE_FOLLOWS: &str = "R102.5-1";

/// [R102.1-1] The state of each entry, the sentences, and the remaining diff of a step. It runs at
/// the end of the check of a step, after the map of the diff and the control-flow map.
/// [R102.2-1] The changed lines of each edit, and of each fact of the positions pass with its
/// edits (see `StepOutcome::edit_lines`).
#[derive(Clone, Debug, Default)]
pub struct EditLines {
    pub lines: BTreeMap<usize, Vec<Position>>,
    pub facts: Vec<(Vec<usize>, Vec<Position>)>,
}

/// [R102.2-1] Each fact gets the changed lines of its edits after the splits and the merges of
/// the map (designs 92, 94, 97, 101): a part of a fact that a split moves keeps its lines. A line
/// of a fact of the positions pass that no edit has goes to each fact that has one of its edits
/// (a line of two entries is explained only when each is explained).
fn edit_positions(outcome: &mut StepOutcome) {
    let data = std::mem::take(&mut outcome.edit_lines);
    if data.facts.is_empty() {
        return;
    }
    let count = outcome.report.facts.len();
    let mut extra: Vec<Vec<Position>> = vec![Vec::new(); count];
    for (edit, lines) in &data.lines {
        if let Some(fact) = outcome.fact_of.get(*edit).copied().flatten().filter(|fact| *fact < count) {
            extra[fact].extend(lines.iter().cloned());
        }
    }
    for (edits, positions) in &data.facts {
        let own: Vec<Position> = edits.iter().filter_map(|edit| data.lines.get(edit)).flatten().cloned().collect();
        let rest: Vec<Position> = positions
            .iter()
            .flat_map(|range| {
                (range.start..=range.end).map(move |line| Position {
                    file: range.file.clone(),
                    old: range.old,
                    start: line,
                    end: line,
                })
            })
            .filter(|line| !own.iter().any(|known| known.contains(line)))
            .collect();
        if rest.is_empty() {
            continue;
        }
        let mut now: Vec<usize> = edits
            .iter()
            .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
            .filter(|fact| *fact < count)
            .collect();
        now.sort();
        now.dedup();
        for fact in now {
            extra[fact].extend(rest.iter().cloned());
        }
    }
    for (fact, lines) in outcome.report.facts.iter_mut().zip(extra) {
        if !lines.is_empty() {
            fact.positions = Position::normal(fact.positions.iter().cloned().chain(lines).collect());
        }
    }
}

pub(crate) fn apply(input: &StepInput, outcome: &mut StepOutcome) {
    let trees = [input.before, input.after];
    edit_positions(outcome);
    states(trees, outcome, method_hints(input.step));
    outcome.report.sentences = sentences(trees, &outcome.report);
    let explained = semilla_core::explain::explain(&outcome.report);
    outcome.report.remaining = hunks(trees, &outcome.report, &explained);
    // [R102.6-1] A remaining entry whose each changed line a sentence explains: "stated, not
    // checked", with the sentence.
    let mut by_fact: BTreeMap<&str, Vec<&semilla_core::explain::Line>> = BTreeMap::new();
    for line in &explained.lines {
        for fact in outcome.report.facts.iter().filter(|fact| {
            fact.positions
                .iter()
                .any(|position| position.file == line.file && position.old == line.old && position.start <= line.line && line.line <= position.end)
        }) {
            by_fact.entry(fact.id.as_str()).or_default().push(line);
        }
    }
    let sentence_of: BTreeMap<String, String> = by_fact
        .iter()
        .filter_map(|(id, lines)| {
            let first = lines.first()?;
            (lines.iter().all(|line| line.group == Group::Sentence && line.by == first.by)).then(|| (id.to_string(), first.by.clone()))
        })
        .collect();
    for fact in outcome.report.facts.iter_mut() {
        if let (Some(state), Some(sentence)) = (fact.state.as_mut(), sentence_of.get(&fact.id))
            && state.state == State::Remaining
        {
            state.sentence = sentence.clone();
        }
    }
}

/// A tie of the step (from its notes, design 92, 94, 97): the items of the tie, and one line for
/// each candidate (what pairs with what) with its statement.
#[derive(Clone, Debug, Default)]
struct Tie {
    items: BTreeSet<String>,
    candidates: Vec<String>,
}

/// The texts in back quotes of a line.
fn quoted(line: &str) -> Vec<&str> {
    line.split('`').skip(1).step_by(2).collect()
}

/// [R102.4-2] The ties of a step: a tie of the one map (R92.1-1), a tie of the candidates of a
/// transformation (R94.1-3), and a tie of two bindings of a closure pair (R97.6-1). Each one has
/// its candidates, and the template of each candidate from the note of its statement (after the
/// gate of R87.1-1).
fn ties(report: &StepReport) -> Vec<Tie> {
    let notes = &report.notes;
    let template_of = |test: &dyn Fn(&str) -> bool| -> Option<String> {
        notes.iter().filter(|note| note.contains("template: `") && test(note)).find_map(|note| {
            note.split_once("template: `")
                .and_then(|(_, rest)| rest.rsplit_once('`'))
                .map(|(text, _)| text.to_string())
        })
    };
    let mut out = Vec::new();
    for note in notes {
        if let Some((head, _)) = note.split_once(" show(s) as removed and added: a tie of the one map") {
            // `A` → `B`, `A` → `C`
            let mut tie = Tie::default();
            for pair in head.split(", ") {
                let parts = quoted(pair);
                let [old, new] = parts.as_slice() else { continue };
                tie.items.insert(old.to_string());
                tie.items.insert(new.to_string());
                let statement = template_of(&|note| note.contains(&format!("the hint of the pair `{old}` → `{new}`")));
                tie.candidates.push(candidate(&format!("`{old}` pairs with `{new}`"), statement));
            }
            out.push(tie);
        } else if let Some((head, rest)) = note.split_once(" show(s) as real edits: a tie of ") {
            let mut tie = Tie::default();
            if let Some(body) = rest
                .split_once("one region of `")
                .and_then(|(_, rest)| rest.split_once('`'))
                .map(|(body, _)| body)
            {
                tie.items.insert(body.to_string());
            }
            for pair in head.split(", ") {
                let parts = quoted(pair);
                let [_, callee] = parts.as_slice() else { continue };
                let statement = template_of(&|note| note.contains("the statement of the candidate") && note.contains(&format!("after::{callee})")));
                tie.candidates.push(candidate(&format!("the region is the callee `{callee}`"), statement));
            }
            out.push(tie);
        } else if let Some(head) = note
            .strip_suffix(&format!(
                " (two fields of one type); Semilla derives no pair ({})",
                crate::typepair::RULE_TIE
            ))
            .and_then(|rest| rest.split_once(" is a tie: ").map(|(head, _)| head))
        {
            // [R103.5-2] A tie of a pair of types: each candidate with its `#[relation]`.
            let parts = quoted(head);
            let [old, new] = parts.as_slice() else { continue };
            let mut tie = Tie::default();
            tie.items.insert(new.split('<').next().unwrap_or(new).to_string());
            for number in 1.. {
                let marker = format!("the pair of types `{old}` → `{new}`: the statement of candidate {number} (");
                if !notes.iter().any(|other| other.starts_with(&marker)) {
                    break;
                }
                let statement = template_of(&|other| other.starts_with(&marker));
                tie.candidates
                    .push(candidate(&format!("candidate {number} of the field map of `{old}` → `{new}`"), statement));
            }
            out.push(tie);
        } else if note.contains(": a tie of ") && note.contains("bindings of the closure pair") {
            let parts = quoted(note);
            let (Some(statement), Some(item)) = (parts.first(), parts.get(1)) else {
                continue;
            };
            let mut tie = Tie::default();
            tie.items.insert(item.to_string());
            let template = template_of(&|other| other.contains(&format!("`{statement}`: the statement of the tie at `{item}`")));
            tie.candidates
                .push(candidate(&format!("two bindings of `{statement}` fit one site of `{item}`"), template));
            out.push(tie);
        }
    }
    out
}

/// The line of one candidate of a tie: what pairs with what, and its statement.
fn candidate(what: &str, statement: Option<String>) -> String {
    match statement {
        Some(statement) => format!("{what}: `{statement}`"),
        None => format!("{what}: no template (the check of the intent files rejects the statement)"),
    }
}

/// The item of an entry (the new path first).
fn item_of(fact: &Fact) -> Option<&str> {
    fact.at.as_ref().map(|at| at.item.as_str())
}

/// [R102.4-4] The possible moves of code across methods: a removed region of one body whose token
/// text is equal to an added region of another body. Each such entry gets the cause and the
/// other entry.
/// [R102.4-3] The regions whose control flow has a new shape with no changed node of their own: a
/// removed statement whose points go away and an added statement whose points come in at the
/// same place (one hunk of the line diff, one item). Each of the two entries gets the cause.
fn swaps(report: &StepReport) -> BTreeMap<usize, String> {
    let Some(flow) = &report.flow else { return BTreeMap::new() };
    let graph = |fact: &Fact| flow.entries.get(&fact.id);
    let statement = |fact: &Fact| fact.at.as_ref().is_some_and(|at| !at.path.is_empty());
    let mut out = BTreeMap::new();
    for (a, gone) in report
        .facts
        .iter()
        .enumerate()
        .filter(|(_, fact)| fact.kind == Some(EntryKind::Delete) && statement(fact) && graph(fact).is_some_and(|graph| graph.removed > 0))
    {
        for (b, come) in report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| fact.kind == Some(EntryKind::Add) && statement(fact) && graph(fact).is_some_and(|graph| graph.added > 0))
        {
            if item_of(gone) != item_of(come) && !gone.affected.iter().any(|body| come.affected.contains(body)) {
                continue;
            }
            let same_hunk = report.hunks.iter().any(|hunk| {
                let side = |fact: &Fact, old: bool| {
                    let (start, end) = hunk.range(old);
                    fact.positions
                        .iter()
                        .filter(|position| position.old == old && position.file == hunk.file)
                        .any(|position| position.start < end.max(start + 1) && start <= position.end)
                };
                side(gone, true) && side(come, false)
            });
            if same_hunk {
                let words = |fact: &Fact| graph(fact).map(|graph| graph.summary.clone()).unwrap_or_default();
                out.entry(a).or_insert_with(|| {
                    format!(
                        "a new shape of the control flow: points go away here ({}) and other points come in at the same place ({}: {})",
                        words(gone),
                        come.id,
                        words(come)
                    )
                });
                out.entry(b).or_insert_with(|| {
                    format!(
                        "a new shape of the control flow: points come in here ({}) and other points go away at the same place ({}: {})",
                        words(come),
                        gone.id,
                        words(gone)
                    )
                });
            }
        }
    }
    out
}

fn moves(outcome: &StepOutcome) -> BTreeMap<usize, String> {
    // [R104.7-2] The check of a possible move across methods is the map check of design 104
    // (`codemap::derive_moves`), not a compare of the token texts: each node that it is not sure
    // of has its cause.
    let facts = &outcome.report.facts;
    let mut out = BTreeMap::new();
    for (edit, cause) in &outcome.transforms.possible {
        if let Some(fact) = outcome.fact_of.get(*edit).copied().flatten().filter(|fact| *fact < facts.len()) {
            out.entry(fact).or_insert_with(|| cause.clone());
        }
    }
    out
}

/// [R102.4-3] The bodies of a step that Semilla pairs with low confidence: the share of the
/// control-flow points with no pair is above the limit.
fn low_bodies(report: &StepReport) -> BTreeMap<String, String> {
    let Some(flow) = &report.flow else { return BTreeMap::new() };
    flow.pairing
        .iter()
        .filter(|(_, [alone, total])| *total >= LOW_POINTS && alone * LOW_SHARE.1 > total * LOW_SHARE.0)
        .map(|(body, [alone, total])| (body.clone(), format!("a body that Semilla pairs with low confidence: {alone} of the {total} control-flow points of `{body}` have no pair (the limit: more than {} of {})", LOW_SHARE.0, LOW_SHARE.1)))
        .collect()
}

/// [R102.3-1] [R102.4-1] The shape of the control flow of a real edit (design 98): `Ok` with the
/// words when the edit keeps the shape, else `Err` with the cause.
fn shape(fact: &Fact, report: &StepReport) -> Result<String, String> {
    let graph = report.flow.as_ref().and_then(|flow| flow.entries.get(&fact.id));
    let Some(graph) = graph else {
        // No graph part: no body with graph data has the edit.
        return if fact.affected.is_empty() || fact.compare == Compare::CodeEqual {
            Ok("a self-contained edit with no change of the compiled code".into())
        } else {
            Err("no graph data: Semilla is not sure that the edit keeps the shape of the control flow".into())
        };
    };
    let word = graph.word.as_str();
    if word.starts_with("same graph") || word == "no graph change of its own" || word == "no change after the check" {
        return Ok(format!(
            "a self-contained edit that keeps the shape of the control flow ({})",
            graph.line()
        ));
    }
    if word == "same structure" && graph.moved == 0 {
        return Ok(format!(
            "a self-contained edit: the points of the graph pair one to one and only a text changes ({})",
            graph.line()
        ));
    }
    if word != "same structure" && word != "graph changes" {
        return Err(format!(
            "no graph data ({word}): Semilla is not sure that the edit keeps the shape of the control flow"
        ));
    }
    let what = if graph.moved > 0 {
        format!("{} point(s) move", graph.moved)
    } else if graph.added > 0 && graph.removed > 0 {
        format!("{} point(s) go away and {} point(s) come in", graph.removed, graph.added)
    } else if graph.added > 0 {
        format!("{} point(s) come in", graph.added)
    } else if graph.removed > 0 {
        format!("{} point(s) go away", graph.removed)
    } else {
        format!("{} arrow(s) change", graph.arrows)
    };
    Err(format!("a new shape of the control flow: {what} ({})", graph.line()))
}

/// [R102.4-3] The parts of the short form of a graph change (design 98) that are branches, exits,
/// loops, or explicit panics: `−1 branch (`o`)`, `+1 return`. A part with the mark "implicit" is
/// not one of them.
fn shape_points(summary: &str) -> String {
    let words = [
        "branch", "branches", "return", "returns", "loop", "loops", "panic", "panics", "exit", "exits", "await", "awaits",
    ];
    summary
        .split(", ")
        .filter(|part| !part.contains("implicit") && part.split([' ', '(']).nth(1).is_some_and(|word| words.contains(&word)))
        .map(|part| format!("`{part}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// [R102.4-6] True for a type change of the data: the item of the entry (or of a node of it) is a
/// field, a variant, a struct, an enum, or a type alias of a tree. A signature and the value of a
/// constant are not data.
fn data_shape(fact: &Fact, trees: [&Workspace; 2]) -> bool {
    let Some(item) = item_of(fact) else { return false };
    let kinds: Vec<ItemKind> = trees.iter().filter_map(|tree| tree.items.get(item)).map(|found| found.kind).collect();
    kinds.iter().any(|kind| {
        matches!(
            kind,
            ItemKind::Field | ItemKind::Variant | ItemKind::Struct | ItemKind::Enum | ItemKind::Type
        )
    })
}

/// [R102.5-1] The lines of a type change that follow it: the lines of its nodes in other items
/// (each call or use whose only change is the counterpart of the changed declaration, R92.6-1).
fn follow_lines(fact: &Fact, trees: [&Workspace; 2]) -> Vec<Position> {
    let Some(item) = item_of(fact) else { return Vec::new() };
    let inside = |path: &str| path == item || path.starts_with(&format!("{item}::")) || path.starts_with(&format!("{item}."));
    let mut out = Vec::new();
    for position in &fact.positions {
        let tree = trees[usize::from(!position.old)];
        for line in position.start..=position.end {
            if let Some(holder) = innermost(tree, &position.file, line)
                && !inside(&holder.path)
            {
                out.push(Position {
                    file: position.file.clone(),
                    old: position.old,
                    start: line,
                    end: line,
                });
            }
        }
    }
    Position::normal(out)
}

/// The innermost item of a tree that has a line of a file.
fn innermost<'w>(tree: &'w Workspace, file: &str, line: usize) -> Option<&'w semilla_syntax::Item> {
    tree.items
        .values()
        .filter(|item| item.file == file && item.line_start <= line && line <= item.line_end && item.kind != ItemKind::Use)
        .min_by_key(|item| (item.line_end - item.line_start, item.path.len()))
}

/// The statements of the agent whose form holds and that state each place of the entry: a fact
/// of the kind `same` that has the entry fully below it, and a proved claim whose anchor maps a
/// node of the entry.
fn form_source(fact: &Fact, report: &StepReport) -> Option<(String, String)> {
    for id in &fact.source {
        if let Some(agent) = report.agent_facts.iter().find(|agent| &agent.id == id) {
            let partial = agent.partial.iter().any(|part| part.split([' ', ':']).next() == Some(fact.id.as_str()));
            if agent.holds && agent.kind == "same" && !partial {
                return Some((id.clone(), format!("`--same '{}'`", agent.text)));
            }
            continue;
        }
        if let Some(claim) = report.intent_claims.iter().find(|claim| &claim.id == id)
            && claim.result == IntentResult::Proved
        {
            return Some((id.clone(), format!("the claim is proved: {}", claim.text)));
        }
    }
    None
}

/// [R102.3-1] [R102.4-1] [R102.5-1] The state of each entry of the step.
fn states(trees: [&Workspace; 2], outcome: &mut StepOutcome, method: Option<bool>) {
    let ties = ties(&outcome.report);
    let mut moves = moves(outcome);
    for (fact, cause) in swaps(&outcome.report) {
        moves.entry(fact).or_insert(cause);
    }
    let low = low_bodies(&outcome.report);
    let map = outcome.report.ast.clone();
    let node = |number: usize| map.as_ref().and_then(|map| map.entries.get(number.wrapping_sub(1)));
    let sentences = outcome.sentence_templates.clone();
    // [R103.5-1] The entries of the pairs of types that Semilla derives alone (design 103): each
    // node of such an entry follows the field map, so Semilla explains it.
    let derived_pairs: BTreeMap<usize, String> = outcome
        .transforms
        .types
        .iter()
        .filter(|pair| pair.derived && pair.error.is_none())
        .flat_map(|pair| {
            pair.edits
                .iter()
                .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
                .map(move |fact| {
                    (
                        fact,
                        format!(
                            "a pair of types that Semilla derives (`{}` → `{}`): each node follows the field map ({})",
                            pair.old,
                            pair.new,
                            crate::typepair::RULE_ALONE
                        ),
                    )
                })
        })
        .collect();
    let mut found: Vec<EntryState> = Vec::with_capacity(outcome.report.facts.len());
    for (index, fact) in outcome.report.facts.iter().enumerate() {
        let Some(kind) = fact.kind else {
            found.push(EntryState::default());
            continue;
        };
        let derived = |why: String| EntryState {
            state: State::Derived,
            by: "Semilla".into(),
            why,
            ..Default::default()
        };
        let remaining = |why: String| EntryState {
            state: State::Remaining,
            by: "Semilla".into(),
            why,
            ..Default::default()
        };
        let item = item_of(fact).map(str::to_string);
        let tie = item.as_ref().and_then(|item| ties.iter().find(|tie| tie.items.contains(item)));
        let mut state = if let Some((id, why)) = form_source(fact, &outcome.report) {
            EntryState {
                state: State::Form,
                by: id,
                why,
                ..Default::default()
            }
        } else if let Some(why) = derived_pairs.get(&index) {
            derived(why.clone())
        } else if let Some(tie) = tie.filter(|_| kind != EntryKind::SameCode && !fact.syntax_only) {
            // [R102.4-2] A tie: each candidate with its statement.
            EntryState {
                state: State::Remaining,
                by: "Semilla".into(),
                why: format!("a tie: {} candidates for one pair, and no statement decides it", tie.candidates.len()),
                hints: tie.candidates.clone(),
                ..Default::default()
            }
        } else if kind == EntryKind::NotMapped {
            remaining("not mapped: the alignment gives no unique answer (R90.6-1)".into())
        } else if fact.no_edit() {
            derived("compiled code that changes with no edit at its place: no changed line of its own (R92.4-1)".into())
        } else if fact.build_code_change || fact.category == Category::BuildCode {
            remaining("a change of build code: Semilla does not see what it changes".into())
        } else if matches!(kind, EntryKind::Extract | EntryKind::Inline | EntryKind::Reorder) {
            match &fact.order {
                Some(cause) => remaining(format!(
                    "a new shape of the control flow: a {} whose order can matter ({cause})",
                    kind.name()
                )),
                None => derived(format!("a {} whose check holds", kind.name())),
            }
        } else if kind == EntryKind::SameCode {
            derived("same code".into())
        } else if matches!(kind, EntryKind::Rename | EntryKind::Move) {
            // [R104.3-4] A pair that Semilla derives alone names the command that refuses it.
            let paths: Vec<&str> = fact.description.split('`').skip(1).step_by(2).collect();
            let refuse = match (fact.part.as_str(), fact.source.is_empty(), paths.as_slice()) {
                ("identity", true, [old, new, ..]) => format!(
                    "; to refuse it: `semilla pair refuse {old} {new} --reason '…'` ({})",
                    crate::identity::RULE_REFUSED
                ),
                _ => String::new(),
            };
            derived(format!("a {} whose check holds, with each use{refuse}", kind.name()))
        } else if fact.syntax_only
            && (matches!(fact.category, Category::Semantics | Category::Text) || (fact.category == Category::Macro && kind == EntryKind::Replace))
        {
            // [R102.4-3] Code with no MIR element (code that no checked configuration compiles, a
            // changed macro definition): Semilla has no compiled code to check its shape.
            remaining(format!(
                "no compiled code: Semilla cannot check the shape of the control flow ({} with no MIR element)",
                fact.category.name()
            ))
        } else if fact.syntax_only {
            // [R102.5-1] A `use` line whose names follow the uses of another entry (R79.3-5).
            let uses: Vec<&semilla_core::AstEntry> = fact.nodes.iter().filter_map(|number| node(*number)).collect();
            if fact.category == Category::Import && !uses.is_empty() && uses.iter().all(|entry| entry.rule == "R79.3-5") {
                let by = uses
                    .iter()
                    .map(|entry| entry.by.as_str())
                    .find(|by| !by.is_empty())
                    .unwrap_or("the uses of its names")
                    .to_string();
                EntryState {
                    state: State::Follows,
                    by: "the uses of its names".into(),
                    why: format!("a `use` line that changes only because other entries add or remove the uses of its names ({by})"),
                    ..Default::default()
                }
            } else {
                derived(format!("syntax only: no MIR element ({})", fact.category.name()))
            }
        } else if let Some(cause) = moves.get(&index) {
            // [R104.7-2] The hint: the statement of the map, after the gate of R87.1-1.
            let mut state = remaining(cause.clone());
            let names: Vec<&str> = cause.split('`').skip(1).step_by(2).collect();
            if let Some(template) = outcome
                .report
                .notes
                .iter()
                .filter(|note| {
                    note.starts_with("the statement of the candidate") && note.contains("template: `") && names.iter().all(|name| note.contains(name))
                })
                .find_map(|note| {
                    note.split_once("template: `")
                        .and_then(|(_, rest)| rest.rsplit_once('`'))
                        .map(|(text, _)| text.to_string())
                })
            {
                state.hints.push(format!("the map of code: `{template}`"));
            }
            state
        } else if kind == EntryKind::TypeChange && data_shape(fact, trees) {
            // [R102.4-6] A new shape of the data (a field, a variant, the members of a type, a type
            // alias): the agent states it (draft 5: `#[relation]`). (Decided by Claude.)
            remaining("a new shape of the data: a field, a variant, or the members of a type change; Semilla does not derive the relation of the old and the new values".into())
        } else if kind == EntryKind::TypeChange {
            let mut state = derived("a changed declaration; each use whose only change is the counterpart follows it".into());
            state.follows = follow_lines(fact, trees);
            state
        } else if matches!(kind, EntryKind::Add | EntryKind::Delete) {
            let whole = fact.at.as_ref().is_none_or(|at| at.path.is_empty());
            let low_body = (!whole).then(|| fact.affected.iter().find_map(|body| low.get(body))).flatten();
            // [R102.4-3] An added or a removed statement that brings or takes a branch, an exit, a
            // loop, or an explicit panic changes the shape of the control flow (draft 5: an early
            // return is a statement of the agent). (Decided by Claude.)
            let exits = (!whole)
                .then(|| {
                    outcome
                        .report
                        .flow
                        .as_ref()
                        .and_then(|flow| flow.entries.get(&fact.id))
                        .map(|graph| shape_points(&graph.summary))
                })
                .flatten()
                .filter(|words| !words.is_empty());
            match (low_body, exits) {
                (Some(cause), _) => remaining(cause.clone()),
                (None, Some(words)) => remaining(format!(
                    "a new shape of the control flow: the {} statement {} {words}",
                    if kind == EntryKind::Add { "added" } else { "removed" },
                    if kind == EntryKind::Add { "brings" } else { "takes" }
                )),
                (None, None) => derived(format!(
                    "{} with no partner: {}",
                    if kind == EntryKind::Add { "added code" } else { "removed code" },
                    reach(fact, &outcome.report)
                )),
            }
        } else {
            // A real edit of existing code: a self-contained edit keeps the shape.
            match fact.affected.iter().find_map(|body| low.get(body)) {
                Some(cause) => remaining(cause.clone()),
                None => match shape(fact, &outcome.report) {
                    Ok(why) => derived(why),
                    Err(cause) => remaining(cause),
                },
            }
        };
        // [R106.2-3] A false statement that names the item: the entry is a part of the rest.
        if matches!(state.state, State::Derived | State::Follows)
            && let Some(item) = item_of(fact)
        {
            // A false statement has no places: its text names the items (`extract A B,C`).
            let names = |agent: &semilla_core::report::AgentFact| {
                agent.places.iter().any(|place| place == item || place.starts_with(&format!("{item}/")))
                    || agent.scope_items.iter().any(|path| path == item)
                    || agent.text.split([' ', ',', '`']).any(|word| word == item)
            };
            state.false_statement = outcome
                .report
                .agent_facts
                .iter()
                .find(|agent| !agent.holds && agent.kind != "change" && names(agent))
                .map(|agent| agent.id.clone())
                .unwrap_or_default();
        }
        if state.state == State::Remaining {
            state.nearest = nearest(fact, &outcome.report);
            if state.hints.is_empty() {
                state.hints = hints(fact, &outcome.report, &sentences, node, method, trees[1]);
            }
        }
        found.push(state);
    }
    for (fact, state) in outcome.report.facts.iter_mut().zip(found) {
        if fact.kind.is_some() {
            fact.state = Some(state);
        }
    }
}

/// Who reaches an added or a removed entry (the check of its entry, R92.3-1), in a few words.
fn reach(fact: &Fact, report: &StepReport) -> String {
    if let Some((_, rest)) = fact
        .check
        .split_once("; ")
        .filter(|_| fact.check.contains("reached") || fact.check.contains("who reaches"))
    {
        return rest.to_string();
    }
    let item = item_of(fact).unwrap_or("");
    let readers: Vec<&str> = report
        .facts
        .iter()
        .filter(|other| other.id != fact.id && other.through.contains_key(item))
        .map(|other| other.id.as_str())
        .collect();
    match (fact.nodes.is_empty(), readers.is_empty()) {
        (_, false) => format!("the entries {} name it", readers.join(", ")),
        _ if fact.at.as_ref().is_some_and(|at| !at.path.is_empty()) => format!("a part of `{item}`"),
        _ if item.is_empty() => format!("the file `{}`", fact.file.as_deref().unwrap_or("")),
        _ => format!("the item `{item}`"),
    }
}

/// [R102.7-1] The nearest statement of an entry that no statement explains, and the cause of its
/// miss (R97.5-1): a statement that names the item of the entry, else the words "no statement".
fn nearest(fact: &Fact, report: &StepReport) -> String {
    let Some(item) = item_of(fact) else { return String::new() };
    for agent in &report.agent_facts {
        let names = agent.places.iter().any(|place| place == item || place.starts_with(&format!("{item}/")))
            || agent.scope_items.iter().any(|path| path == item);
        if !names {
            continue;
        }
        let cause = if agent.kind == "change" {
            "a sentence of this scope: the line is outside its scope, or a narrower statement has it".to_string()
        } else if !agent.holds {
            format!("the statement is false: {}", agent.result)
        } else {
            "the statement has no site at this edit (each site must have exactly the edit of the statement, R97.5-1)".to_string()
        };
        return format!("{} `--{} '{}'`: {cause}", agent.id, agent.kind, agent.text);
    }
    for claim in &report.intent_claims {
        if claim.text.contains(item) && claim.result != IntentResult::Proved {
            return format!(
                "{} `{}`: {} (a claim that is not proved does not state the entry)",
                claim.id,
                claim.text,
                claim.result.word()
            );
        }
    }
    String::new()
}

/// [R102.7-2] The statements that explain an entry, each one checked: the template of a node
/// that is not mapped (R79.5-1, R87.1-1), the template of the closure form (R97.8-1), and the
/// sentence on the item (after the gate of R87.1-1).
fn hints<'m>(
    fact: &Fact,
    report: &StepReport,
    sentences: &BTreeMap<String, Result<String, String>>,
    node: impl Fn(usize) -> Option<&'m semilla_core::AstEntry>,
    form: Option<bool>,
    after: &Workspace,
) -> Vec<String> {
    let mut out = Vec::new();
    // [R107.4-1] `Some(true)`: the method form; `Some(false)`: the attribute form; `None`: the
    // options of the command (a step with only options).
    let (method, attribute) = (form == Some(true), form == Some(false));
    // [R102.7-2] The option of the line of the gap list of the entry (design 54.4, R71.3-1): a
    // `rewrite` of the concrete pattern, or the two forms of an edit that the check did not decide.
    for gap in report.gaps.iter().filter(|gap| gap.facts.contains(&fact.id)) {
        let others = if gap.places.len() > 1 {
            format!(" (one statement for {} places: {})", gap.places.len(), gap.facts.join(", "))
        } else {
            String::new()
        };
        let text = format!("{}{others}", gap.suggestion());
        if !out.contains(&text) {
            out.push(text);
        }
    }
    for entry in fact.nodes.iter().filter_map(|number| node(*number)) {
        if entry.template.starts_with("#[") && !out.iter().any(|known: &String| known.contains(&entry.template)) {
            out.push(format!("`{}`", entry.template));
        }
    }
    if let Some(template) = fact.template.as_ref().and_then(|text| text.strip_prefix("template: ")) {
        out.push(template.to_string());
    }
    match item_of(fact).and_then(|item| sentences.get(item)) {
        // [R107.4-1] The sentence in the form of the file.
        Some(Ok(_)) if method => out.push(format!(
            "`{}` (a sentence: stated, not checked)",
            method_sentence(item_of(fact).unwrap_or_default(), true, after)
        )),
        Some(Ok(template)) => out.push(format!("`{template}` (a sentence: stated, not checked)")),
        Some(Err(_)) | None => {
            let target = item_of(fact).map(str::to_string).or_else(|| fact.file.clone()).unwrap_or_default();
            if !target.is_empty() && method {
                out.push(format!("`{}` (a sentence: stated, not checked)", method_sentence(&target, false, after)));
            } else if !target.is_empty() && attribute {
                // [R107.4-1] The attribute form: the thing as a string (R105.3-8).
                out.push(format!(
                    "`#[change({target:?}, reason = \"…\")] fn {}_sentence() {{}}` (a sentence: stated, not checked)",
                    function_word(&target)
                ));
            } else if !target.is_empty() {
                out.push(format!(
                    "--change '{}=…' (a sentence: stated, not checked)",
                    target.replace('\'', "'\\''")
                ));
            }
        }
    }
    out
}

/// [R107.4-1] True if the hints of a step are in the method form: the step has no intent file,
/// or a file of the method form. A step whose files are all of the attribute form gets the
/// attribute form. (Decided by Claude.)
pub(crate) fn method_hints(step: &semilla_core::Step) -> Option<bool> {
    Some(step.agent.intent.is_empty() || step.agent.intent.iter().any(|file| semilla_intent::methods::is_method_form(&file.text)))
}

/// [R107.4-1] A function name from the last part of a thing (`shop::Cart.limit` gives `limit`).
fn function_word(target: &str) -> String {
    let last = target
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
        .find(|part| !part.is_empty())
        .unwrap_or("thing");
    let word: String = last.chars().map(|c| c.to_ascii_lowercase()).collect();
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        format!("n{word}")
    } else {
        word
    }
}

/// [R107.4-1] The sentence on a thing in the method form. A free function, a constant, or a
/// static of a module with no generic part, whose attribute sentence passed the check of the
/// intent files (`checked`), is a path argument (`s.changed(after::shop::f, "…")`); each other
/// thing is a string (`s.changed("shop::Cart", "…")`: the item path of the syntax tree or the
/// file, R105.3-8), so the printed call always passes the check.
pub(crate) fn method_sentence(target: &str, checked: bool, after: &Workspace) -> String {
    let parent_is_module = |path: &str| match path.rsplit_once("::") {
        Some((parent, _)) => !parent.contains("::") || after.items.get(parent).is_some_and(|item| item.kind == ItemKind::Mod),
        None => false,
    };
    let value = checked
        && !target.contains(['<', '>', ' ', '#', '{', '/', '.'])
        && parent_is_module(target)
        && after.items.get(target).is_some_and(|item| {
            // No generic parameter: the value path needs no type argument.
            let name = target.rsplit("::").next().unwrap_or(target);
            matches!(item.kind, ItemKind::Fn | ItemKind::Const | ItemKind::Static)
                && !item.signature.contains(&format!("{name}<"))
                && !item.signature.contains("impl ")
                && !item.signature.contains(" where ")
        });
    if value {
        format!("s.changed(after::{target}, \"…\");")
    } else {
        format!("s.changed({target:?}, \"…\");")
    }
}

/// [R102.6-1] The sentences of the step: each `change` fact of the agent that holds (an option
/// `--change`, or `#[change(SCOPE, reason = "…")]` of an intent file), and each claim that is
/// not proved (its anchors). The lines of a scope: each item of the scope and its members (a type
/// with its impl blocks), each file of the scope in full.
fn sentences(trees: [&Workspace; 2], report: &StepReport) -> Vec<Sentence> {
    let mut out = Vec::new();
    for agent in report.agent_facts.iter().filter(|agent| agent.kind == "change" && agent.holds) {
        let mut lines: Vec<Position> = Vec::new();
        for (side, tree) in trees.iter().enumerate() {
            let old = side == 0;
            let mut roots: Vec<&semilla_syntax::Item> = agent.scope_items.iter().filter_map(|path| tree.items.get(path)).collect();
            // A type with its members: its impl blocks and their items in its module.
            let mut more: Vec<&semilla_syntax::Item> = Vec::new();
            for root in roots
                .iter()
                .filter(|root| matches!(root.kind, ItemKind::Struct | ItemKind::Enum | ItemKind::Trait))
            {
                let Some((module, name)) = root.path.rsplit_once("::") else { continue };
                let heads = [
                    format!("{module}::impl {name}"),
                    format!("{module}::impl <{name} as "),
                    format!("{module}::<{name} as "),
                    format!("{module}::{name}::"),
                ];
                more.extend(
                    tree.items
                        .values()
                        .filter(|item| heads.iter().any(|head| item.path == *head || item.path.starts_with(head.as_str()))),
                );
            }
            roots.extend(more);
            for item in roots {
                lines.push(Position {
                    file: item.file.clone(),
                    old,
                    start: item.line_start,
                    end: item.line_end,
                });
                // A module with a file: the full file.
                if item.kind == ItemKind::Mod
                    && let Some(file) = tree.module_files.get(&item.path)
                {
                    let count = tree.rust_files.get(file).map_or(0, |text| text.lines().count());
                    lines.push(Position {
                        file: file.clone(),
                        old,
                        start: 1,
                        end: count.max(1),
                    });
                }
            }
            for file in &agent.scope_files {
                let text = tree.rust_files.get(file).or_else(|| tree.other_files.get(file));
                if let Some(text) = text {
                    lines.push(Position {
                        file: file.clone(),
                        old,
                        start: 1,
                        end: text.lines().count().max(1),
                    });
                } else if tree.files.contains_key(file) {
                    // A file with no text (a binary file): its changed lines are in no hunk.
                    lines.push(Position {
                        file: file.clone(),
                        old,
                        start: 1,
                        end: 1,
                    });
                }
            }
        }
        out.push(Sentence {
            id: agent.id.clone(),
            scope: agent.text.replace('`', ""),
            text: agent.sentences.join("; "),
            lines: Position::normal(lines),
        });
    }
    // A claim that is not proved: stated, not checked. Its scope is the positions of the entries
    // whose nodes its anchors map.
    for claim in report
        .intent_claims
        .iter()
        .filter(|claim| matches!(claim.result, IntentResult::Claimed | IntentResult::Pending))
    {
        let Some(map) = &report.ast else { continue };
        let entries: BTreeSet<&str> = map
            .entries
            .iter()
            .filter(|entry| entry.state == AstState::Claim && entry.by.split(", ").any(|id| id == claim.id))
            .map(|entry| entry.entry.as_str())
            .collect();
        let lines: Vec<Position> = report
            .facts
            .iter()
            .filter(|fact| entries.contains(fact.id.as_str()))
            .flat_map(|fact| fact.positions.iter().cloned())
            .collect();
        if !lines.is_empty() {
            out.push(Sentence {
                id: claim.id.clone(),
                scope: claim.text.clone(),
                text: format!("a claim that is {}", claim.result.word()),
                lines: Position::normal(lines),
            });
        }
    }
    out
}

/// One line of the walk of a file: the old line, the new line, or a line of the two trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walk {
    Old(usize),
    New(usize),
    Both(usize, usize),
}

/// [R102.7-1] The hunks of the remaining diff: for each file, the walk of the old and the new
/// lines with the changed lines of the step; a remaining line is a line of the diff; an explained
/// added line is a line of context, and an explained removed line goes (the explained edits are
/// in place). The hunks have three lines of context, by file, with the item of each hunk.
fn hunks(trees: [&Workspace; 2], report: &StepReport, explained: &Explained) -> Vec<RemainingHunk> {
    let mut files: BTreeMap<&str, [BTreeMap<usize, &semilla_core::explain::Line>; 2]> = BTreeMap::new();
    for line in &explained.lines {
        files.entry(line.file.as_str()).or_default()[usize::from(!line.old)].insert(line.line, line);
    }
    let text = |tree: &Workspace, file: &str| -> Vec<String> {
        tree.rust_files
            .get(file)
            .or_else(|| tree.other_files.get(file))
            .map(|text| text.lines().map(str::to_string).collect())
            .unwrap_or_default()
    };
    let states: BTreeMap<&str, &Fact> = report.facts.iter().map(|fact| (fact.id.as_str(), fact)).collect();
    let mut out = Vec::new();
    for (file, sides) in files {
        if !sides.iter().any(|side| side.values().any(|line| line.group == Group::Remaining)) {
            continue;
        }
        let (old, new) = (text(trees[0], file), text(trees[1], file));
        let (count_old, count_new) = (
            old.len().max(sides[0].keys().last().copied().unwrap_or(0)),
            new.len().max(sides[1].keys().last().copied().unwrap_or(0)),
        );
        let mut walk: Vec<Walk> = Vec::new();
        let (mut i, mut j) = (1, 1);
        while i <= count_old || j <= count_new {
            if i <= count_old && sides[0].contains_key(&i) {
                walk.push(Walk::Old(i));
                i += 1;
            } else if j <= count_new && sides[1].contains_key(&j) {
                walk.push(Walk::New(j));
                j += 1;
            } else if i <= count_old && j <= count_new {
                walk.push(Walk::Both(i, j));
                i += 1;
                j += 1;
            } else if i <= count_old {
                walk.push(Walk::Old(i));
                i += 1;
            } else {
                walk.push(Walk::New(j));
                j += 1;
            }
        }
        // The lines of the remaining diff: an explained removed line goes.
        let remaining = |step: &Walk| match step {
            Walk::Old(line) => sides[0].get(line).is_some_and(|found| found.group == Group::Remaining),
            Walk::New(line) => sides[1].get(line).is_some_and(|found| found.group == Group::Remaining),
            Walk::Both(..) => false,
        };
        let shown: Vec<Walk> = walk
            .into_iter()
            .filter(|step| !matches!(step, Walk::Old(line) if !sides[0].get(line).is_some_and(|found| found.group == Group::Remaining)))
            .collect();
        let marks: Vec<bool> = shown.iter().map(&remaining).collect();
        let mut at = 0;
        while at < shown.len() {
            if !marks[at] {
                at += 1;
                continue;
            }
            let start = at.saturating_sub(CONTEXT);
            let mut end = at;
            let mut last = at;
            while end < shown.len() && end <= last + 2 * CONTEXT {
                if marks[end] {
                    last = end;
                }
                end += 1;
            }
            let end = (last + CONTEXT + 1).min(shown.len());
            let mut lines = Vec::new();
            let (mut old_start, mut new_start) = (None, None);
            let (mut old_count, mut new_count) = (0, 0);
            let mut entries: Vec<String> = Vec::new();
            let mut changed = 0;
            let mut first_line: Option<(bool, usize)> = None;
            // The line number of the new tree before the first line, for a hunk of old lines only.
            let mut new_before = 0;
            let mut old_before = 0;
            for step in &shown[..start] {
                match step {
                    Walk::Both(a, b) => {
                        old_before = *a;
                        new_before = *b;
                    }
                    Walk::New(b) => new_before = *b,
                    Walk::Old(a) => old_before = *a,
                }
            }
            for (offset, step) in shown[start..end].iter().enumerate() {
                let is_remaining = marks[start + offset];
                match step {
                    Walk::Both(a, b) => {
                        old_start.get_or_insert(*a);
                        new_start.get_or_insert(*b);
                        old_count += 1;
                        new_count += 1;
                        lines.push(format!(" {}", new.get(b - 1).map(String::as_str).unwrap_or("")));
                    }
                    Walk::Old(a) => {
                        old_start.get_or_insert(*a);
                        old_count += 1;
                        lines.push(format!("-{}", old.get(a - 1).map(String::as_str).unwrap_or("")));
                    }
                    Walk::New(b) if is_remaining => {
                        new_start.get_or_insert(*b);
                        new_count += 1;
                        lines.push(format!("+{}", new.get(b - 1).map(String::as_str).unwrap_or("")));
                    }
                    Walk::New(b) => {
                        // An explained added line is context: the explained edit is in place.
                        new_start.get_or_insert(*b);
                        new_count += 1;
                        old_count += 1;
                        lines.push(format!(" {}", new.get(b - 1).map(String::as_str).unwrap_or("")));
                    }
                }
                if is_remaining {
                    changed += 1;
                    let (old_side, line) = match step {
                        Walk::Old(a) => (true, *a),
                        Walk::New(b) => (false, *b),
                        Walk::Both(_, b) => (false, *b),
                    };
                    first_line.get_or_insert((old_side, line));
                    let found = sides[usize::from(!old_side)].get(&line);
                    if let Some(by) = found.map(|found| found.by.clone()).filter(|by| !by.is_empty())
                        && !entries.contains(&by)
                    {
                        entries.push(by);
                    }
                }
            }
            let part = |start: Option<usize>, before: usize, count: usize| {
                let start = if count == 0 { before } else { start.unwrap_or(before) };
                if count == 1 { start.to_string() } else { format!("{start},{count}") }
            };
            let header = format!(
                "@@ -{} +{} @@",
                part(old_start, old_before, old_count),
                part(new_start, new_before, new_count)
            );
            let item = first_line
                .and_then(|(old_side, line)| innermost(trees[usize::from(!old_side)], file, line))
                .map(|item| item.path.clone())
                .unwrap_or_default();
            let mut causes: Vec<String> = Vec::new();
            let mut hints: Vec<String> = Vec::new();
            let mut nearest = String::new();
            for id in &entries {
                let Some(state) = states.get(id.as_str()).and_then(|fact| fact.state.as_ref()) else {
                    continue;
                };
                if !causes.contains(&state.why) {
                    causes.push(state.why.clone());
                }
                for hint in &state.hints {
                    if !hints.contains(hint) {
                        hints.push(hint.clone());
                    }
                }
                if nearest.is_empty() {
                    nearest = state.nearest.clone();
                }
            }
            let cause = if causes.is_empty() {
                "no entry of the step has these lines (a defect of Semilla: the cover check of design 55.4)".to_string()
            } else {
                causes.join("; ")
            };
            out.push(RemainingHunk {
                file: file.to_string(),
                item,
                header,
                lines,
                changed,
                entries,
                cause,
                nearest,
                hints,
            });
            at = end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use semilla_core::report::{EntryGraph, FlowReport};

    fn outcome(facts: Vec<Fact>, flow: FlowReport) -> StepOutcome {
        let report = StepReport {
            facts,
            flow: Some(flow),
            ..Default::default()
        };
        StepOutcome {
            report,
            edits: Vec::new(),
            owners: Vec::new(),
            fact_of: Vec::new(),
            renames: Default::default(),
            bodies: Vec::new(),
            identity_reason: None,
            stated_causes: Default::default(),
            selections: Vec::new(),
            node_pairs: Default::default(),
            verdicts: Default::default(),
            intent_answers: None,
            explained: Default::default(),
            not_mapped: Default::default(),
            templates: Default::default(),
            transforms: Default::default(),
            flow_changes: Vec::new(),
            sentence_templates: Default::default(),
            edit_lines: Default::default(),
            pair_gates: Vec::new(),
        }
    }

    fn entry(id: &str, kind: EntryKind, body: &str) -> Fact {
        Fact {
            id: id.into(),
            kind: Some(kind),
            at: Some(semilla_core::Anchor::item(body)),
            nodes: vec![1],
            positions: vec![Position {
                file: "src/lib.rs".into(),
                old: false,
                start: 2,
                end: 2,
            }],
            affected: vec![body.to_string()],
            ..Default::default()
        }
    }

    fn state_of(outcome: &StepOutcome, id: &str) -> EntryState {
        outcome
            .report
            .facts
            .iter()
            .find(|fact| fact.id == id)
            .and_then(|fact| fact.state.clone())
            .expect("a state")
    }

    // rule+ R102.4-1
    // rule- R102.4-1
    // rule+ R102.4-3
    #[test]
    fn a_node_that_is_not_mapped_and_a_new_shape_stay_in_the_remaining_diff() {
        let graph = |word: &str, added: usize, removed: usize, moved: usize| EntryGraph {
            word: word.into(),
            summary: "a change".into(),
            changes: 1,
            added,
            removed,
            moved,
            ..Default::default()
        };
        let mut flow = FlowReport::default();
        flow.entries.insert("f2".into(), graph("same structure", 0, 0, 0));
        flow.entries.insert("f3".into(), graph("graph changes", 1, 1, 0));
        flow.entries.insert("f4".into(), graph("same structure", 0, 0, 1));
        let trees = [&Workspace::default(), &Workspace::default()];
        let mut found = outcome(
            vec![
                entry("f1", EntryKind::NotMapped, "demo::a"),
                entry("f2", EntryKind::Replace, "demo::b"),
                entry("f3", EntryKind::Replace, "demo::c"),
                entry("f4", EntryKind::Replace, "demo::d"),
                entry("f5", EntryKind::SameCode, "demo::e"),
            ],
            flow,
        );
        states(trees, &mut found, None);
        // R102.4-1 (positive): "not mapped" is remaining; (negative): "same code" is derived.
        assert_eq!(state_of(&found, "f1").state, State::Remaining);
        assert!(state_of(&found, "f1").why.starts_with("not mapped"));
        assert_eq!(state_of(&found, "f5").state, State::Derived);
        // R102.4-3: one to one with a changed text keeps the shape; points that go and come, and
        // a point that moves, are a new shape.
        assert_eq!(state_of(&found, "f2").state, State::Derived);
        assert!(
            state_of(&found, "f3").why.contains("1 point(s) go away and 1 point(s) come in"),
            "{:?}",
            state_of(&found, "f3")
        );
        assert!(state_of(&found, "f4").why.contains("1 point(s) move"));
        // Each remaining entry has a statement that explains it.
        assert!(state_of(&found, "f3").hints.iter().any(|hint| hint.starts_with("--change 'demo::c=…'")));
    }

    // rule+ R102.4-5
    // rule- R102.4-5
    #[test]
    fn a_body_with_many_points_with_no_pair_is_paired_with_low_confidence() {
        let mut flow = FlowReport::default();
        flow.entries.insert(
            "f1".into(),
            EntryGraph {
                word: "same structure".into(),
                summary: "1 changed condition".into(),
                changes: 1,
                ..Default::default()
            },
        );
        flow.entries.insert(
            "f2".into(),
            EntryGraph {
                word: "same structure".into(),
                summary: "1 changed condition".into(),
                changes: 1,
                ..Default::default()
            },
        );
        // 9 of 16 points with no pair: above the limit; 3 of 16: below it.
        flow.pairing.insert("demo::low".into(), [9, 16]);
        flow.pairing.insert("demo::high".into(), [3, 16]);
        let trees = [&Workspace::default(), &Workspace::default()];
        let mut found = outcome(
            vec![
                entry("f1", EntryKind::Replace, "demo::low"),
                entry("f2", EntryKind::Replace, "demo::high"),
            ],
            flow,
        );
        states(trees, &mut found, None);
        assert_eq!(state_of(&found, "f1").state, State::Remaining);
        assert!(
            state_of(&found, "f1")
                .why
                .starts_with("a body that Semilla pairs with low confidence: 9 of the 16")
        );
        assert_eq!(state_of(&found, "f2").state, State::Derived);
        // A small body is no case of the rule.
        let mut small = FlowReport::default();
        small.pairing.insert("demo::low".into(), [3, 4]);
        assert!(
            low_bodies(&StepReport {
                flow: Some(small),
                ..Default::default()
            })
            .is_empty()
        );
    }

    // rule+ R102.7-2
    // rule- R102.7-2
    #[test]
    fn a_statement_of_the_remaining_diff_is_a_checked_template_else_the_option() {
        let fact = entry("f1", EntryKind::Replace, "demo::a");
        let mut sentences = BTreeMap::new();
        sentences.insert(
            "demo::a".to_string(),
            Ok("#[change(demo::a, reason = \"…\")] fn a_sentence() {}".to_string()),
        );
        let report = StepReport::default();
        // Positive: the template that the gate accepts.
        assert_eq!(
            hints(&fact, &report, &sentences, |_| None, None, &Workspace::default()),
            ["`#[change(demo::a, reason = \"…\")] fn a_sentence() {}` (a sentence: stated, not checked)"]
        );
        // Negative: a template that the gate rejects is not printed; the option is.
        sentences.insert("demo::a".to_string(), Err("error[E0425]".to_string()));
        assert_eq!(
            hints(&fact, &report, &sentences, |_| None, None, &Workspace::default()),
            ["--change 'demo::a=…' (a sentence: stated, not checked)"]
        );
    }
}
