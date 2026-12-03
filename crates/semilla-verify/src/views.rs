//! The views that the UI and the CLI show: the change tree, the flow views, the workspace graph,
//! and the source texts.

use std::collections::BTreeMap;

use semilla_core::report::TagGroup;
use semilla_core::view::{FlowGraph, Status, TreeNode, WorkspaceGraph};
use semilla_core::{Category, ClaimStatus, Compare, StepReport, text};

/// The category and the compare result of an edit or of a tree node (design 35).
pub type Mark = (Option<Category>, Option<Compare>);

/// Joins two marks. The category with the highest weight stays. The compare result that comes
/// first in the report order stays.
/// The most symbols of the "through:" line of a fact (design 44).
const THROUGH_LIMIT: usize = 3;

#[must_use]
pub fn merge_marks(old: Mark, new: Mark) -> Mark {
    let category = match (old.0, new.0) {
        (Some(a), Some(b)) => Some(if b.weight() > a.weight() { b } else { a }),
        (a, b) => a.or(b),
    };
    let compare = match (old.1, new.1) {
        (Some(a), Some(b)) => Some(if b.order() < a.order() { b } else { a }),
        (a, b) => a.or(b),
    };
    (category, compare)
}
use semilla_syntax::{Edit, EditKind, Renames, Workspace};

use crate::StepOutcome;

mod factlines;
mod factlist;
mod fit;
mod report;
mod tree;

use factlines::FactLines;
use factlist::FactList;
pub use fit::fit_line;
use report::StepWriter;
use tree::TreeBuild;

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

/// Builds the change tree of the steps (design section 11.4).
pub fn change_tree(outcomes: &[StepOutcome], after: &Workspace, before: &Workspace) -> TreeNode {
    change_tree_with(outcomes, after, before, &[])
}

/// One edit of the diff from the base tree to the head tree, with the steps that made it.
#[derive(Clone, Debug)]
pub struct FinalEdit {
    pub edit: Edit,
    /// The numbers of the steps that made this edit. Empty for a change set of one step.
    pub steps: Vec<usize>,
    /// The claims and the facts that own the edit.
    pub owners: Vec<String>,
    /// The category and the compare result of the owners.
    pub mark: Mark,
    /// False if a step edit of this edit has no claim and no fact.
    pub covered: bool,
}

/// The item renames of each step. They map an item path of one step to the base tree or to the
/// head tree.
struct Names<'a>(Vec<&'a BTreeMap<String, String>>);

impl Names<'_> {
    /// The head path of an item path that is valid before the step at the position `from`.
    fn forward(&self, path: &str, from: usize) -> String {
        self.0
            .iter()
            .skip(from)
            .fold(path.to_string(), |path, map| map.get(&path).cloned().unwrap_or(path))
    }

    /// The base path of an item path that is valid before the step at the position `before`.
    /// `None` for a new item with a name that an earlier rename made free.
    fn backward(&self, path: &str, before: usize) -> Option<String> {
        let mut path = path.to_string();
        for map in self.0.iter().take(before).rev() {
            if let Some((old, _)) = map.iter().find(|(_, new)| **new == path) {
                path = old.clone();
            } else if map.contains_key(&path) {
                return None;
            }
        }
        Some(path)
    }
}

