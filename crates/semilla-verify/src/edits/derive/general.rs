//! Phase 2, each other free edit: the shape of an old op, else the general fact.

use std::fmt::Write as _;

use semilla_core::{Anchor, Category, Claim, Fact};
use semilla_syntax::tree::one_line;
use semilla_syntax::{Edit, EditKind};

use crate::ExprOracle;

use super::super::{
    category, condition, different_entities, fact_base, inserted, local_const_change, local_member_order, moved_text, operand_note, short,
    short_pair, stale_site, words,
};
use super::{Derive, item_of};
use crate::checks;

/// The edits that a verified op explains, the category of the op, and the fact text.
struct Explained {
    indexes: Vec<usize>,
    category: Option<Category>,
    description: String,
}

impl<E: ExprOracle + ?Sized> Derive<'_, '_, E> {
    /// The fact of each free edit that no phase before took.
    pub(super) fn other_edits(&mut self) {
        let edits = self.edits;
        let moved_places: Vec<&Anchor> = edits
            .iter()
            .filter(|edit| edit.kind == EditKind::Moved)
            .filter_map(|edit| edit.before.as_ref())
            .collect();
        for (index, edit) in edits.iter().enumerate() {
            if !self.free(index) {
                continue;
            }
            let Some(item) = item_of(edit) else { continue };
            if self.changed_item(index, edit, &item) || self.own_kind_fact(index, edit, &item) {
                continue;
            }
            self.edit_fact(index, edit, &item, &moved_places);
        }
    }

    /// A removed and an added item with the same path (a changed `use` line): one fact (D12).
    /// Gives `true` if it pushes the fact.
    fn changed_item(&mut self, index: usize, edit: &Edit, item: &str) -> bool {
        let (context, edits) = (self.context, self.edits);
        if edit.kind != EditKind::ItemRemoved {
            return false;
        }
        let added = (0..edits.len()).find(|&j| j != index && self.free(j) && edits[j].kind == EditKind::ItemAdded && edits[j].item() == Some(item));
        // Two entities of a different kind with one path (design 37.1): the old entity is
        // removed, and the new entity is added. Each one keeps its own fact.
        let added = added.filter(|_| different_entities(context, item).is_none());
        let Some(added) = added else { return false };
        let full = |text: &Option<String>| one_line(&text.clone().unwrap_or_default());
        let is_use = edit.attr_before.as_deref() == Some("use") || item.contains("::use#");
        let what = if is_use { "`use` line" } else { "item" };
        let is_macro = [context.before, context.after]
            .iter()
            .any(|ws| ws.items.get(item).is_some_and(|found| found.kind == semilla_syntax::ItemKind::Macro));
        self.push(
            &[index, added],
            Fact {
                at: Some(Anchor::item(item)),
                file: edits[added].file.clone(),
                part: "edit".into(),
                description: format!(
                    "changed {what}: `{}` → `{}`",
                    full(&edit.source_before).trim(),
                    full(&edits[added].source_after).trim()
                ),
                category: if is_use {
                    Category::Import
                } else if is_macro {
                    Category::Macro
                } else {
                    Category::Text
                },
                reason: context.step.reasons.get(item).cloned(),
                ..fact_base()
            },
        );
        true
    }

