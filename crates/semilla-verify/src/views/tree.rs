//! The change tree: one diff from the base tree to the head tree, with the step numbers as
//! labels (brief 5f, D3).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::Category;
use semilla_core::view::{Status, TreeNode};
use semilla_syntax::{Edit, EditKind, Renames, Workspace};

use super::{FinalEdit, clear_steps, edit_status, insert, item_label, literal_forms, merge_marks, new_node, short, summarize};
use crate::StepOutcome;

/// The path of the nodes of an item: the crate, then each part of the path.
fn item_path(item: &str, ws_after: &Workspace, ws_before: &Workspace) -> Vec<(String, String)> {
    let parts = semilla_syntax::split_path(item);
    (1..=parts.len())
        .map(|depth| {
            let id = parts[..depth].join("::");
            let label = if depth == 1 {
                format!("crate {}", parts[0])
            } else {
                item_label(&id, ws_after, ws_before)
            };
            (id, label)
        })
        .collect::<Vec<_>>()
}

/// The path of the nodes of an anchor. The statement labels come from the tree of their side.
fn anchor_path(anchor: &semilla_core::Anchor, ws: &Workspace, ws_after: &Workspace, ws_before: &Workspace, suffix: &str) -> Vec<(String, String)> {
    let mut path = item_path(&anchor.item, ws_after, ws_before);
    let mut node_path = anchor.item.clone();
    for segment in &anchor.path {
        node_path = format!("{node_path}/{segment}");
        let label = node_path
            .parse()
            .ok()
            .and_then(|a| semilla_syntax::resolve_node(ws, &a))
            .map_or_else(|| segment.to_string(), |n| format!("{}: {}", segment, short(&n.text)));
        path.push((format!("{node_path}{suffix}"), label));
    }
    path
}

/// The text of the diff of a node: the operator, or the two sides with a cut.
fn edit_diff(edit: &Edit, pair: Option<&&FinalEdit>) -> Option<String> {
    // The source text reads better; one line only, else the token text.
    let one_line = |source: &Option<String>, tokens: &Option<String>| match source {
        Some(text) if !text.contains('\n') => Some(text.clone()),
        _ => tokens.clone(),
    };
    let (shown_before, shown_after) = (
        one_line(&edit.source_before, &edit.text_before),
        one_line(&edit.source_after, &edit.text_after),
    );
    let shown_after = match pair {
        Some(added) => one_line(&added.edit.source_after, &added.edit.text_after),
        None => shown_after,
    };
    let kind = if pair.is_some() { EditKind::Replaced } else { edit.kind };
    match (kind, &shown_before, &shown_after) {
        // An operator change marks only the operator: `a ⟦<⟧→⟦<=⟧ b`.
        (EditKind::Modified, Some(_), Some(new))
            if edit.attr_before != edit.attr_after && edit.attr_after.as_ref().is_some_and(|a| new.contains(&format!(" {a} "))) =>
        {
            let (old_attr, new_attr) = (edit.attr_before.clone().unwrap_or_default(), edit.attr_after.clone().unwrap_or_default());
            Some(short(&new.replacen(&format!(" {new_attr} "), &format!(" ⟦{old_attr}⟧→⟦{new_attr}⟧ "), 1)))
        }
        // A cut keeps each part that differs (batch 7b, part 5.6): the two sides never look
        // the same.
        (EditKind::Modified | EditKind::Replaced, Some(old), Some(new)) => {
            let (old, new) = crate::edits::sides(old, new);
            Some(format!("⟦{old}⟧→⟦{new}⟧"))
        }
        _ => None,
    }
}

/// The state of the build of the change tree.
pub(super) struct TreeBuild<'a> {
    after: &'a Workspace,
    before: &'a Workspace,
    renames: Renames,
    /// True for a change set of more than one step.
    many: bool,
    root: TreeNode,
}

impl<'a> TreeBuild<'a> {
    pub(super) fn new(after: &'a Workspace, before: &'a Workspace, renames: Renames, many: bool) -> Self {
        TreeBuild {
            after,
            before,
            renames,
            many,
            root: new_node("workspace", "workspace"),
        }
    }

    /// The node of each final edit.
    pub(super) fn finals(&mut self, finals: &[FinalEdit]) {
        // A removed and an added item with the same path (a changed `use` line) is one changed
        // node (D12).
        let removed_paths: BTreeSet<&str> = finals
            .iter()
            .filter(|f| f.edit.kind == EditKind::ItemRemoved)
            .filter_map(|f| f.edit.item())
            .collect();
        let replaced: BTreeMap<&str, &FinalEdit> = finals
            .iter()
            .filter(|f| f.edit.kind == EditKind::ItemAdded)
            .filter_map(|f| Some((f.edit.item()?, f)))
            .filter(|(item, _)| removed_paths.contains(item))
            .collect();
        for f in finals {
            self.final_edit(f, &replaced);
        }
    }