/// The renames of all steps as one set from the base tree to the head tree. The map gives the
/// step numbers of each renamed base item.
#[must_use]
pub fn composed_renames(outcomes: &[StepOutcome]) -> (Renames, BTreeMap<String, Vec<usize>>) {
    let names = Names(outcomes.iter().map(|outcome| &outcome.renames.items).collect());
    let mut renames = Renames::default();
    let mut steps: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (position, outcome) in outcomes.iter().enumerate() {
        for (old, new) in &outcome.renames.items {
            let Some(base) = names.backward(old, position) else { continue };
            steps.entry(base.clone()).or_default().push(outcome.report.step);
            renames.items.insert(base, new.clone());
        }
        for (scope, old, new) in &outcome.renames.idents {
            let scope = match scope {
                Some(item) => match names.backward(item, position) {
                    Some(base) => Some(base),
                    None => continue,
                },
                None => None,
            };
            match renames.idents.iter_mut().find(|(other, _, current)| *other == scope && current == old) {
                Some(entry) => entry.2.clone_from(new),
                None => renames.idents.push((scope, old.clone(), new.clone())),
            }
        }
        for (old, new) in &outcome.renames.fields {
            match renames.fields.iter_mut().find(|(_, current)| current == old) {
                Some(entry) => entry.1.clone_from(new),
                None => renames.fields.push((old.clone(), new.clone())),
            }
        }
    }
    renames.items.retain(|old, new| old != new);
    renames.idents.retain(|(_, old, new)| old != new);
    renames.fields.retain(|(old, new)| old != new);
    (renames, steps)
}

/// One edit of one step, with its owner and its item path in the base tree and in the head tree.
struct StepEdit<'a> {
    edit: &'a Edit,
    /// The position of the outcome, and the step number.
    position: usize,
    step: usize,
    owner: Option<String>,
    mark: Mark,
    head: Option<String>,
    base: Option<String>,
}

fn step_edits(outcomes: &[StepOutcome]) -> Vec<StepEdit<'_>> {
    let names = Names(outcomes.iter().map(|outcome| &outcome.renames.items).collect());
    let mut all = Vec::new();
    for (position, outcome) in outcomes.iter().enumerate() {
        let mut marks: BTreeMap<String, Mark> = outcome.report.claims.iter().map(|c| (c.claim.clone(), (c.category, None))).collect();
        marks.extend(
            outcome
                .report
                .facts
                .iter()
                .map(|f| (f.id.clone(), (Some(f.category), (!f.compare.is_off()).then_some(f.compare)))),
        );
        for (index, edit) in outcome.edits.iter().enumerate() {
            // A fact owns its edits like a claim: the tree shows the fact ID (`f1`).
            // [R138-3] An accepted tree intent file states each edit of its step.
            let owner = outcome.owners[index]
                .map(|claim| outcome_claim_id(outcome, claim))
                .or_else(|| fact_id(outcome, index))
                .or_else(|| outcome.report.tree.as_ref().map(|form| form.path.clone()));
            let mark = owner.as_ref().and_then(|id| marks.get(id).copied()).unwrap_or_default();
            let head = edit.after.as_ref().map(|anchor| names.forward(&anchor.item, position + 1));
            let base = edit.before.as_ref().and_then(|anchor| names.backward(&anchor.item, position));
            all.push(StepEdit {
                edit,
                position,
                step: outcome.report.step,
                owner,
                mark,
                head,
                base,
            });
        }
    }
    all
}

/// The positions of the step edits that made a final edit: the edits of the same item with the
/// same new text or the same old text. One text can contain the other text, because a step edit
/// can be a part of the final edit. If no text agrees, the edits of the item on the same level
/// (item or body), then all edits of the item.
fn makers(edit: &Edit, steps: &[StepEdit]) -> Vec<usize> {
    let same_item = |step: &StepEdit| match edit.anchor() {
        Some(_) => {
            edit.after.as_ref().is_some_and(|anchor| step.head.as_ref() == Some(&anchor.item))
                || edit.before.as_ref().is_some_and(|anchor| step.base.as_ref() == Some(&anchor.item))
        }
        None => step.edit.anchor().is_none() && step.edit.file == edit.file,
    };
    let candidates: Vec<usize> = (0..steps.len()).filter(|&index| same_item(&steps[index])).collect();
    if edit.anchor().is_none() {
        return candidates;
    }
    // A short text (`1`, `rate`) is in many texts, so only a long text can be a part.
    let agrees = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a == b || (a.len().min(b.len()) >= 12 && (a.contains(b.as_str()) || b.contains(a.as_str()))),
        _ => false,
    };
    let same_text = |step: &StepEdit| agrees(&edit.text_after, &step.edit.text_after) || agrees(&edit.text_before, &step.edit.text_before);
    let exact: Vec<usize> = candidates.iter().copied().filter(|&index| same_text(&steps[index])).collect();
    if !exact.is_empty() {
        return exact;
    }
    let in_body = |edit: &Edit| edit.anchor().is_some_and(|anchor| !anchor.path.is_empty());
    let level: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&index| in_body(steps[index].edit) == in_body(edit))
        .collect();
    if level.is_empty() { candidates } else { level }
}