    /// The fact of an edit with its own kind of fact: a doc test, an override of a default
    /// method, or a plain comment. Gives `true` if it pushes the fact.
    fn own_kind_fact(&mut self, index: usize, edit: &Edit, item: &str) -> bool {
        let context = self.context;
        // A doc test is code (brief 5h, B1): `cargo test` compiles and runs each code block of a
        // doc comment. The fact has the category `docs`, the words "doc test" in its text, and
        // the diff of the full doc lines.
        if let Some((description, content)) = crate::facts::doc_test_fact(item, edit) {
            self.push(
                &[index],
                Fact {
                    at: Some(Anchor::item(item)),
                    file: edit.file.clone(),
                    part: "doc test".into(),
                    description,
                    content: Some(content),
                    category: Category::Docs,
                    reason: context.step.reasons.get(item).cloned(),
                    ..fact_base()
                },
            );
            return true;
        }
        // R68.5-1: a new method of an existing trait impl that overrides a default method, or a
        // removed override. The impl had the method before (or keeps it after) with the default
        // body: the behavior of the impl changes, and the API does not.
        if matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved)
            && let Some((description, _)) = crate::overrides::override_text(context.before, context.after, item, edit.kind == EditKind::ItemAdded)
        {
            self.push(
                &[index],
                Fact {
                    at: Some(Anchor::item(item)),
                    file: edit.file.clone(),
                    part: crate::overrides::OVERRIDE_PART.into(),
                    description,
                    category: Category::Semantics,
                    reason: context.step.reasons.get(item).cloned(),
                    ..fact_base()
                },
            );
            return true;
        }
        // A plain `//` or `/* */` comment changed (Part B of batch 5j). A comment is not a doc:
        // the fact says "changed comment", category `docs`, and it needs no reason.
        if edit.kind == EditKind::Comment {
            let (old, new) = short_pair(edit);
            let text = match (edit.text_before.as_deref().unwrap_or(""), edit.text_after.as_deref().unwrap_or("")) {
                ("", _) => format!("added comment `{new}`"),
                (_, "") => format!("removed comment `{old}`"),
                _ => format!("changed comment `{old}` → `{new}`"),
            };
            self.push(
                &[index],
                Fact {
                    at: edit.before.clone().or(edit.after.clone()).or_else(|| edit.anchor().cloned()),
                    file: edit.file.clone(),
                    part: "comment".into(),
                    description: text,
                    content: Some(crate::files::content_change(
                        edit.text_before.as_deref(),
                        edit.text_after.as_deref(),
                        None,
                        None,
                    )),
                    category: Category::Docs,
                    reason: edit.anchor().and_then(|a| context.step.reasons.get(&a.item).cloned()),
                    ..fact_base()
                },
            );
            return true;
        }
        false
    }

    /// The general fact of an edit: the words of a verified op, else of a local constant or a
    /// local member order, else the general text.
    fn edit_fact(&mut self, index: usize, edit: &Edit, item: &str, moved_places: &[&Anchor]) {
        let context = self.context;
        let op = crate::hints::suggest(edit);
        let anchor = if edit.kind == EditKind::Inserted {
            edit.after.clone()
        } else {
            edit.before.clone().or(edit.after.clone())
        };
        // R72.1-1 (part d): the op of an arm edit is a claim on the `match`.
        let claim_at = anchor.clone().map(|mut at| {
            if edit.node_before == Some("arm") || edit.node_after == Some("arm") {
                at.path.pop();
            }
            at
        });
        let found = self.op_fact(index, edit, item, op, claim_at);
        // A removed `if` that keeps one branch (`remove-if`): try each branch.
        let found = match found {
            None if edit.text_before.as_deref().is_some_and(|t| t.trim_start().starts_with("if ")) => {
                self.remove_if_fact(index, edit, anchor.as_ref())
            }
            found => found,
        };
        let (explained, op_category, description) = match found {
            Some(found) => (found.indexes, found.category, Some(found.description)),
            None => (vec![index], None, None),
        };
        // A constant in a function body follows the rule of a constant of a module (design 36.2).
        let local_const = if description.is_none() {
            local_const_change(edit, context.renames.items.get(item).map_or(item, String::as_str))
        } else {
            None
        };
        let is_local_const = local_const.is_some();
        let description = description.or(local_const);
        // A member order of a type in a function body follows the rule of a type of a module
        // (design 36.5).
        let local_order = if description.is_none() {
            local_member_order(edit, context.renames.items.get(item).map_or(item, String::as_str))
        } else {
            None
        };
        let (is_local_order, order_spotlight) = (local_order.is_some(), local_order.as_ref().and_then(|(_, why)| why.clone()));
        let description = description.or(local_order.map(|(text, _)| text));
        let description = description.unwrap_or_else(|| self.general_text(edit));
        let anchor = self.shown_anchor(edit, anchor, moved_places);
        let place = anchor.clone().map_or_else(|| item.to_string(), |a| a.to_string());
        // The text of a move has its two places.
        let location = anchor
            .as_ref()
            .filter(|a| {
                !a.path.is_empty()
                    && (moved_text(edit).is_none() || stale_site(context.renames, context.after, edit).is_some())
                    && !is_local_const
                    && !is_local_order
            })
            .map_or_default(|a| format!(" at `{a}`"));
        // C1: a doc edit has no MIR: its category is `docs`, also in a body that changed.
        let category = if matches!(edit.kind, EditKind::Docs | EditKind::Comment) {
            Category::Docs
        } else if is_local_const {
            Category::Semantics
        } else if is_local_order {
            Category::Declaration
        } else {
            category(op_category)
        };
        self.push(
            &explained,
            Fact {
                at: anchor.clone().or_else(|| Some(Anchor::item(item))),
                file: edit.file.clone(),
                part: if is_local_order { "member order".into() } else { "edit".into() },
                description: format!("{description}{location}"),
                category,
                reason: context
                    .step
                    .reasons
                    .get(&place)
                    .or_else(|| context.step.reasons.get(item).filter(|_| order_spotlight.is_some()))
                    .cloned(),
                spotlight: order_spotlight.is_some(),
                spotlight_why: order_spotlight,
                ..fact_base()
            },
        );
    }

    /// The fact text of a verified op of the edit, with the edits that the op explains.
    fn op_fact(&self, index: usize, edit: &Edit, item: &str, op: &str, claim_at: Option<Anchor>) -> Option<Explained> {
        let context = self.context;
        if op.contains(' ') || semilla_core::ops::op(op).is_none() {
            return None;
        }
        let mut claim = Claim {
            id: "derived".into(),
            op: op.to_string(),
            at: claim_at,
            args: serde_json::Map::default(),
        };
        if matches!(op, "add-early-exit" | "add-if")
            && let Some(cond) = edit.text_after.as_deref().and_then(condition)
        {
            claim.args.insert("cond".into(), serde_json::Value::String(cond));
        }
        let outcome = checks::check(context, &claim);
        if !(outcome.status.is_verified() && outcome.explains.contains(&index)) {
            return None;
        }
        let indexes = outcome.explains.iter().copied().filter(|&i| self.free(i)).collect();
        let text = match (edit.kind, &edit.text_before, &edit.text_after) {
            (EditKind::ItemAdded | EditKind::ItemRemoved, _, _) => self.item_text(edit, item),
            (_, Some(_), Some(_)) if matches!(op, "add-arm" | "add-alternative") && inserted(edit).is_some() => {
                format!("`{}`", inserted(edit).unwrap_or_default())
            }
            (_, Some(_), Some(_)) if moved_text(edit).is_some() => format!("moved {}", moved_text(edit).unwrap_or_default()),
            (_, Some(_), Some(_)) => {
                let (old, new) = short_pair(edit);
                format!("`{old}` → `{new}`")
            }
            (_, None, Some(_)) => format!("`{}`", short(edit.source_after.as_deref(), edit.text_after.as_deref())),
            (_, Some(_), None) => format!("`{}`", short(edit.source_before.as_deref(), edit.text_before.as_deref())),
            _ => String::new(),
        };
        let mut text = match operand_note(edit) {
            Some(label) => label.to_string(),
            None if stale_site(context.renames, context.after, edit).is_some() => {
                format!("{}: {}", words(op), stale_site(context.renames, context.after, edit).unwrap_or_default())
            }
            None if moved_text(edit).is_some() => format!("{}: {text}", words(op)),
            // A doc comment with no text on one side (batch 6a, A2).
            None if op == "edit-doc" && edit.text_before.as_deref().is_none_or(|side| side.trim().is_empty()) => {
                format!("added docs `{}`", short_pair(edit).1)
            }
            None if op == "edit-doc" && edit.text_after.as_deref().is_none_or(|side| side.trim().is_empty()) => {
                format!("removed docs `{}`", short_pair(edit).0)
            }
            None => format!("{} {text}", words(op)),
        };
        // The effect is a hint, and the text says so (design 8.8.1).
        if let Some(effect) = outcome.effect {
            let name = format!("{effect:?}").to_lowercase();
            match &outcome.witness {
                Some(witness) => {
                    let _ = write!(text, " (effect hint: {name}, example: {witness})");
                }
                None => {
                    let _ = write!(text, " (effect hint: {name})");
                }
            }
        }
        Some(Explained {
            indexes,
            category: outcome.category,
            description: text,
        })
    }

    /// The fact of a new or removed impl block lists its members (design 36.2).
    fn item_text(&self, edit: &Edit, item: &str) -> String {
        let context = self.context;
        let ws = if edit.kind == EditKind::ItemAdded {
            context.after
        } else {
            context.before
        };
        let members = ws
            .items
            .get(item)
            .filter(|found| found.kind == semilla_syntax::ItemKind::Impl)
            .map_or_default(crate::impl_members_text);
        // A new or removed item that a different crate can use (design 36.2).
        let twin = crate::identity::twin_text(ws, item).map(|(text, _)| text);
        // A twin has the path of an item of the other tree: a different crate
        // can use the path before and after the step (design 38.3).
        let other = if edit.kind == EditKind::ItemAdded {
            context.before
        } else {
            context.after
        };
        let api = crate::item_api_note(ws, other, item, edit.kind == EditKind::ItemAdded)
            .filter(|_| twin.is_none())
            .map_or_default(|label| format!(" ({label})"));
        // The kind of the entity, if the other side has a different entity
        // with the same path (design 37.1).
        let kind =
            different_entities(context, item).map_or_default(|(old, new)| format!(" ({})", if edit.kind == EditKind::ItemAdded { new } else { old }));
        // A twin that the step adds or removes (design 38.3): its condition
        // and its body.
        let twin = twin.unwrap_or_default();
        format!("`{item}`{kind}{twin}{members}{api}")
    }

    /// A removed `if` that keeps one branch (`remove-if`): the first branch that a verified claim
    /// keeps, `else` before `then`.
    fn remove_if_fact(&self, index: usize, edit: &Edit, anchor: Option<&Anchor>) -> Option<Explained> {
        for keep in ["else", "then"] {
            let mut claim = Claim {
                id: "derived".into(),
                op: "remove-if".into(),
                at: anchor.cloned(),
                args: serde_json::Map::default(),
            };
            claim.args.insert("keep".into(), serde_json::Value::String(keep.into()));
            let outcome = checks::check(self.context, &claim);
            if outcome.status.is_verified() && outcome.explains.contains(&index) {
                let (old, new) = short_pair(edit);
                return Some(Explained {
                    indexes: outcome.explains.iter().copied().filter(|&i| self.free(i)).collect(),
                    category: outcome.category,
                    description: format!("removed `if`, kept the `{keep}` branch: `{old}` → `{new}`"),
                });
            }
        }
        None
    }

    /// The general text of an edit with no op, no local constant, and no local member order.
    fn general_text(&self, edit: &Edit) -> String {
        let context = self.context;
        let node = edit.node_after.or(edit.node_before).unwrap_or("code");
        let (old, new) = short_pair(edit);
        match operand_note(edit) {
            Some(label) => label.to_string(),
            None if stale_site(context.renames, context.after, edit).is_some() => {
                format!("changed {node}: {}", stale_site(context.renames, context.after, edit).unwrap_or_default())
            }
            None if moved_text(edit).is_some() => format!("moved {node}: {}", moved_text(edit).unwrap_or_default()),
            // An operator expression that is a statement has no op: use the words of
            // `replace-expression`.
            None if matches!(node, "binary" | "unary") => format!("changed expression `{old}` → `{new}`"),
            // A doc comment of a renamed or moved item: the words of each other doc fact.
            // A side with no text is no side (batch 6a, A2).
            None if edit.kind == EditKind::Docs && edit.text_before.as_deref().is_none_or(|text| text.trim().is_empty()) => {
                format!("added docs `{new}`")
            }
            None if edit.kind == EditKind::Docs && edit.text_after.as_deref().is_none_or(|text| text.trim().is_empty()) => {
                format!("removed docs `{old}`")
            }
            None if edit.kind == EditKind::Docs => format!("changed docs `{old}` → `{new}`"),
            // An item in a function body with no text on one side: the item is new, or it
            // is gone (batch 7b, part 5.7).
            None if node == "item_stmt" && edit.text_before.as_deref().is_none_or(|text| text.trim().is_empty()) => format!("added item `{new}`"),
            None if node == "item_stmt" && edit.text_after.as_deref().is_none_or(|text| text.trim().is_empty()) => {
                format!("removed item `{old}`")
            }
            // R72.1-1 (part d): an edit of a full match arm.
            None if node == "arm" && edit.kind == EditKind::Inserted => format!("added match arm `{new}`"),
            None if node == "arm" && edit.kind == EditKind::Deleted => format!("removed match arm `{old}`"),
            None if node == "arm" => format!("changed match arm `{old}` → `{new}`"),
            // Each other node with no text on one side: the text does not show an empty side.
            None if old.is_empty() && !new.is_empty() => format!("added `{node}` `{new}`"),
            None if new.is_empty() && !old.is_empty() => format!("removed `{node}` `{old}`"),
            None if node == "item_stmt" => format!("changed item: `{old}` → `{new}`"),
            None => format!("changed {node}: `{old}` → `{new}`"),
        }
    }

    /// The place of the fact of an edit. An edit inside a moved statement shows at its new path:
    /// the reviewer reads the new code (design 41.6, fix round 1). An edit in a renamed or moved
    /// item shows at the new path (design 36.1). The steps of the path are the steps before the
    /// step, as for each other edit.
    fn shown_anchor(&self, edit: &Edit, anchor: Option<Anchor>, moved_places: &[&Anchor]) -> Option<Anchor> {
        let inside_move = edit.before.as_ref().is_some_and(|at| {
            moved_places
                .iter()
                .any(|place| place.item == at.item && at.path.len() > place.path.len() && at.path.starts_with(&place.path))
        });
        let anchor = if inside_move && edit.after.is_some() {
            edit.after.clone()
        } else {
            anchor
        };
        anchor.map(|mut anchor| {
            if let Some(new) = self.context.renames.items.get(&anchor.item).filter(|_| edit.kind != EditKind::Inserted) {
                anchor.item = new.clone();
            }
            anchor
        })
    }
}
