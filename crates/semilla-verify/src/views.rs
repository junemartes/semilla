//! The views that the UI and the CLI show: the flow views, the workspace graph, the source texts,
//! and the text report.

use std::collections::BTreeMap;

use semilla_core::report::TagGroup;
use semilla_core::view::{FlowGraph, Status, WorkspaceGraph};
use semilla_core::{ClaimStatus, StepReport, text};

/// The most symbols of the "through:" line of a fact (design 44).
const THROUGH_LIMIT: usize = 3;

use semilla_syntax::{Edit, EditKind, Workspace};

use crate::StepOutcome;

mod factlines;
mod factlist;
mod fit;
mod netmap;
mod report;

use factlines::FactLines;
use factlist::FactList;
pub use fit::fit_line;
pub use netmap::{FlowInputs, NetMap, Sources};
use report::StepWriter;

fn edit_status(kind: EditKind, covered: bool) -> Status {
    if !covered {
        return Status::Uncovered;
    }
    match kind {
        EditKind::ItemAdded | EditKind::Inserted | EditKind::FileAdded => Status::Added,
        EditKind::ItemRemoved | EditKind::Deleted | EditKind::FileRemoved => Status::Removed,
        EditKind::Moved => Status::Moved,
        _ => Status::Changed,
    }
}

/// Builds a flow view for each changed function.
pub fn flows(outcomes: &[StepOutcome], after: &Workspace) -> Vec<FlowGraph> {
    flow_inputs(outcomes)
        .into_iter()
        .filter_map(|(item, (statuses, removed))| {
            after
                .items
                .get(&item)
                .and_then(|item| semilla_syntax::flow::flow_view(item, &statuses, removed))
        })
        .collect()
}

/// The inputs of the flow views: for each changed function, the status of each changed path and
/// the number of removed statements.
#[must_use]
pub fn flow_inputs(outcomes: &[StepOutcome]) -> BTreeMap<String, (BTreeMap<String, Status>, usize)> {
    let mut per_item: BTreeMap<String, (BTreeMap<String, Status>, usize)> = BTreeMap::new();
    for outcome in outcomes {
        for (index, edit) in outcome.edits.iter().enumerate() {
            let covered = outcome.owners[index].is_some() || fact_id(outcome, index).is_some();
            if edit.kind == EditKind::Deleted {
                if let Some(anchor) = &edit.before {
                    per_item.entry(anchor.item.clone()).or_default().1 += 1;
                }
                continue;
            }
            let Some(anchor) = &edit.after else { continue };
            if anchor.path.is_empty() {
                continue;
            }
            let path: Vec<String> = anchor.path.iter().map(std::string::ToString::to_string).collect();
            per_item
                .entry(anchor.item.clone())
                .or_default()
                .0
                .insert(path.join("/"), edit_status(edit.kind, covered));
        }
    }
    per_item
}

/// Builds the workspace graph of the "after" side, with the statuses of the change set.
pub fn graph(outcomes: &[StepOutcome], after: &Workspace) -> WorkspaceGraph {
    let mut statuses: BTreeMap<String, Status> = BTreeMap::new();
    let mut changes: BTreeMap<String, usize> = BTreeMap::new();
    for outcome in outcomes {
        for (index, edit) in outcome.edits.iter().enumerate() {
            let Some(item) = edit.item() else { continue };
            *changes.entry(item.to_string()).or_default() += 1;
            let status = edit_status(edit.kind, outcome.owners[index].is_some() || fact_id(outcome, index).is_some());
            let status = if edit.anchor().is_some_and(|a| !a.path.is_empty()) && status != Status::Uncovered {
                Status::Changed
            } else {
                status
            };
            let entry = statuses.entry(item.to_string()).or_insert(status);
            if status == Status::Uncovered {
                *entry = status;
            }
        }
    }
    semilla_syntax::graph::workspace_graph(after, &statuses, &changes)
}

/// The source texts of the changed anchors, before and after.
pub fn sources(outcomes: &[StepOutcome], before: &Workspace, after: &Workspace) -> BTreeMap<String, (Option<String>, Option<String>)> {
    sources_of(&outcomes.iter().flat_map(|outcome| &outcome.edits).collect::<Vec<_>>(), before, after)
}