/// The edits of the change set as one diff from the base tree to the head tree (brief 5f, D3).
/// A statement path of one step can name a different statement in a different step, so the views
/// do not add the edits of the steps. Each edit gets the numbers of the steps that made it.
pub fn final_edits(outcomes: &[StepOutcome], base: &Workspace, head: &Workspace) -> Vec<FinalEdit> {
    final_edits_with(outcomes, base, head).0
}

/// The final edits, and the uncovered step edits that no final edit shows (position of the
/// outcome, index of the edit).
fn final_edits_with(outcomes: &[StepOutcome], base: &Workspace, head: &Workspace) -> (Vec<FinalEdit>, Vec<(usize, usize)>) {
    let steps = step_edits(outcomes);
    // One step: its edits are the diff, with the exact owners.
    if outcomes.len() <= 1 {
        let finals = steps
            .iter()
            .map(|step| FinalEdit {
                edit: step.edit.clone(),
                steps: Vec::new(),
                owners: step.owner.clone().into_iter().collect(),
                mark: step.mark,
                covered: step.owner.is_some(),
            })
            .collect();
        return (finals, Vec::new());
    }
    let (mut renames, _) = composed_renames(outcomes);
    crate::sites::resolve(&mut renames, base, head);
    let all_covered = steps.iter().all(|step| step.owner.is_some());
    let mut shown = vec![false; steps.len()];
    let mut finals = Vec::new();
    for edit in semilla_syntax::diff(base, head, &renames) {
        let makers = makers(&edit, &steps);
        let mut numbers: Vec<usize> = makers.iter().map(|&index| steps[index].step).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut owners: Vec<String> = Vec::new();
        let mut mark: Mark = (None, None);
        for &index in &makers {
            shown[index] = true;
            if let Some(owner) = &steps[index].owner
                && !owners.contains(owner)
            {
                owners.push(owner.clone());
            }
            mark = merge_marks(mark, steps[index].mark);
        }
        let covered = if makers.is_empty() {
            all_covered
        } else {
            makers.iter().all(|&index| steps[index].owner.is_some())
        };
        finals.push(FinalEdit {
            edit,
            steps: numbers,
            owners,
            mark,
            covered,
        });
    }
    // An uncovered edit of a step stays in view, also if a later step removed it.
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    let mut hidden = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let edit_index = *counts.entry(step.position).and_modify(|count| *count += 1).or_insert(0);
        if step.owner.is_none() && !shown[index] {
            hidden.push((step.position, edit_index));
        }
    }
    (finals, hidden)
}

fn new_node(id: &str, label: &str) -> TreeNode {
    TreeNode {
        id: id.into(),
        label: label.into(),
        status: Status::Changed,
        category: None,
        compare: None,
        build_code: None,
        claims: Vec::new(),
        diff: None,
        steps: Vec::new(),
        summary: None,
        children: Vec::new(),
    }
}

/// Builds the change tree: one diff from the base tree (`before`) to the head tree (`after`), with
/// the step numbers as labels (brief 5f, D3). `steps` gives the workspaces (before, after) of each
/// step, for the label of an uncovered edit that a later step removed.
pub fn change_tree_with(outcomes: &[StepOutcome], after: &Workspace, before: &Workspace, steps: &[(&Workspace, &Workspace)]) -> TreeNode {
    let (finals, hidden) = final_edits_with(outcomes, before, after);
    let (renames, rename_steps) = composed_renames(outcomes);
    let mut tree = TreeBuild::new(after, before, renames, outcomes.len() > 1);
    tree.finals(&finals);
    tree.renames(&rename_steps);
    tree.hidden(outcomes, steps, hidden);
    tree.finish()
}