    /// The node of one final edit. `replaced` gives the added side of each replaced item.
    fn final_edit(&mut self, f: &FinalEdit, replaced: &BTreeMap<&str, &FinalEdit>) {
        let (after, before) = (self.after, self.before);
        let edit = &f.edit;
        if edit.kind == EditKind::ItemAdded && edit.item().is_some_and(|item| replaced.contains_key(item)) {
            return;
        }
        // The member list of an impl is bookkeeping: the new or removed method has its own node.
        if edit.kind == EditKind::Members
            && edit
                .anchor()
                .is_some_and(|a| semilla_syntax::split_path(&a.item).last().is_some_and(|l| l.starts_with("impl ")))
        {
            return;
        }
        let pair = edit
            .item()
            .and_then(|item| replaced.get(item))
            .filter(|_| edit.kind == EditKind::ItemRemoved);
        // A replaced item has the owners and the steps of the two sides.
        let mut owners = f.owners.clone();
        let mut numbers = f.steps.clone();
        let mut covered = f.covered;
        let mut mark = f.mark;
        if let Some(added) = pair {
            owners.extend(added.owners.iter().filter(|owner| !f.owners.contains(owner)).cloned());
            numbers.extend(added.steps.iter().copied());
            numbers.sort_unstable();
            numbers.dedup();
            if self.many {
                covered &= added.covered;
                mark = merge_marks(mark, added.mark);
            }
        }
        let status = match (edit.kind, &edit.text_before, &edit.text_after) {
            _ if pair.is_some() && covered => Status::Changed,
            // A new or a removed part of a signature. A renamed parameter gives one of each.
            (EditKind::Signature, None, Some(_)) if covered => Status::Added,
            (EditKind::Signature, Some(_), None) if covered => Status::Removed,
            _ => edit_status(edit.kind, covered),
        };
        let diff = edit_diff(edit, pair);
        let Some(anchor) = edit.anchor() else {
            let file = edit.file.clone().unwrap_or_default();
            insert(
                &mut self.root,
                &[("files".into(), "files".into()), (file.clone(), file)],
                status,
                mark,
                &owners,
                &numbers,
                diff.as_deref(),
            );
            return;
        };
        let mut path = anchor_path(anchor, if edit.after.is_some() { after } else { before }, after, before, "");
        if let Some(old) = self
            .renames
            .items
            .iter()
            .find(|(_, new)| *new == &anchor.item)
            .map(|(old, _)| old.clone())
            && let Some(last) = path.iter_mut().find(|(id, _)| id == &anchor.item)
        {
            last.1 = format!("{} → {}", old.rsplit("::").next().unwrap_or(&old), last.1);
        }
        insert(&mut self.root, &path, status, mark, &owners, &numbers, diff.as_deref());
    }

    /// Renames give no edit (the diff applies them first), so they get their own nodes.
    pub(super) fn renames(&mut self, rename_steps: &BTreeMap<String, Vec<usize>>) {
        let (after, before) = (self.after, self.before);
        let no_steps = Vec::new();
        for (old, new) in &self.renames.items {
            if self
                .renames
                .items
                .contains_key(&old.rsplit_once("::").map_or_default(|(p, _)| p.to_string()))
            {
                continue; // A method of a renamed type: the type node shows the rename.
            }
            let mut path = item_path(new, after, before);
            if let Some(last) = path.last_mut() {
                last.1 = format!("{} → {}", old.rsplit("::").next().unwrap_or(old), last.1);
            }
            let numbers = if self.many {
                rename_steps.get(old).unwrap_or(&no_steps)
            } else {
                &no_steps
            };
            insert(
                &mut self.root,
                &path,
                Status::Moved,
                (
                    Some(if old.rsplit_once("::").map(|(p, _)| p) == new.rsplit_once("::").map(|(p, _)| p) {
                        Category::Rename
                    } else {
                        Category::Move
                    }),
                    None,
                ),
                &[],
                numbers,
                None,
            );
        }
        for (scope, old, new) in &self.renames.idents {
            if let Some(item) = scope {
                let item = self.renames.items.get(item).unwrap_or(item);
                let mut path = item_path(item, after, before);
                path.push((format!("{item}/rename:{old}"), format!("local {old} → {new}")));
                insert(&mut self.root, &path, Status::Moved, (Some(Category::Rename), None), &[], &[], None);
            }
        }
    }

    /// An uncovered edit that the final diff does not show: a node of its own step (`…/S1@3`).
    pub(super) fn hidden(&mut self, outcomes: &[StepOutcome], steps: &[(&Workspace, &Workspace)], hidden: Vec<(usize, usize)>) {
        let (after, before) = (self.after, self.before);
        for (position, index) in hidden {
            let (outcome, edit) = (&outcomes[position], &outcomes[position].edits[index]);
            let (step_before, step_after) = steps.get(position).copied().unwrap_or((before, after));
            let suffix = format!("@{}", outcome.report.step);
            let path = if let Some(anchor) = edit.anchor() {
                let mut path = anchor_path(
                    anchor,
                    if edit.after.is_some() { step_after } else { step_before },
                    step_after,
                    step_before,
                    &suffix,
                );
                if anchor.path.is_empty() {
                    path.push((
                        format!("{}{suffix}", anchor.item),
                        format!("{} (step {})", format!("{:?}", edit.kind).to_lowercase(), outcome.report.step),
                    ));
                }
                path
            } else {
                let file = edit.file.clone().unwrap_or_default();
                vec![("files".into(), "files".into()), (format!("{file}{suffix}"), file)]
            };
            insert(&mut self.root, &path, Status::Uncovered, (None, None), &[], &[outcome.report.step], None);
        }
    }

    /// The summaries, the step labels, and the escape forms of the tree.
    pub(super) fn finish(mut self) -> TreeNode {
        summarize(&mut self.root);
        if !self.many {
            clear_steps(&mut self.root);
        }
        self.root.steps.clear();
        literal_forms(&mut self.root);
        self.root
    }
}