fn sources_of(edits: &[&Edit], before: &Workspace, after: &Workspace) -> BTreeMap<String, (Option<String>, Option<String>)> {
    let mut map = BTreeMap::new();
    {
        for edit in edits {
            let key = edit
                .anchor()
                .map(std::string::ToString::to_string)
                .or_else(|| edit.file.clone())
                .unwrap_or_default();
            // An item-level change (docs, signature, members): the whole item on both sides, so that
            // both sides have the same form.
            if let Some(anchor) = edit.anchor().filter(|a| a.path.is_empty()) {
                let old = edit.before.as_ref().and_then(|a| before.items.get(&a.item)).map(|i| i.source.clone());
                let new = edit.after.as_ref().and_then(|a| after.items.get(&a.item)).map(|i| i.source.clone());
                map.insert(anchor.to_string(), (old, new));
                continue;
            }
            let entry = map.entry(key).or_insert((None, None));
            if entry.0.is_none() {
                entry.0 = edit.source_before.clone().or_else(|| edit.text_before.clone());
            }
            entry.1 = edit.source_after.clone().or_else(|| edit.text_after.clone());
        }
    }
    // The full source of each changed function, for the flow views. Unchanged functions are not
    // in the map.
    let changed: std::collections::BTreeSet<String> = edits.iter().filter_map(|e| e.item().map(str::to_string)).collect();
    for item in after
        .items
        .values()
        .filter(|i| i.kind == semilla_syntax::ItemKind::Fn && changed.contains(&i.path))
    {
        let entry = map.entry(item.path.clone()).or_insert((None, None));
        entry.1 = Some(item.source.clone());
        if entry.0.is_none() {
            entry.0 = before.items.get(&item.path).map(|i| i.source.clone());
        }
    }
    map.retain(|_, (old, new)| old != new);
    map
}

/// The ID of the fact that owns an edit, if any.
fn fact_id(outcome: &StepOutcome, index: usize) -> Option<String> {
    let fact = outcome.fact_of.get(index).copied().flatten()?;
    outcome.report.facts.get(fact).map(|f| f.id.clone())
}

/// A text report of the steps, for the CLI and the agent tools (design section 8.15).
#[must_use]
pub fn text_report(steps: &[StepReport]) -> String {
    text_report_lists(steps, false, true, false)
}

/// The short cause of a claim that is not verified, for a claim list below the full text: the
/// start of the reason, to the first `:`, `;`, `.`, or `(` that is not in a code span.
#[must_use]
pub fn short_cause(status: &ClaimStatus) -> String {
    let (word, reason) = match status {
        ClaimStatus::Verified { proof } => return format!("verified ({proof})"),
        ClaimStatus::Refuted { reason } => ("refuted", reason.as_str()),
        ClaimStatus::Malformed { reason } => ("malformed", reason.as_str()),
        ClaimStatus::Pending { reason } => ("pending", reason.as_str()),
        ClaimStatus::NotChecked { .. } => return "not checked".to_string(),
        ClaimStatus::Empty => return "empty".to_string(),
    };
    let mut code = false;
    let mut end = reason.len();
    let mut chars = reason.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let space_next = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        match c {
            '`' => code = !code,
            ':' | ';' | '.' if !code && space_next => {
                end = at;
                break;
            }
            '(' if !code && reason[..at].ends_with(' ') => {
                end = at;
                break;
            }
            _ => {}
        }
    }
    let mut cause = reason[..end].trim().to_string();
    if cause.chars().count() > 80 {
        // A long first clause: cut it at a word border.
        let cut: String = cause.chars().take(80).collect();
        cause = format!("{} …", cut.rsplit_once(' ').map_or(cut.as_str(), |(start, _)| start));
    }
    if cause.is_empty() {
        word.to_string()
    } else {
        format!("{word}: {cause}")
    }
}

pub use semilla_core::report::{EQUAL_SITES, LIST_LIMIT};

/// A list of bodies for the text output (batch 5x, part E). A list of more than [`LIST_LIMIT`]
/// bodies shows the count and the scope, and `command`, which shows the names (R76.1-1). `names`
/// shows each name (a full text).
#[must_use]
pub fn body_list(items: &[String], names: bool, command: &str) -> String {
    if names || items.len() <= LIST_LIMIT {
        return items.join(", ");
    }
    format!(
        "{} bodies of {} (`{command}` shows the names)",
        items.len(),
        semilla_core::report::list_scope(items)
    )
}