/// Adds the escape form after each literal and each name with a character outside ASCII in
/// the texts of the change tree (batch 5w, part B): `"μs"` and `"µs"` look the same.
fn literal_forms(node: &mut TreeNode) {
    if !node.label.is_ascii() {
        node.label = crate::facts::with_ascii_forms(&node.label);
    }
    if let Some(diff) = node.diff.as_mut().filter(|diff| !diff.replace(['⟦', '⟧', '→', '…'], "").is_ascii()) {
        *diff = crate::facts::with_ascii_forms(diff);
    }
    node.children.iter_mut().for_each(literal_forms);
}

fn clear_steps(node: &mut TreeNode) {
    node.steps.clear();
    node.children.iter_mut().for_each(clear_steps);
}

fn outcome_claim_id(outcome: &StepOutcome, index: usize) -> String {
    outcome.report.claims.get(index).map_or_default(|c| c.claim.clone())
}

fn item_label(path: &str, after: &Workspace, before: &Workspace) -> String {
    let name = path.rsplit("::").next().unwrap_or(path);
    match after.items.get(path).or_else(|| before.items.get(path)) {
        Some(_) if name.starts_with("impl ") => name.to_string(),
        Some(item) => format!("{} {name}", semilla_syntax::diff::kind_name(item.kind)),
        None => name.to_string(),
    }
}

fn short(text: &str) -> String {
    semilla_syntax::tree::short(text, 50)
}

fn insert(root: &mut TreeNode, path: &[(String, String)], status: Status, mark: Mark, claims: &[String], steps: &[usize], diff: Option<&str>) {
    let mut node = root;
    for (depth, (id, label)) in path.iter().enumerate() {
        let position = if let Some(position) = node.children.iter().position(|child| &child.id == id) {
            position
        } else {
            node.children.push(new_node(id, label));
            node.children.len() - 1
        };
        node = &mut node.children[position];
        if depth + 1 == path.len() {
            // The worst status wins: uncovered, then added/removed/moved, then changed.
            if node.status == Status::Changed || status == Status::Uncovered {
                node.status = status;
            }
            (node.category, node.compare) = merge_marks((node.category, node.compare), mark);
            for claim in claims {
                if !node.claims.contains(claim) {
                    node.claims.push(claim.clone());
                }
            }
            for step in steps {
                if !node.steps.contains(step) {
                    node.steps.push(*step);
                }
            }
            node.steps.sort_unstable();
            if diff.is_some() {
                node.diff = diff.map(str::to_string);
            }
        }
    }
}

/// Adds the counts of the compare results and the step numbers of the descendants to each node with children.
fn summarize(node: &mut TreeNode) -> BTreeMap<&'static str, usize> {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for index in 0..node.children.len() {
        for (key, value) in summarize(&mut node.children[index]) {
            *counts.entry(key).or_default() += value;
        }
        for step in node.children[index].steps.clone() {
            if !node.steps.contains(&step) {
                node.steps.push(step);
            }
        }
    }
    node.steps.sort_unstable();
    if node.children.is_empty() {
        let key = match (node.status, node.compare) {
            (Status::Uncovered, _) => "uncovered",
            (_, Some(compare)) => compare.name(),
            // A fact of a step with no compiled check (design 50).
            (_, None) if node.category.is_some() => "changed",
            _ => "other",
        };
        *counts.entry(key).or_default() += 1;
    } else {
        let text: Vec<String> = counts.iter().map(|(key, value)| format!("{value} {key}")).collect();
        node.summary = Some(text.join(" · "));
        if node.children.iter().any(|child| child.status == Status::Uncovered) {
            node.status = Status::Uncovered;
        }
    }
    counts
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

/// The inputs of the flow views from the final edits: the paths are paths of the head tree, so a
/// new statement of an early step keeps its `added` status (brief 5f, D3).
#[must_use]
pub fn final_flow_inputs(finals: &[FinalEdit]) -> BTreeMap<String, (BTreeMap<String, Status>, usize)> {
    let mut per_item: BTreeMap<String, (BTreeMap<String, Status>, usize)> = BTreeMap::new();
    for f in finals {
        if f.edit.kind == EditKind::Deleted {
            // The view shows the head item, so the count goes to the head path of the item.
            if let Some(anchor) = &f.edit.before {
                per_item.entry(anchor.item.clone()).or_default().1 += 1;
            }
            continue;
        }
        let Some(anchor) = &f.edit.after else { continue };
        if anchor.path.is_empty() {
            continue;
        }
        let path: Vec<String> = anchor.path.iter().map(std::string::ToString::to_string).collect();
        per_item
            .entry(anchor.item.clone())
            .or_default()
            .0
            .insert(path.join("/"), edit_status(f.edit.kind, f.covered));
    }
    per_item
}

/// The source texts of the anchors of the final edits, before and after.
pub fn final_sources(finals: &[FinalEdit], before: &Workspace, after: &Workspace) -> BTreeMap<String, (Option<String>, Option<String>)> {
    sources_of(&finals.iter().map(|f| &f.edit).collect::<Vec<_>>(), before, after)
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
    /// The step of a tag after the commit (design 62).
    after_commit: bool,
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
            body_list(&fact.affected, names, &full_text_command(&fact.id, step)),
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
pub use semilla_core::budget::full_text_command;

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
    // Design 67, part D: the claims of the intent files.
    lines.extend(crate::intent::lines(&step.intent_claims));
    // [R77.1-2] The section "semantic changes" (design 77).
    lines.extend(crate::intent::semantic_lines(step, limit.map(|most| most * 2)));
    // [R90.5-3] The coverage line of the map, then (R90.6-1) the request of each node that is
    // not mapped (a step with no intent file: the section of the claims has none), then the
    // gap list.
    let mut gap = step.gap_lines(limit).into_iter();
    lines.extend(gap.next());
    if step.intent_claims.is_empty()
        && limit.is_some()
        && let Some(map) = &step.ast
    {
        lines.extend(
            crate::astmap::lines(map, limit, step.step)
                .into_iter()
                .map(|line| line.replacen("    ", "  ", 1)),
        );
    }
    lines.extend(gap);
    if let Some(command) = step.gap_command(limit) {
        lines.push(format!("  {command}"));
    }
    lines
}

/// [R92.5-1] The line "not stated" of each entry of a step, with the number of the entry: for an
/// output with no list of the entries (`semilla fact`, a tag after the commit), so that no value
/// of the gap list is lost (design 92).
#[must_use]
pub fn not_stated_lines(step: &StepReport) -> Vec<String> {
    // [R102.7-1] A step with the states of design 102: the remaining diff in place of the lines
    // "not stated".
    if step.has_states() {
        return semilla_core::explain::remaining_lines(step, Some(REMAINING_LIMIT), &remaining_command(step.step))
            .into_iter()
            .map(|line| format!("  {line}"))
            .collect();
    }
    step.output_order()
        .into_iter()
        .filter_map(|fact| step.not_stated_line(fact).map(|line| format!("  {}: {line}", fact.id)))
        .collect()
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

/// The full text of one fact of a step (R71.1-1, the command `semilla expand fN`): the fact
/// line, each line below it, and its comments, with each text in full (no budget). `None` if
/// the step has no fact with the number.
#[must_use]
pub fn fact_full_text(step: &StepReport, id: &str) -> Option<String> {
    let fact = step.facts.iter().find(|fact| fact.id == id)?;
    let mut one = step.clone();
    one.facts = vec![fact.clone()];
    one.agent_facts.clear();
    one.tags.clear();
    let mut noted = true;
    let (first, rest) = fact_list(&one, true, &mut noted, true);
    let mut out = first;
    for block in rest {
        out.push_str(&block.text);
    }
    Some(out)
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