/// The shortest spotlight text that the text report prints one time for many facts, and the
/// shortest line below a fact that shows one time for many facts (R71.1-2).
const SHARE_MIN: usize = 120;

/// The words of a line below a fact that another fact shows (R71.1-2).
pub const SAME_LINE_AS: &str = "the same line as ";

/// [R102.1-1] True for the line of the state of an entry (design 102): each entry shows its own
/// state in full, so the line is never shared.
fn is_state_line(line: &str) -> bool {
    let line = line.trim_start();
    ["guaranteed by Semilla: ", "proposed by Semilla", "follows ", "stated by ", "remaining: "]
        .iter()
        .any(|head| line.starts_with(head))
}

/// The place of a fact in the list of a step (design 37.18). The fact numbers do not change.
/// - 0: a build code change that is no manifest fact (design 28.3: read this change first);
/// - 1: an edit of a body with `code different`;
/// - 2: a declaration, an added item, a removed item;
/// - 3: each other code fact;
/// - 4: a manifest fact;
/// - 5: a docs fact, a file fact, and each other fact with `no code`.
fn rank(fact: &semilla_core::report::Fact) -> u8 {
    fact.text_rank()
}

/// The fact numbers in the order of the numbers.
fn in_order<'a>(ids: &[&'a str]) -> Vec<&'a str> {
    let mut ids = ids.to_vec();
    ids.sort_by_key(|id| id.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()));
    ids
}

/// A short list of fact numbers: "f3, f18 to f39". A run of three numbers or more is a range.
fn id_list(ids: &[&str]) -> String {
    let number = |id: &str| id.strip_prefix('f').and_then(|n| n.parse::<usize>().ok());
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0;
    while index < ids.len() {
        let mut end = index;
        while end + 1 < ids.len() && number(ids[end]).zip(number(ids[end + 1])).is_some_and(|(a, b)| b == a + 1) {
            end += 1;
        }
        if end - index >= 2 {
            parts.push(format!("{} to {}", ids[index], ids[end]));
        } else {
            parts.extend(ids[index..=end].iter().map(std::string::ToString::to_string));
        }
        index = end + 1;
    }
    parts.join(", ")
}

/// The part of a spotlight text that many facts can have: the "build input" text, or the full
/// text. Returns the text before the part, the name of the part, and the part.
fn shared_text(why: &str) -> (&str, &'static str, &str) {
    const INPUT: &str = "a build input: ";
    if let Some(rest) = why.strip_prefix(INPUT) {
        return ("", INPUT, rest);
    }
    match why.find(&format!("; {INPUT}")) {
        Some(at) => (&why[..at + 2], INPUT, &why[at + 2 + INPUT.len()..]),
        None => ("", "", why),
    }
}

/// The texts that the text report prints one time for many facts of a step (design 37.13).
#[derive(Default)]
struct Shared<'a> {
    /// A spotlight text of two facts or more: the facts with the text, in the order of the list.
    /// The key has the full list of the causes (design 38.1).
    spotlights: BTreeMap<(&'a str, String), Vec<&'a str>>,
    /// A long list of bodies of two facts or more: the facts with the list. The key is the full
    /// list (design 38.1): two lists with the same short text and different names stay apart.
    bodies: BTreeMap<String, Vec<&'a str>>,
    /// The content change of a file with two facts or more: the facts, in the order of the list.
    diffs: BTreeMap<(&'a str, &'a str), Vec<&'a str>>,
    /// [R106.21-2] For each entry with the check of an earlier entry of the same statements: the
    /// id of the first such entry.
    checks: BTreeMap<&'a str, &'a str>,
    /// The control flow graph diff of the step (design 60). With it, the `control flow:` lines
    /// replace the `branches:` line of each fact.
    flow: Option<&'a semilla_core::report::FlowReport>,
    /// The index of the step, for the command of a text over the budget (R71.1-1). `None`: the
    /// output shows each text in full.
    step: Option<usize>,
    /// The index of the step, for the command of a cut list (R76.1-1).
    index: usize,
    /// [R92.5-1] The report of the step: the gap list gives the statement of the line "not
    /// stated" of an entry.
    report: Option<&'a StepReport>,
}

impl<'a> Shared<'a> {
    fn new(facts: &[&'a semilla_core::report::Fact], names: bool, index: usize) -> Self {
        let mut shared = Shared { index, ..Shared::default() };
        for fact in facts {
            if Self::body_text(fact, names, index).len() >= SHARE_MIN {
                shared.bodies.entry(Self::body_key(fact)).or_default().push(&fact.id);
            }
            if let Some(why) = &fact.spotlight_why {
                let (_, _, part) = shared_text(why);
                if part.len() >= SHARE_MIN {
                    shared.spotlights.entry((part, fact.causes.join(", "))).or_default().push(&fact.id);
                }
            }
            if let Some(content) = fact.content.as_deref().filter(|_| fact.build_code_change) {
                shared
                    .diffs
                    .entry((fact.file.as_deref().unwrap_or(""), content))
                    .or_default()
                    .push(&fact.id);
            }
        }
        shared.spotlights.retain(|_, ids| ids.len() > 1);
        shared.bodies.retain(|_, ids| ids.len() > 1);
        shared.checks = semilla_core::report::Fact::same_checks(facts.iter().copied());
        shared
    }

    /// The text of the list of the affected bodies of a fact. A cut list names the command of
    /// the fact (R76.1-1).
    fn body_text(fact: &semilla_core::report::Fact, names: bool, step: usize) -> String {
        format!(
            "{}{}",
            body_list(&fact.affected, names, &step_text_command(step)),
            fact.other_edits_text()
        )
    }

    /// The key of a list of bodies: each name, and the count of the other edits.
    fn body_key(fact: &semilla_core::report::Fact) -> String {
        Self::body_text(fact, true, 0)
    }

    /// The list of the affected bodies of a fact. The first fact of a shared list shows the
    /// list and the numbers of the facts. Each other fact names the first fact.
    fn bodies(&self, fact: &semilla_core::report::Fact, names: bool) -> String {
        let text = Self::body_text(fact, names, self.index);
        // A fact of a run of 38.4 is not in the map: it keeps its own list.
        match self.bodies.get(&Self::body_key(fact)).filter(|ids| ids.contains(&fact.id.as_str())) {
            Some(ids) if ids[0] == fact.id => format!("{text} (the same list for {})", id_list(&in_order(ids))),
            Some(ids) => format!("the same list as {}", ids[0]),
            None => text,
        }
    }

    /// The spotlight text of a fact. The first fact of a shared text shows the text and the
    /// numbers of the facts. Each other fact names the first fact.
    fn spotlight(&self, fact: &semilla_core::report::Fact, why: &str) -> String {
        let (before, name, part) = shared_text(why);
        match self
            .spotlights
            .get(&(part, fact.causes.join(", ")))
            .filter(|ids| ids.contains(&fact.id.as_str()))
        {
            Some(ids) if ids[0] == fact.id => format!("{why} (the same text for {})", id_list(&in_order(ids))),
            Some(ids) => format!("{before}{name}the same text as {}", ids[0]),
            None => why.to_string(),
        }
    }
}

/// The lines of one fact of the text report: the first line without the mark and the number,
/// and the lines under it. `diff` adds the content change of the fact (a build code change,
/// design 28.3): a change of a file with many facts shows one time, after the last fact.
fn fact_lines(fact: &semilla_core::report::Fact, shared: &Shared, names: bool) -> (String, Vec<String>, Vec<String>) {
    let (head, mut state) = FactLines::new(fact, shared, names);
    state.sites();
    state.bodies();
    state.flow();
    state.expanded();
    state.marks();
    state.spotlight();
    state.content();
    let (lines, raws) = state.finish();
    (head, lines, raws)
}

/// The command that shows each text of a fact in full (R71.1-1).
pub use semilla_core::budget::step_text_command;

/// The words of a line of a fact that name its full-text command (R76.1-1). The merge of
/// equal facts (design 38.1) and the lines shown one time (R71.1-2) compare the lines with
/// the command of the fact in the form of a mark, so that the command does not keep two facts
/// apart. The command of the size form of R71.1-1 keeps the fact number: two texts over the
/// budget with one short form can have different full texts.
fn command_key(text: &str, own: &str) -> String {
    let mut text = text.to_string();
    for words in [" shows the full line", " shows the names"] {
        text = text.replace(&format!("`{own}`{words}"), &format!("`\u{1}`{words}"));
    }
    text
}

/// The line above the changed doc lines of a doc test fact (design 55.5).
pub const DOC_TEST_LINES: &str = "changed doc lines (`-` old, `+` new):";

/// True for the spotlight line of a fact.
fn is_spotlight_line(line: &str) -> bool {
    line.starts_with("      spotlight: ") || line.starts_with("      ✗ spotlight: ") || line.starts_with("      ! spotlight: ")
}

/// The runs of facts (in the order of the output) with an equal spotlight line (design 38.4):
/// for each fact of a run of two facts or more, the first and the last index of the run.
fn spotlight_runs(
    order: &[&semilla_core::report::Fact],
    names: bool,
    place_of: &impl Fn(&semilla_core::report::Fact) -> Result<usize, usize>,
) -> Vec<Option<(usize, usize)>> {
    let none = Shared::default();
    let lines: Vec<Option<String>> = order
        .iter()
        .map(|fact| fact_lines(fact, &none, names).1.into_iter().find(|line| is_spotlight_line(line)))
        .collect();
    let mut runs = vec![None; order.len()];
    let mut start = 0;
    while start < order.len() {
        let mut end = start;
        while lines[start].is_some()
            && end + 1 < order.len()
            && lines[end + 1] == lines[start]
            && rank(order[end + 1]) == rank(order[start])
            && place_of(order[end + 1]) == place_of(order[start])
        {
            end += 1;
        }
        if end > start {
            runs[start..=end].iter_mut().for_each(|run| *run = Some((start, end)));
        }
        start = end + 1;
    }
    runs
}

/// The longest line of the text output (design 38.5), in characters.
pub const LINE_MAX: usize = 500;

/// The facts of one step of the text report (design 37.13 to 37.18).
/// - The order of the facts follows [`rank`]. A fact keeps its number.
/// - Facts with the same text, the same category, the same compare result, and the same lines
///   below are one line with the count, the numbers, and the places.
///   Returns the build code section (it comes before the claims) and the other facts. Each
///   other entry has the place of its lines (design 54.5) and the lines: the index of the fact
///   of the agent that the fact is below, or the group of a fact that Semilla filled in.
fn fact_list(step: &StepReport, names: bool, noted: &mut bool, full: bool) -> (String, Vec<Block>) {
    let mut list = FactList::new(step, names, full);
    let shared = list.shared();
    list.build_code();
    list.merge(&shared);
    let output = list.output();
    list.share_lines(&output);
    let comment_lines = list.comments(&output, noted);
    list.blocks(comment_lines)
}

/// [R90.5-1] The item of an entry for the groups of the one list: the item of its place, else
/// its file.
fn entry_item(fact: &semilla_core::report::Fact) -> String {
    match (&fact.at, &fact.file) {
        (Some(at), _) => format!("item `{}`", at.item),
        (None, Some(file)) => format!("file `{file}`"),
        (None, None) => "the step".to_string(),
    }
}

/// The lines of one fact line of the text report, with the place of the block in the output.
struct Block {
    /// The fact of the agent that the facts are below, or the group of the filled facts.
    place: Result<usize, usize>,
    /// The first tag of the facts (design 55.3).
    tag: TagGroup,
    text: String,
    /// [R90.5-1] The item of the first fact, for the groups of the one list.
    item: String,
}

/// The lines of the tags of one step (design 55.3): each tag with its facts, in the order of
/// the agent, then the group of the facts in no tag, then the facts with no position.
/// `blocks` gives the lines of the facts of one group. A step with no tag gives no line.
pub fn tag_lines(step: &StepReport, blocks: &impl Fn(TagGroup) -> Vec<String>) -> Vec<String> {
    let mut lines = Vec::new();
    if step.tags.is_empty() {
        return lines;
    }
    lines.push("  tags of the agent (a tag is a name for a part of the step; it is not a fact, and Semilla does not check the name):".to_string());
    for (index, tag) in step.tags.iter().enumerate() {
        if let Some(error) = &tag.error {
            lines.push(format!("  ✗ tag: {error}"));
            continue;
        }
        lines.push(format!("  {}", step.tag_head(tag)));
        lines.extend(blocks(TagGroup::Tag(index)));
        // A fact of two tags shows in its first tag (design 55.3).
        for (ids, place) in step
            .shown_in_other_tag(index)
            .iter()
            .zip(["above", "below"])
            .filter(|(ids, _)| !ids.is_empty())
        {
            lines.push(format!("      also in this tag, shown in a tag {place}: {}", ids.join(", ")));
        }
        // Design 55.3, rule 5: a fact that is in the tag in part, with its other lines.
        lines.extend(tag.notes.iter().map(|note| format!("      {note}")));
    }
    let outside = step.not_in_a_tag();
    if !outside.is_empty() {
        lines.push(format!(
            "  not in a tag: {}; {} changed line(s)",
            step.count_text(&outside),
            step.line_count(&outside)
        ));
        lines.extend(blocks(TagGroup::Outside));
    }
    // Design 55.3, rule 6: a fact with no position is not a part of the count above.
    let unplaced = step.no_position();
    if !unplaced.is_empty() {
        lines.push(format!(
            "  facts with no position (a tag selects changed lines; these facts have none): {}",
            step.count_text(&unplaced)
        ));
        lines.extend(blocks(TagGroup::NoPosition));
    }
    lines
}

/// The lines of the facts of the agent and of the gap list of one step (design 54.5, parts 1
/// and 2). `below` gives the lines of the facts that are below one fact of the agent. With
/// `limit`, the gap list shows its first lines and a count.
pub fn agent_lines(step: &StepReport, limit: Option<usize>, below: &impl Fn(usize) -> Vec<String>) -> Vec<String> {
    let mut lines = Vec::new();
    if !step.agent_facts.is_empty() {
        lines.push(format!("  facts of the agent ({}):", semilla_core::report::AGENT_FACTS_NOTE));
    }
    for (index, fact) in step.agent_facts.iter().enumerate() {
        lines.push(format!("  {} {}", fact.mark(), fact.line()));
        lines.extend(fact.lines().iter().map(|line| format!("      {line}")));
        lines.extend(below(index));
    }
    // The coverage line, then the gap list.
    let mut gap = step.gap_lines(limit).into_iter();
    lines.extend(gap.next());
    lines.extend(gap);
    if let Some(command) = step.gap_command(limit) {
        lines.push(format!("  {command}"));
    }
    lines
}

/// [R102.7-1] The most lines of the remaining diff in a short output: the cut names the command
/// of the full remaining diff.
pub const REMAINING_LIMIT: usize = 40;

/// [R102.7-1] The command that prints the full remaining diff of a stored step.
#[must_use]
pub fn remaining_command(step: usize) -> String {
    format!("semilla remaining --step {step}")
}

/// The text report. With `short_failures`, a claim that is not verified shows only its status
/// and a short cause: the caller prints the full text and the hint before the report.
#[must_use]
pub fn text_report_with(steps: &[StepReport], short_failures: bool) -> String {
    text_report_lists(steps, short_failures, false, false)
}

/// The full text of one step (R76.1-1, the command `semilla expand --step S`): each line of the
/// step with no cut, each list in full, and each text in full (no budget).
#[must_use]
pub fn step_full_text(step: &StepReport) -> String {
    text_report_lists(std::slice::from_ref(step), false, true, true)
}

/// The text report. `names` shows each name of a long list of bodies (batch 5x, part E).
fn text_report_lists(steps: &[StepReport], short_failures: bool, names: bool, full: bool) -> String {
    let mut out = String::new();
    // Design 58.4: the note about the comments shows one time in a report.
    let mut noted = false;
    for step in steps {
        let start = out.len();
        let mut writer = StepWriter::new(&mut out, step, names);
        writer.put(&format!("step {}  {}", step.step, text::quoted(&step.intent)));
        // [R138-2] A step with a tree intent file shows its form: no fact and no map.
        if let Some(form) = &step.tree {
            writer.tree_form(form, start);
            out.push('\n');
            continue;
        }
        let (build_code, facts) = fact_list(step, names, &mut noted, full);
        writer.out.push_str(&build_code);
        // A property claim states its scope (what Semilla examined, and what it did not).
        let property = |status: &ClaimStatus| matches!(status, ClaimStatus::Verified { proof } if matches!(proof.as_str(), "partial" | "mir" | "graph" | "syntax"));
        writer.claims(short_failures, &property);
        writer.agent(&facts);
        writer.entry_groups(&facts);
        writer.tags(&facts);
        writer.checks();
        writer.ends(start);
        out.push('\n');
    }
    out
}
