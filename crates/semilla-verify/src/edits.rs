//! The edit facts (design 24.2, rules 1 to 3): each edit that no claim and no type-level fact
//! explains gets a derived fact.
//!
//! - The shape rules of the hints and the checkers of the old ops are the machinery. The fact text
//!   uses the words of the op: "added early exit `…`", "changed literal `200` → `170`".
//! - An edit with no exact shape gets the general fact "changed NODE: `A` → `B`".
//! - Each edit is its own fact with its text and its category (design 35). The compare result
//!   comes later, from the MIR compare. An equal compare never hides the text of an edit.
//! - Only a rename of a local variable folds the edits of its body under one fact. A moved
//!   statement, an extracted variable, and an inlined variable (design 41) are one fact each.
//!   A moved statement has the category of its statement form; a variable has `move`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::{Anchor, Category, Claim, Compare, Fact};
use semilla_syntax::tree::one_line;
use semilla_syntax::{Edit, EditKind, Refactor, Workspace};

use crate::checks::{self, Context};

/// The words of an op for the fact text.
fn words(op: &str) -> String {
    match op {
        "add-early-exit" => "added early exit".into(),
        "add-let" => "added `let`".into(),
        "add-if" => "added `if`".into(),
        "add-match" => "added `match`".into(),
        "add-loop" => "added loop".into(),
        "add-return" => "added `return`".into(),
        "add-break" => "added `break`".into(),
        "add-continue" => "added `continue`".into(),
        "add-macro-statement" => "added macro statement".into(),
        "add-expression-statement" => "added statement".into(),
        "delete-statement" => "deleted statement".into(),
        "move-statement" => "moved statement".into(),
        "add-item" => "added".into(),
        "remove-item" => "removed".into(),
        "edit-doc" => "changed docs".into(),
        "change-literal" => "changed literal".into(),
        "change-path" => "changed path".into(),
        "change-operator" => "changed operator".into(),
        "add-arm" => "added match arm".into(),
        "remove-arm" => "removed match arm".into(),
        "move-arm" => "moved match arm".into(),
        "replace-arm" => "changed match arm".into(),
        "add-alternative" => "added pattern alternative".into(),
        "change-signature" => "changed macro or signature".into(),
        "replace-expression" => "changed expression".into(),
        "replace-pattern" => "changed pattern".into(),
        "replace-type" => "changed type".into(),
        other => other.replace('-', " "),
    }
}

/// The text of an edit for a fact with no check of the op: the words of the suggested op (or
/// "changed NODE") and the two sides, with the place.
#[must_use]
pub fn display_text(edit: &Edit) -> String {
    if let Some((text, _)) = edit.anchor().and_then(|anchor| crate::facts::doc_test_fact(&anchor.item, edit)) {
        return text;
    }
    let op = crate::hints::suggest(edit);
    let (old, new) = short_pair(edit);
    let sides = match (&edit.text_before, &edit.text_after) {
        (Some(_), Some(_)) => format!("`{old}` → `{new}`"),
        (None, Some(_)) => format!("`{new}`"),
        (Some(_), None) => format!("`{old}`"),
        _ => String::new(),
    };
    let what = if op == "replace-arm" || (!op.contains(' ') && semilla_core::ops::op(op).is_some()) {
        words(op)
    } else {
        format!(
            "changed {}:",
            edit.node_after
                .or(edit.node_before)
                .map_or("code", |node| if node == "item_stmt" { "item" } else { node })
        )
    };
    let location = edit.anchor().filter(|a| !a.path.is_empty()).map_or_default(|a| format!(" at `{a}`"));
    if let Some(note) = operand_note(edit) {
        return format!("{note}{location}");
    }
    if edit.kind == EditKind::Visibility {
        let side = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty()).unwrap_or_else(|| "private".into());
        return format!("changed visibility: `{}` → `{}`", side(&edit.text_before), side(&edit.text_after));
    }
    if let Some(moved) = moved_text(edit) {
        return format!("moved {}: {moved}", edit.node_after.or(edit.node_before).unwrap_or("code"));
    }
    // An item in a function body with no text on one side (batch 7b, part 5.7): the item is
    // new, or it is gone. The text does not show an empty side.
    if edit.node_after.or(edit.node_before) == Some("item_stmt") {
        let empty = |text: &Option<String>| text.as_deref().is_none_or(|text| text.trim().is_empty());
        match (empty(&edit.text_before), empty(&edit.text_after)) {
            (true, false) => return format!("added item `{new}`{location}"),
            (false, true) => return format!("removed item `{old}`{location}"),
            _ => {}
        }
    }
    // A doc comment with no text on one side: the words of each other doc fact (batch 6a, A2).
    if edit.kind == EditKind::Docs && what == "changed docs" {
        let empty = |text: &Option<String>| text.as_deref().is_none_or(|text| text.trim().is_empty());
        match (empty(&edit.text_before), empty(&edit.text_after)) {
            (true, false) => return format!("added docs `{new}`{location}"),
            (false, true) => return format!("removed docs `{old}`{location}"),
            _ => {}
        }
    }
    format!("{what} {sides}{location}")
}

/// The note of an operand chain edit: "added operand `+ c`" (C2; the diff makes it).
fn operand_note(edit: &Edit) -> Option<&str> {
    edit.note
        .as_deref()
        .filter(|_| edit.node_before == Some("binary") && edit.node_after == Some("binary"))
}

/// The full source text for a fact (design 54.7: a fact text has no cut): the source when it
/// exists (D9: the display shows the source, not a const value), else the token text.
fn short(source: Option<&str>, text: Option<&str>) -> String {
    semilla_syntax::tree::full(source.or(text).unwrap_or_default())
}

/// The text of a moved node (batch 5n, B1): the node and its two places. The two sides of a move
/// have the same text, so "`a` → `a`" says nothing. `None` for an edit that is not a move.
fn moved_text(edit: &Edit) -> Option<String> {
    let (Some(before), Some(after)) = (&edit.before, &edit.after) else {
        return None;
    };
    let (old, new) = full_pair(edit);
    if edit.kind != EditKind::Moved && (old.is_empty() || old != new) {
        return None;
    }
    let mut text = short(edit.source_after.as_deref(), edit.text_after.as_deref());
    // Design 54.7: a statement that only gets or loses its `;` shows the two sides. The source
    // text of an expression statement stops before the `;` (design 52.1), and the token text
    // of the statement has it.
    let has = |text: &Option<String>| text.as_deref().is_some_and(|text| text.trim_end().ends_with(';'));
    if has(&edit.text_before) != has(&edit.text_after) {
        let side = |source: &Option<String>, token_text: &Option<String>| {
            let side = short(source.as_deref(), token_text.as_deref());
            // The `;` goes before the end mark of a block text.
            let mark = semilla_core::text::LINE_MARK;
            let (body, end) = match side.strip_suffix(mark) {
                Some(body) => (body, mark.to_string()),
                None => (side.as_str(), String::new()),
            };
            if has(token_text) && !body.ends_with(';') {
                format!("{body};{end}")
            } else {
                side
            }
        };
        text = format!(
            "{}` → `{}",
            side(&edit.source_before, &edit.text_before),
            side(&edit.source_after, &edit.text_after)
        );
    }
    let place = |anchor: &Anchor| anchor.path.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join("/");
    Some(if before == after {
        format!("`{text}` in `{before}` (line {} after the step)", edit.line)
    } else if before.item == after.item {
        format!("`{text}` from `{}` to `{}` in `{}`", place(before), place(after), before.item)
    } else {
        format!("`{text}` from `{before}` to `{after}`")
    })
}

/// Design 51, rule R4: the text of an edit with two equal sides at a site of a rename. The map
/// of the rename changes the old text, but the author did not change the place. The text says
/// what the old name gives at the place in the tree after the step: a different item, the
/// renamed item through a `use` line, a possible item of a macro call, or no item (the place
/// still names the old item). `None` for each other edit.
pub(crate) fn stale_site(renames: &semilla_syntax::Renames, tree_after: &Workspace, edit: &Edit) -> Option<String> {
    let (before, after) = (edit.before.as_ref()?, edit.after.as_ref()?);
    let (old, new) = (edit.text_before.as_deref()?, edit.text_after.as_deref()?);
    if edit.kind == EditKind::Moved || old.trim().is_empty() || old != new || before.path != after.path || !renames.exact() {
        return None;
    }
    let (start, end, to) = renames.spans(&before.item, old).into_iter().next()?;
    let (text, name) = (short(edit.source_before.as_deref(), edit.text_before.as_deref()), &old[start..end]);
    // The path that ends at the name. A member after `.` and a path with a generic argument
    // have no path that the tree resolves.
    let mut segments = vec![name];
    let mut head = old[..start].trim_end();
    let mut clear = !head.ends_with('.');
    while let Some(rest) = head.strip_suffix("::") {
        let rest = rest.trim_end();
        let at = rest
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        clear &= at < rest.len();
        segments.insert(0, &rest[at..]);
        head = rest[..at].trim_end();
    }
    let now = if clear {
        crate::sites::path_item(tree_after, &after.item, &segments)
    } else {
        None
    };
    Some(match now {
        Some(path) if renames.items.values().any(|renamed| *renamed == path) => {
            format!("`{text}` did not follow the rename to `{to}`: a `use` line gives the old name `{name}` to the renamed item `{path}`")
        }
        Some(path) => {
            format!("`{text}` now names a different item: `{name}` is `{path}` after the step (before the step: the item with the new name `{to}`)")
        }
        None => match crate::sites::macro_call_with(tree_after, name).filter(|_| clear) {
            Some(call) => format!(
                "`{text}` did not follow the rename to `{to}`: a call of the macro `{call}` has the old name `{name}` in its input and can make an item with this name"
            ),
            None => format!(
                "`{text}` still names the old item `{name}` (the place did not follow the rename to `{to}`; the syntax tree shows no other item with the old name for the place)"
            ),
        },
    })
}

fn short_pair(edit: &Edit) -> (String, String) {
    (
        short(edit.source_before.as_deref(), edit.text_before.as_deref()),
        short(edit.source_after.as_deref(), edit.text_after.as_deref()),
    )
}

/// The texts of a pair of texts with one line each. Design 54.7: a fact text has no cut, so
/// the two sides are the full texts.
pub(crate) fn short_texts(old: String, new: String) -> (String, String) {
    (old, new)
}

/// The two sides of an "old → new" fact text (batch 6a, A2). Each fact text with two sides
/// uses this function: the attributes, the generics, the where clause, the signature parts,
/// the `use` lines, the docs, and the values. Each side is the full text on one line
/// (design 54.7).
pub(crate) fn sides(old: &str, new: &str) -> (String, String) {
    short_texts(one_line(old), one_line(new))
}

/// The text "`OLD` → `NEW`" of two sides: see [`sides`].
pub(crate) fn sides_text(old: &str, new: &str) -> String {
    let (old, new) = sides(old, new);
    format!("`{old}` → `{new}`")
}

/// The full texts of a changed pair, on one line each.
fn full_pair(edit: &Edit) -> (String, String) {
    let full = |source: &Option<String>, text: &Option<String>| one_line(&source.clone().or_else(|| text.clone()).unwrap_or_default());
    (full(&edit.source_before, &edit.text_before), full(&edit.source_after, &edit.text_after))
}

/// The inserted text of a pair whose old text is the new text without one part (a new match arm),
/// or `None`.
fn inserted(edit: &Edit) -> Option<String> {
    let full = |source: &Option<String>, text: &Option<String>| one_line(&source.clone().or_else(|| text.clone()).unwrap_or_default());
    let (old, new) = (full(&edit.source_before, &edit.text_before), full(&edit.source_after, &edit.text_after));
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split(' ').collect(), new.split(' ').collect());
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    (prefix + suffix == a.len() && b.len() > a.len()).then(|| short(Some(b[prefix..b.len() - suffix].join(" ")).as_deref(), None))
}

/// The path of a `use` line before its last part (batch 6a, A4): `crate :: a ::` for
/// `use crate::a::{b, c};` and for `use crate::a::b;`. Two lines with the same text here are
/// the two sides of a changed line.
fn use_prefix(signature: &str) -> String {
    // The token `use`, not the letters: an attribute can have them (`unused_imports`).
    let tokens: Vec<&str> = signature.split_whitespace().collect();
    let start = tokens.iter().position(|token| *token == "use").map_or(0, |at| at + 1);
    let text: String = tokens[start..].concat();
    let text = text.as_str();
    match text.split_once('{') {
        Some((prefix, _)) => prefix.to_string(),
        None => text.rsplit_once("::").map_or_default(|(prefix, _)| format!("{prefix}::")),
    }
}

/// The text of the public name changes of a `use` fact, or an empty text for a line that
/// gives no public name.
fn names_text(names: Option<Vec<crate::NameChange>>) -> String {
    match names {
        None => String::new(),
        Some(names) if names.is_empty() => " (the public names are the same)".into(),
        Some(names) => format!(": {}", names.iter().map(|change| change.text.clone()).collect::<Vec<_>>().join("; ")),
    }
}

/// The category of an edit fact (design 40.5, 42): the category of its op, else `semantics`.
/// The category never depends on the compiled code: the same edit always gets the same
/// category.
fn category(op_category: Option<Category>) -> Category {
    op_category.unwrap_or(Category::Semantics)
}

/// Derives the edit facts. Sets `fact_of` for each edit that a new fact owns.
pub fn derive(context: &Context, owners: &[Option<usize>], fact_of: &mut [Option<usize>], facts: &mut Vec<Fact>) {
    let edits = context.edits;
    let start = facts.len();
    let free = |fact_of: &[Option<usize>], index: usize| owners[index].is_none() && fact_of[index].is_none();
    let item_of = |edit: &Edit| edit.anchor().map(|a| a.item.clone()).or_else(|| edit.item().map(str::to_string));

    // 0. The refactorings of the statement mapper (design 41): a moved statement, an extracted
    // variable, and an inlined variable. Each one is one fact with the category `move`. Each
    // other change of the statements has its own edit, so its own fact.
    let mut variables: BTreeMap<(String, bool, String), Vec<usize>> = BTreeMap::new();
    for (index, edit) in edits.iter().enumerate() {
        if !free(fact_of, index) {
            continue;
        }
        let Some(item) = item_of(edit) else { continue };
        match &edit.refactor {
            // A move of a body above the limit of the mapper (the rules of 8b) has no mark: it
            // is the same fact.
            _ if edit.kind == EditKind::Moved => {
                let (Some(before), Some(after)) = (&edit.before, &edit.after) else {
                    continue;
                };
                let mut after = after.clone();
                if let Some(new) = context.renames.items.get(&after.item) {
                    after.item = new.clone();
                }
                let text = short(edit.source_before.as_deref(), edit.text_before.as_deref());
                push(
                    facts,
                    fact_of,
                    &[index],
                    Fact {
                        at: Some(after.clone()),
                        file: edit.file.clone(),
                        part: "edit".into(),
                        // R72.1-3: the key of a pair by similarity.
                        // R72.1-1 (part d): a moved match arm names the arm, with the place of its
                        // pattern.
                        description: format!(
                            "moved {} `{text}` from `{before}` to `{after}`{}",
                            if edit.node_before == Some("arm") { "match arm" } else { "statement" },
                            edit.note.as_deref().map_or_default(|label| format!(" ({label})"))
                        ),
                        // Fix round 2 of 8c (design 41.7, 42): a move changes the order of
                        // execution, so a moved statement is `semantics`, as an added statement.
                        // An extracted or inlined variable keeps `move`.
                        category: Category::Semantics,
                        reason: context.step.reasons.get(&after.to_string()).cloned(),
                        ..fact_base()
                    },
                );
            }
            Some(Refactor::Extract { var, .. }) => variables.entry((item, false, var.clone())).or_default().push(index),
            Some(Refactor::Inline { var, .. }) => variables.entry((item, true, var.clone())).or_default().push(index),
            _ => {}
        }
    }
    for ((_, inline, var), indexes) in &variables {
        // The `let` of the variable: the inserted (extract) or the deleted (inline) statement.
        let declaration = indexes
            .iter()
            .copied()
            .find(|&i| matches!(edits[i].kind, EditKind::Inserted | EditKind::Deleted));
        let Some(declaration) = declaration else { continue };
        let edit = &edits[declaration];
        let expr = match &edit.refactor {
            Some(Refactor::Extract { expr, .. } | Refactor::Inline { expr, .. }) => expr.clone(),
            _ => String::new(),
        };
        let uses = indexes.len() - 1;
        let anchor = if *inline { edit.before.clone() } else { edit.after.clone() };
        let anchor = anchor.map(|mut anchor| {
            if let Some(new) = context.renames.items.get(&anchor.item) {
                anchor.item = new.clone();
            }
            anchor
        });
        let place = anchor.as_ref().map_or_default(|anchor| format!(" at `{anchor}`"));
        let what = if *inline { "inlined variable" } else { "extracted variable" };
        push(
            facts,
            fact_of,
            indexes,
            Fact {
                at: anchor.clone(),
                file: edit.file.clone(),
                part: "edit".into(),
                description: format!(
                    "{what} `{var}` = `{}` ({uses} use{}){place}",
                    semilla_syntax::tree::one_line(&expr),
                    if uses == 1 { "" } else { "s" }
                ),
                category: Category::Move,
                reason: anchor.and_then(|anchor| context.step.reasons.get(&anchor.to_string()).cloned()),
                ..fact_base()
            },
        );
    }

    // 1. A rename of a local variable: the edits of the body fold under one fact. The text of
    // the item changes only by the new names, so the fact text shows each edit (design 35).
    let mut by_item: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for index in (0..edits.len()).filter(|&i| free(fact_of, i)) {
        if let Some(item) = item_of(&edits[index]) {
            by_item.entry(item).or_default().push(index);
        }
    }
    for (item, indexes) in &by_item {
        // Only body edits fold: a doc or an item edit keeps its own fact.
        let body: Vec<usize> = indexes
            .iter()
            .copied()
            .filter(|&i| {
                matches!(
                    edits[i].kind,
                    EditKind::Replaced | EditKind::Modified | EditKind::Inserted | EditKind::Deleted | EditKind::Moved
                )
            })
            .collect();
        if body.is_empty() {
            continue;
        }
        let renamed = crate::hints::likely_local_renames(&body.iter().map(|&i| edits[i].clone()).collect::<Vec<_>>(), context.before, context.after);
        // The pattern `_` is not a local: `let _h = f();` → `let _ = f();` moves a drop. Such an
        // edit keeps its own fact ("changed pattern").
        if renamed.iter().any(|(owner, old, new)| owner == item && (old == "_" || new == "_")) {
            continue;
        }
        // Design 51, rule R5: the sites of a local are the bare names of the body. A member
        // after `.`, a path with `::`, and a literal are not its sites. If the map of the sites
        // does not give the new text, the names come from the binding places (rule 7 below),
        // and each other edit keeps its own fact.
        // A function with a new name or a new module has a different path before the step.
        let old_path = context.renames.items.iter().find(|(_, new)| *new == item).map_or(item, |(old, _)| old);
        let local_pairs: Vec<(String, String)> = renamed
            .iter()
            .filter(|(owner, _, _)| owner == item)
            .map(|(_, old, new)| (old.clone(), new.clone()))
            .collect();
        let explained = match (context.before.items.get(old_path), context.after.items.get(item)) {
            (Some(old), Some(new)) => crate::hints::locals_explain(context.renames, &local_pairs, old_path, &old.text, &new.text),
            _ => false,
        };
        let renamed = if explained { renamed } else { Vec::new() };
        let mut pairs: Vec<String> = renamed
            .iter()
            .filter(|(owner, _, _)| owner == item)
            .map(|(_, old, new)| format!("`{old}` → `{new}`"))
            .collect();
        let mut body = body;
        if pairs.is_empty() {
            // Design 36.1, rule 7: the body has other edits too. The binding places give the
            // name changes: a parameter rename, or a pattern edit that changes one name. The
            // edits that change only these names fold under the rename fact. Each other edit
            // keeps its own fact, with the full text of its two sides.
            let (Some(old_item), Some(new_item)) = (context.before.items.get(old_path), context.after.items.get(item)) else {
                continue;
            };
            let mut places: Vec<(String, String)> = facts
                .iter()
                .filter(|fact| fact.part == "parameter rename" && fact.at.as_ref().is_some_and(|at| at.item == *item || at.item == *old_path))
                .filter_map(|fact| {
                    let mut names = fact.description.split('`');
                    Some((names.nth(1)?.to_string(), names.nth(3)?.to_string()))
                })
                .collect();
            let is_pattern = |edit: &Edit| {
                edit.anchor().is_some_and(|anchor| {
                    anchor
                        .path
                        .last()
                        .is_some_and(|last| last.to_string() == "pat" || last.to_string().as_bytes().ends_with(b".pat"))
                })
            };
            places.extend(
                body.iter()
                    .filter(|&&i| is_pattern(&edits[i]))
                    .filter_map(|&i| crate::hints::pattern_name_change(edits[i].text_before.as_deref()?, edits[i].text_after.as_deref()?)),
            );
            // Design 52.2: an identifier pattern that is not a sure binding is a path. Its
            // edit keeps its own fact.
            places.retain(|(old, new)| {
                crate::sites::sure_binding(context.before, old_item, old) && crate::sites::sure_binding(context.after, new_item, new)
            });
            let renamed = crate::hints::local_renames_with_edits(old_item, new_item, &places);
            // An edit also folds if the renames of the step and the names of the locals give its
            // new text (design 51): `S { old: old }` with a renamed field and a renamed local.
            body.retain(|&i| {
                let (old, new) = (
                    edits[i].text_before.as_deref().unwrap_or(""),
                    edits[i].text_after.as_deref().unwrap_or(""),
                );
                crate::hints::only_names_change(old, new, &renamed)
                    || (edits[i].kind != EditKind::Moved
                        && !old.is_empty()
                        && crate::hints::locals_explain(context.renames, &renamed, old_path, old, new))
            });
            // Only the names that an edit of the body shows.
            let shown = |pair: &(String, String)| {
                body.iter()
                    .any(|&i| crate::hints::code_words(edits[i].text_before.as_deref().unwrap_or("")).contains(&pair.0.as_str()))
            };
            pairs = renamed
                .iter()
                .filter(|pair| shown(pair))
                .map(|(old, new)| format!("`{old}` → `{new}`"))
                .collect();
            if pairs.is_empty() || body.is_empty() {
                continue;
            }
        }
        let what = if pairs.len() == 1 { "renamed local" } else { "renamed locals" };
        push(
            facts,
            fact_of,
            &body,
            Fact {
                at: Some(Anchor::item(item)),
                file: edits[body[0]].file.clone(),
                part: "body".into(),
                description: format!("`{item}`: {what} {}, {} edit(s)", pairs.join(", "), body.len()),
                category: Category::Rename,
                ..fact_base()
            },
        );
    }

    // The `use` lines (batch 6a, A4). A changed line is the pair of a removed line and an
    // added line of one module with the same visibility and the same path before the braces.
    // Each other line is a removed line or an added line. A fact has the text of its line. A
    // `pub use` line that a different crate can use also gives the public names.
    let is_use = |edit: &Edit| {
        matches!(edit.kind, EditKind::ItemRemoved | EditKind::ItemAdded)
            && (edit.attr_before.as_deref() == Some("use") || edit.attr_after.as_deref() == Some("use"))
    };
    let use_item = |edit: &Edit| -> Option<&semilla_syntax::Item> {
        match edit.kind {
            EditKind::ItemRemoved => context.before.items.get(&edit.before.as_ref()?.item),
            _ => context.after.items.get(&edit.after.as_ref()?.item),
        }
    };
    let line_text = |edit: &Edit| {
        one_line(edit.source_before.as_deref().or(edit.source_after.as_deref()).unwrap_or(""))
            .trim()
            .to_string()
    };
    let use_edits: Vec<usize> = (0..edits.len())
        .filter(|&i| free(fact_of, i) && is_use(&edits[i]) && item_of(&edits[i]).is_some())
        .collect();
    let mut paired: BTreeSet<usize> = BTreeSet::new();
    for &index in use_edits.iter().filter(|&&i| edits[i].kind == EditKind::ItemRemoved) {
        let edit = &edits[index];
        let item = item_of(edit).unwrap_or_default();
        let module = item.rsplit_once("::").map_or_default(|(owner, _)| owner.to_string());
        let key = use_item(edit).map(|item| (item.vis.replace(' ', ""), use_prefix(&item.signature)));
        let same_module = |j: usize| {
            edits[j].kind == EditKind::ItemAdded
                && !paired.contains(&j)
                && free(fact_of, j)
                && item_of(&edits[j]).is_some_and(|other| other.rsplit_once("::").map(|(owner, _)| owner) == Some(module.as_str()))
        };
        // The same line with a different visibility or attribute is one changed line (batch 6a, A6).
        let signature = use_item(edit).map(|item| item.signature.clone());
        let added = use_edits
            .iter()
            .copied()
            .find(|&j| same_module(j) && signature.is_some() && use_item(&edits[j]).map(|item| item.signature.clone()) == signature)
            .or_else(|| {
                use_edits.iter().copied().find(|&j| {
                    same_module(j) && key.is_some() && use_item(&edits[j]).map(|item| (item.vis.replace(' ', ""), use_prefix(&item.signature))) == key
                })
            });
        let names = crate::pub_use_changes(
            context.before,
            context.after,
            edit.before.as_ref().map(|a| a.item.as_str()),
            added.and_then(|j| edits[j].after.as_ref()).map(|a| a.item.as_str()),
        );
        let (description, indexes) = match added {
            Some(added) => {
                paired.insert(added);
                // Design 51, rule R4: a line with no change that names a renamed item.
                let text = if line_text(edit) == line_text(&edits[added]) {
                    format!(
                        "the `use` line still names the old item (the line did not follow the rename): `{}`{}",
                        semilla_syntax::tree::one_line(&line_text(edit)),
                        in_module(&item)
                    )
                } else {
                    format!(
                        "changed `use` line: {}{}",
                        sides_text(&line_text(edit), &line_text(&edits[added])),
                        in_module(&item)
                    )
                };
                (text, vec![index, added])
            }
            None => (
                format!(
                    "removed `use` line: `{}`{}",
                    semilla_syntax::tree::one_line(&line_text(edit)),
                    in_module(&item)
                ),
                vec![index],
            ),
        };
        let at = added.and_then(|j| item_of(&edits[j])).unwrap_or(item.clone());
        push(
            facts,
            fact_of,
            &indexes,
            Fact {
                at: Some(Anchor::item(&at)),
                file: edit.file.clone(),
                part: "edit".into(),
                description: format!("{description}{}", names_text(names)),
                category: Category::Import,
                reason: context.step.reasons.get(&at).cloned(),
                ..fact_base()
            },
        );
    }
    for &index in use_edits.iter().filter(|&&i| edits[i].kind == EditKind::ItemAdded) {
        if !free(fact_of, index) {
            continue;
        }
        let edit = &edits[index];
        let item = item_of(edit).unwrap_or_default();
        let names = crate::pub_use_changes(context.before, context.after, None, edit.after.as_ref().map(|a| a.item.as_str()));
        push(
            facts,
            fact_of,
            &[index],
            Fact {
                at: Some(Anchor::item(&item)),
                file: edit.file.clone(),
                part: "edit".into(),
                description: format!(
                    "added `use` line: `{}`{}{}",
                    semilla_syntax::tree::one_line(&line_text(edit)),
                    in_module(&item),
                    names_text(names)
                ),
                category: Category::Import,
                reason: context.step.reasons.get(&item).cloned(),
                ..fact_base()
            },
        );
    }

    // 2. Each other free edit: the shape of an old op, else the general fact.
    let moved_places: Vec<&Anchor> = edits
        .iter()
        .filter(|edit| edit.kind == EditKind::Moved)
        .filter_map(|edit| edit.before.as_ref())
        .collect();
    for (index, edit) in edits.iter().enumerate() {
        if !free(fact_of, index) {
            continue;
        }
        let Some(item) = item_of(edit) else { continue };
        // A removed and an added item with the same path (a changed `use` line): one fact (D12).
        if edit.kind == EditKind::ItemRemoved {
            let added = (0..edits.len())
                .find(|&j| j != index && free(fact_of, j) && edits[j].kind == EditKind::ItemAdded && edits[j].item() == Some(item.as_str()));
            // Two entities of a different kind with one path (design 37.1): the old entity is
            // removed, and the new entity is added. Each one keeps its own fact.
            let added = added.filter(|_| different_entities(context, &item).is_none());
            if let Some(added) = added {
                let full = |text: &Option<String>| one_line(&text.clone().unwrap_or_default());
                let is_use = edit.attr_before.as_deref() == Some("use") || item.contains("::use#");
                let what = if is_use { "`use` line" } else { "item" };
                let is_macro = [context.before, context.after]
                    .iter()
                    .any(|ws| ws.items.get(&item).is_some_and(|found| found.kind == semilla_syntax::ItemKind::Macro));
                push(
                    facts,
                    fact_of,
                    &[index, added],
                    Fact {
                        at: Some(Anchor::item(&item)),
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
                        reason: context.step.reasons.get(&item).cloned(),
                        ..fact_base()
                    },
                );
                continue;
            }
        }
        // A doc test is code (brief 5h, B1): `cargo test` compiles and runs each code block of a
        // doc comment. The fact has the category `docs`, the words "doc test" in its text, and
        // the diff of the full doc lines.
        if let Some((description, content)) = crate::facts::doc_test_fact(&item, edit) {
            push(
                facts,
                fact_of,
                &[index],
                Fact {
                    at: Some(Anchor::item(&item)),
                    file: edit.file.clone(),
                    part: "doc test".into(),
                    description,
                    content: Some(content),
                    category: Category::Docs,
                    reason: context.step.reasons.get(&item).cloned(),
                    ..fact_base()
                },
            );
            continue;
        }
        // R68.5-1: a new method of an existing trait impl that overrides a default method, or a
        // removed override. The impl had the method before (or keeps it after) with the default
        // body: the behavior of the impl changes, and the API does not.
        if matches!(edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved)
            && let Some((description, _)) = crate::overrides::override_text(context.before, context.after, &item, edit.kind == EditKind::ItemAdded)
        {
            push(
                facts,
                fact_of,
                &[index],
                Fact {
                    at: Some(Anchor::item(&item)),
                    file: edit.file.clone(),
                    part: crate::overrides::OVERRIDE_PART.into(),
                    description,
                    category: Category::Semantics,
                    reason: context.step.reasons.get(&item).cloned(),
                    ..fact_base()
                },
            );
            continue;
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
            push(
                facts,
                fact_of,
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
            continue;
        }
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
        let mut explained = vec![index];
        let mut description = None;
        let mut op_category = None;
        if !op.contains(' ') && semilla_core::ops::op(op).is_some() {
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
            if outcome.status.is_verified() && outcome.explains.contains(&index) {
                explained = outcome.explains.iter().copied().filter(|&i| free(fact_of, i)).collect();
                op_category = outcome.category;
                let text = match (edit.kind, &edit.text_before, &edit.text_after) {
                    // The fact of a new or removed impl block lists its members (design 36.2).
                    (EditKind::ItemAdded | EditKind::ItemRemoved, _, _) => {
                        let ws = if edit.kind == EditKind::ItemAdded {
                            context.after
                        } else {
                            context.before
                        };
                        let members = ws
                            .items
                            .get(item.as_str())
                            .filter(|found| found.kind == semilla_syntax::ItemKind::Impl)
                            .map_or_default(crate::impl_members_text);
                        // A new or removed item that a different crate can use (design 36.2).
                        let twin = crate::identity::twin_text(ws, &item).map(|(text, _)| text);
                        // A twin has the path of an item of the other tree: a different crate
                        // can use the path before and after the step (design 38.3).
                        let api = crate::item_api_note(ws, &item, edit.kind == EditKind::ItemAdded)
                            .filter(|_| twin.is_none())
                            .map_or_default(|label| format!(" ({label})"));
                        // The kind of the entity, if the other side has a different entity
                        // with the same path (design 37.1).
                        let kind = different_entities(context, &item)
                            .map_or_default(|(old, new)| format!(" ({})", if edit.kind == EditKind::ItemAdded { new } else { old }));
                        // A twin that the step adds or removes (design 38.3): its condition
                        // and its body.
                        let twin = twin.unwrap_or_default();
                        format!("`{item}`{kind}{twin}{members}{api}")
                    }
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
                description = Some(text);
            }
        }
        // A removed `if` that keeps one branch (`remove-if`): try each branch.
        if description.is_none() && edit.text_before.as_deref().is_some_and(|t| t.trim_start().starts_with("if ")) {
            for keep in ["else", "then"] {
                let mut claim = Claim {
                    id: "derived".into(),
                    op: "remove-if".into(),
                    at: anchor.clone(),
                    args: serde_json::Map::default(),
                };
                claim.args.insert("keep".into(), serde_json::Value::String(keep.into()));
                let outcome = checks::check(context, &claim);
                if outcome.status.is_verified() && outcome.explains.contains(&index) {
                    explained = outcome.explains.iter().copied().filter(|&i| free(fact_of, i)).collect();
                    op_category = outcome.category;
                    let (old, new) = short_pair(edit);
                    description = Some(format!("removed `if`, kept the `{keep}` branch: `{old}` → `{new}`"));
                    break;
                }
            }
        }
        // A constant in a function body follows the rule of a constant of a module (design 36.2).
        let local_const = if description.is_none() {
            local_const_change(edit, context.renames.items.get(&item).unwrap_or(&item))
        } else {
            None
        };
        let is_local_const = local_const.is_some();
        let description = description.or(local_const);
        // A member order of a type in a function body follows the rule of a type of a module
        // (design 36.5).
        let local_order = if description.is_none() {
            local_member_order(edit, context.renames.items.get(&item).unwrap_or(&item))
        } else {
            None
        };
        let (is_local_order, order_spotlight) = (local_order.is_some(), local_order.as_ref().and_then(|(_, why)| why.clone()));
        let description = description.or(local_order.map(|(text, _)| text));
        let description = description.unwrap_or_else(|| {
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
        });
        // An edit inside a moved statement shows at its new path: the reviewer reads the new
        // code (design 41.6, fix round 1).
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
        // An edit in a renamed or moved item shows at the new path (design 36.1). The steps of
        // the path are the steps before the step, as for each other edit.
        let anchor = anchor.map(|mut anchor| {
            if let Some(new) = context.renames.items.get(&anchor.item).filter(|_| edit.kind != EditKind::Inserted) {
                anchor.item = new.clone();
            }
            anchor
        });
        let place = anchor.clone().map_or_else(|| item.clone(), |a| a.to_string());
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
        push(
            facts,
            fact_of,
            &explained,
            Fact {
                at: anchor.clone().or_else(|| Some(Anchor::item(&item))),
                file: edit.file.clone(),
                part: if is_local_order { "member order".into() } else { "edit".into() },
                description: format!("{description}{location}"),
                category,
                reason: context
                    .step
                    .reasons
                    .get(&place)
                    .or_else(|| context.step.reasons.get(&item).filter(|_| order_spotlight.is_some()))
                    .cloned(),
                spotlight: order_spotlight.is_some(),
                spotlight_why: order_spotlight,
                ..fact_base()
            },
        );
    }
    crate::inner::compare(edits, fact_of, facts, start);
}

/// The module of a `use` line for its fact text (design 38.8): " in `a::b`". The path of a
/// `use` item is its module and a position (`a::b::use#3`).
fn in_module(item: &str) -> String {
    item.rsplit_once("::").map_or_default(|(module, _)| format!(" in `{module}`"))
}

/// The kind words of the two entities with the path `item`, if the path names an entity of a
/// different kind on each side (design 37.1): a trait and a struct, a method of a trait and a
/// method of an inherent impl. `None` for a `use` line, for a macro, and for one entity.
fn different_entities(context: &Context, item: &str) -> Option<(String, String)> {
    use semilla_syntax::ItemKind;
    let (old, new) = (context.before.items.get(item)?, context.after.items.get(item)?);
    if [old.kind, new.kind]
        .iter()
        .any(|kind| matches!(kind, ItemKind::Use | ItemKind::Macro | ItemKind::Other))
    {
        return None;
    }
    let (old_trait, new_trait) = (
        semilla_syntax::diff::in_trait(context.before, item),
        semilla_syntax::diff::in_trait(context.after, item),
    );
    if old.kind == new.kind && old_trait == new_trait {
        return None;
    }
    let words = |kind: ItemKind, in_trait: bool| -> String {
        match kind {
            ItemKind::Fn if in_trait => "a method of a trait".into(),
            ItemKind::Fn
                if item
                    .rsplit_once("::")
                    .is_some_and(|(owner, _)| owner.rsplit("::").next().is_some_and(|name| name.starts_with(char::is_uppercase))) =>
            {
                "a method of an impl".into()
            }
            ItemKind::Fn => "a function".into(),
            ItemKind::Struct => "a struct".into(),
            ItemKind::Enum => "an enum".into(),
            ItemKind::Trait => "a trait".into(),
            ItemKind::Impl => "an impl".into(),
            ItemKind::Const => "a constant".into(),
            ItemKind::Static => "a static".into(),
            ItemKind::Type => "a type alias".into(),
            ItemKind::Mod => "a module".into(),
            ItemKind::Field => "a field".into(),
            ItemKind::Variant => "a variant".into(),
            ItemKind::Use | ItemKind::Macro | ItemKind::Other => "an item".into(),
        }
    };
    Some((words(old.kind, old_trait), words(new.kind, new_trait)))
}

/// The text of a changed value of a `const` or `static` statement in a function body (design
/// 36.2): "value of `MAX` (in `m::f`) changed: 32 → 64". `None` for each other edit, and for a
/// changed name or type: that edit keeps the general text.
fn local_const_change(edit: &Edit, function: &str) -> Option<String> {
    if edit.node_before != Some("item_stmt") || edit.node_after != Some("item_stmt") {
        return None;
    }
    let parts = |text: &Option<String>| -> Option<(String, String, String)> {
        use ast::HasName;
        use semilla_syntax::rs::{ast, compare_opt};
        match semilla_syntax::rs::parse_item(text.as_deref()?)? {
            ast::Item::Const(item) => Some((
                item.name()?.text().to_string(),
                compare_opt(item.ty().as_ref()),
                compare_opt(item.body().as_ref()),
            )),
            ast::Item::Static(item) => Some((
                item.name()?.text().to_string(),
                compare_opt(item.ty().as_ref()),
                compare_opt(item.body().as_ref()),
            )),
            _ => None,
        }
    };
    let (old, new) = (
        parts(&edit.source_before).or_else(|| parts(&edit.text_before))?,
        parts(&edit.source_after).or_else(|| parts(&edit.text_after))?,
    );
    if old.0 != new.0 || old.1 != new.1 || old.2 == new.2 {
        return None;
    }
    let text = crate::facts::long_value_description(&old.0, &old.2, &new.2)
        .map(|text| text.replacen(&format!("`{}`", old.0), &format!("`{}` (in `{function}`)", old.0), 1));
    Some(text.unwrap_or_else(|| format!("value of `{}` (in `{function}`) changed: {} → {}", old.0, old.2, new.2)))
}

/// The text of a changed member order of an `enum` or a `struct` in a function body (batch 7b,
/// part 5.10), and the cause of a spotlight. The rule is the rule of a type of a module: the
/// members that the two sides have are in a different order. `None` for each other edit.
fn local_member_order(edit: &Edit, function: &str) -> Option<(String, Option<String>)> {
    if edit.node_before != Some("item_stmt") || edit.node_after != Some("item_stmt") {
        return None;
    }
    // The name, the member names, the attribute text, and the text with the members in the
    // order of their names.
    let parts = |text: &Option<String>| -> Option<(String, bool, Vec<String>, String, String)> {
        use ast::{HasAttrs, HasName};
        use semilla_syntax::rs::{AstNode, SyntaxNode, ast, compare};
        // The text with the members in the order of their names.
        let sorted = |item: &SyntaxNode, list: &SyntaxNode, mut members: Vec<(String, String)>| -> String {
            members.sort();
            let head = semilla_syntax::tt::text_without(item, &[list.text_range().cover_offset(item.text_range().end())]);
            format!(
                "{head} {{ {} }}",
                members.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(" , ")
            )
        };
        let attrs = |item: &dyn HasAttrs| item.attrs_with_doc().map(|attr| compare(&attr)).collect::<Vec<_>>().join(" ");
        match semilla_syntax::rs::parse_item(text.as_deref()?)? {
            ast::Item::Enum(item) => {
                let list = item.variant_list()?;
                let names: Vec<String> = list
                    .variants()
                    .map(|variant| variant.name().map_or_default(|name| name.text().to_string()))
                    .collect();
                let members = list
                    .variants()
                    .map(|variant| (variant.name().map_or_default(|name| name.text().to_string()), compare(&variant)))
                    .collect();
                Some((
                    item.name()?.text().to_string(),
                    true,
                    names,
                    attrs(&item),
                    sorted(item.syntax(), list.syntax(), members),
                ))
            }
            ast::Item::Struct(item) => {
                let Some(ast::FieldList::RecordFieldList(list)) = item.field_list() else {
                    return None;
                };
                let names: Vec<String> = list
                    .fields()
                    .filter_map(|field| field.name().map(|name| name.text().to_string()))
                    .collect();
                let members = list
                    .fields()
                    .map(|field| (field.name().map_or_default(|name| name.text().to_string()), compare(&field)))
                    .collect();
                Some((
                    item.name()?.text().to_string(),
                    false,
                    names,
                    attrs(&item),
                    sorted(item.syntax(), list.syntax(), members),
                ))
            }
            _ => None,
        }
    };
    let (old, new) = (
        parts(&edit.source_before).or_else(|| parts(&edit.text_before))?,
        parts(&edit.source_after).or_else(|| parts(&edit.text_after))?,
    );
    if old.0 != new.0 || old.1 != new.1 {
        return None;
    }
    let kept_old: Vec<&String> = old.2.iter().filter(|name| new.2.contains(name)).collect();
    let kept_new: Vec<&String> = new.2.iter().filter(|name| old.2.contains(name)).collect();
    if kept_old == kept_new {
        return None;
    }
    let values = if old.1 {
        "; the discriminant values of the variants with no explicit value change"
    } else {
        ""
    };
    let mut text = format!(
        "member order of `{}` (in `{function}`): `{}` → `{}`{values}",
        old.0,
        old.2.join(", "),
        new.2.join(", ")
    );
    // A second change of the item: the fact shows the two sides of the full item.
    if old.4 != new.4 {
        let (before, after) = full_pair(edit);
        let _ = write!(text, "; the item has a second change: {}", sides_text(&before, &after));
    }
    // R65.3-3: a derive, an attribute macro, or `#[repr]` reads the order.
    let why = crate::facts::order_reader(&old.3).or_else(|| crate::facts::order_reader(&new.3));
    Some((text, why))
}

/// The text of the condition of an inserted `if`.
fn condition(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("if ")?;
    let end = rest.find('{')?;
    Some(rest[..end].trim().to_string())
}

fn fact_base() -> Fact {
    Fact {
        status: "derived".into(),
        ..Default::default()
    }
}

fn push(facts: &mut Vec<Fact>, fact_of: &mut [Option<usize>], indexes: &[usize], mut fact: Fact) {
    fact.id = format!("f{}", facts.len() + 1);
    for &index in indexes {
        fact_of[index] = Some(facts.len());
    }
    facts.push(fact);
}

/// The type change of a fact: the old type, the new type, and the text of each site. `None` for a
/// fact with another change (a new name, two different type changes, a text with a cut).
fn type_change(fact: &Fact) -> Option<(String, String, Vec<String>)> {
    let at = fact.at.as_ref()?;
    // The note of a public API change is not a part of the type change (batch 6a, A1).
    let fact = &Fact {
        description: api_note(&fact.description).0.to_string(),
        ..fact.clone()
    };
    // The two sides of "`old` → `new`". A side with a backtick is not one text; a side with a
    // cut (`…`) can hide a difference.
    let pair = |text: &str| -> Option<(String, String)> {
        let (old, new) = text.strip_prefix('`')?.strip_suffix('`')?.split_once("` → `")?;
        (!old.contains(['`', '…']) && !new.contains(['`', '…']) && old != new).then(|| (old.to_string(), new.to_string()))
    };
    match fact.part.as_str() {
        "type" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("type of `{}`: ", at.item))?)?;
            // The text of a const or a static has the name and the value.
            let plain = |text: &str| !text.starts_with("const ") && !text.starts_with("static ");
            (plain(&old) && plain(&new)).then(|| (old, new, vec![format!("`{}`", at.item)]))
        }
        "parameter" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("parameter of `{}` ", at.item))?)?;
            // The name and the type of a parameter text: `id: u32` (a `:` that is not `::`).
            let split = |text: &str| -> Option<(String, String)> {
                let bytes = text.as_bytes();
                let at = (0..bytes.len()).find(|&i| bytes[i] == b':' && bytes.get(i + 1) != Some(&b':') && (i == 0 || bytes[i - 1] != b':'))?;
                Some((text[..at].trim().to_string(), text[at + 1..].trim().to_string()))
            };
            let ((old_name, old_type), (new_name, new_type)) = (split(&old)?, split(&new)?);
            (old_name == new_name).then(|| {
                (
                    old_type.clone(),
                    new_type.clone(),
                    vec![format!("parameter `{old_name}` of `{}`", at.item)],
                )
            })
        }
        "return type" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("return type of `{}` ", at.item))?)?;
            let (old, new) = (old.strip_prefix("-> ").unwrap_or(&old), new.strip_prefix("-> ").unwrap_or(&new));
            Some((old.to_string(), new.to_string(), vec![format!("return type of `{}`", at.item)]))
        }
        "tuple fields" => {
            let (old, new) = pair(fact.description.strip_prefix(&format!("the tuple fields of `{}` changed: ", at.item))?)?;
            let types = |text: &str| -> Option<Vec<String>> {
                let inner = text.strip_prefix('(')?.strip_suffix(')')?;
                Some(split_types(inner))
            };
            let (old, new) = (types(&old)?, types(&new)?);
            if old.len() != new.len() {
                return None;
            }
            // Each changed position must have the same change.
            let changed: Vec<usize> = (0..old.len()).filter(|&index| old[index] != new[index]).collect();
            let first = *changed.first()?;
            changed
                .iter()
                .all(|&index| old[index] == old[first] && new[index] == new[first])
                .then(|| {
                    (
                        old[first].clone(),
                        new[first].clone(),
                        changed.iter().map(|index| format!("`{}.{index}`", at.item)).collect(),
                    )
                })
        }
        _ => None,
    }
}

/// The text of a fact without the note "(the public API can change: …)" at its end, and the
/// note (batch 6a, A1).
pub(crate) fn api_note(description: &str) -> (&str, Option<&str>) {
    match description.rfind(" (the public API can change: ") {
        Some(at) if description.ends_with(')') => (&description[..at], Some(&description[at..])),
        _ => (description, None),
    }
}

/// Splits a type list at the commas outside brackets (`<>`, `()`, `[]`). An arrow (`->`) is not
/// a bracket.
fn split_types(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let (mut depth, mut start, mut previous) = (0i32, 0, ' ');
    for (index, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' if previous == '-' => {}
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..index].trim().to_string());
                start = index + 1;
            }
            _ => {}
        }
        previous = c;
    }
    if !text[start..].trim().is_empty() {
        parts.push(text[start..].trim().to_string());
    }
    parts
}

/// The text with each whole word `old` replaced by `new`.
fn rename_word(text: &str, old: &str, new: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut current = String::new();
    for c in text.chars().chain([' ']) {
        if word(c) {
            current.push(c);
            continue;
        }
        out.push_str(if current == old { new } else { &current });
        current.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// A renamed `macro_rules` macro (design 37.17). The fact "removed macro `a`" and the fact
/// "added macro `b`" of one module become one `rename` fact if the two definitions are equal
/// after the name change. A call site fact that changes only the name goes under it. The
/// compare result of the rename fact is the worst result of its call sites.
/// A pair with different definitions keeps its facts. A macro with two possible partners
/// keeps its facts.
pub fn fold_macro_renames(facts: &mut Vec<Fact>, fact_of: &mut [Option<usize>], before: &Workspace, after: &Workspace) {
    let definition = |fact: &Fact, category: Category, ws: &Workspace| -> Option<(String, String)> {
        let item = ws.items.get(
            &fact
                .at
                .as_ref()
                .filter(|_| fact.category == category && fact.part == "edit" && !fact.spotlight && fact.reason.is_none() && fact.note.is_none())?
                .item,
        )?;
        let path = item.path.strip_suffix('!').filter(|_| crate::owners::is_macro_definition(item))?;
        Some((path.to_string(), item.text.clone()))
    };
    let owner = |path: &str| path.rsplit_once("::").map_or_default(|(owner, _)| owner.to_string());
    let name = |path: &str| path.rsplit("::").next().unwrap_or(path).to_string();
    let removed: Vec<(usize, String, String)> = facts
        .iter()
        .enumerate()
        .filter_map(|(index, fact)| definition(fact, Category::Removed, before).map(|(path, text)| (index, path, text)))
        .collect();
    let added: Vec<(usize, String, String)> = facts
        .iter()
        .enumerate()
        .filter_map(|(index, fact)| definition(fact, Category::Added, after).map(|(path, text)| (index, path, text)))
        .collect();
    let fits = |old: &(usize, String, String), new: &(usize, String, String)| {
        owner(&old.1) == owner(&new.1) && name(&old.1) != name(&new.1) && rename_word(&old.2, &name(&old.1), &name(&new.1)) == new.2
    };
    let mut target: Vec<usize> = (0..facts.len()).collect();
    let mut drop = vec![false; facts.len()];
    for old in &removed {
        let partners: Vec<&(usize, String, String)> = added.iter().filter(|new| fits(old, new)).collect();
        let [new] = partners[..] else { continue };
        if removed.iter().filter(|other| fits(other, new)).count() != 1 {
            continue;
        }
        let (old_name, new_name) = (name(&old.1), name(&new.1));
        let rename = MacroRename { old_name, new_name };
        let sites: Vec<usize> = (0..facts.len()).filter(|index| !drop[*index] && rename.is_site(&facts[*index])).collect();
        rename.fold_sites(facts, old.0, &sites, (&old.1, &new.1));
        for other in sites.into_iter().chain([new.0]) {
            target[other] = old.0;
            drop[other] = true;
        }
    }
    drop_facts(facts, fact_of, &target, &drop);
}

/// The two names of one renamed `macro_rules` macro.
struct MacroRename {
    old_name: String,
    new_name: String,
}

impl MacroRename {
    /// A call site is an edit fact of a macro call whose two sides differ only in the name.
    /// A cut of a side is only in a part that is equal on the two sides (`short_texts`).
    fn is_site(&self, fact: &Fact) -> bool {
        let (old_name, new_name) = (self.old_name.as_str(), self.new_name.as_str());
        let Some(at) = fact
            .at
            .as_ref()
            .filter(|_| fact.part == "edit" && !fact.spotlight && fact.reason.is_none() && fact.note.is_none() && fact.sites.is_empty())
        else {
            return false;
        };
        let Some(sides) = fact
            .description
            .strip_suffix(&format!(" at `{at}`"))
            .and_then(|text| text.strip_prefix("changed macro: `"))
            .and_then(|text| text.strip_suffix('`'))
        else {
            return false;
        };
        let parts: Vec<&str> = sides.split("` → `").collect();
        // Design 38.1: a cut text is not enough. The full texts must differ only in the name.
        let full = fact.content.as_deref().is_none_or(|content| {
            let lines: Vec<&str> = content.lines().collect();
            matches!(lines[..], [old, new] if old.strip_prefix("- ").zip(new.strip_prefix("+ ")).is_some_and(|(old, new)| rename_word(old, old_name, new_name) == new))
        });
        full && parts.len() == 2 && parts[0].contains(&format!("{old_name}!")) && rename_word(parts[0], old_name, new_name) == parts[1]
    }

    /// Fold the call site facts `sites` into the fact `target`, the definition of the old name.
    /// The compare result of the fold is the worst result of the sites.
    fn fold_sites(&self, facts: &mut [Fact], target: usize, sites: &[usize], (old_path, new_path): (&str, &str)) {
        let (old_name, new_name) = (self.old_name.as_str(), self.new_name.as_str());
        let level = |compare: Compare| match compare {
            Compare::NoCode => 0,
            Compare::CodeEqual => 1,
            Compare::NoCompare => 2,
            Compare::CodeDifferent => 4,
            _ => 3,
        };
        let compare = sites
            .iter()
            .map(|index| facts[*index].compare)
            .max_by_key(|compare| level(*compare))
            .unwrap_or(Compare::NoCode);
        let anchors: Vec<Anchor> = sites.iter().filter_map(|index| facts[*index].at.clone()).collect();
        let mut affected: Vec<String> = sites.iter().flat_map(|index| facts[*index].affected.clone()).collect();
        affected.sort();
        affected.dedup();
        let mut equal_sites: Vec<String> = sites.iter().flat_map(|index| facts[*index].equal_sites.clone()).collect();
        equal_sites.sort();
        equal_sites.dedup();
        let unsafe_code = sites.iter().any(|index| facts[*index].unsafe_code);
        let build_code = sites.iter().find_map(|index| facts[*index].build_code);
        let fact = &mut facts[target];
        fact.description = format!("renamed macro `{old_path}` → `{new_path}`");
        fact.category = Category::Rename;
        fact.compare = compare;
        fact.part = "macro rename".into();
        if !anchors.is_empty() {
            fact.sites = vec![semilla_core::SiteGroup {
                edit: format!("changed macro call `{old_name}!` → `{new_name}!`"),
                sites: anchors,
            }];
        }
        fact.affected = affected;
        fact.equal_sites = equal_sites;
        fact.unsafe_code |= unsafe_code;
        fact.build_code = fact.build_code.or(build_code);
    }
}

/// Folds equal facts into one fact (design 24.2, the short output). Two edit facts fold when they
/// have the same text (without the place), the same category, the same compare result, the
/// same "branches:" line (design 42), and no spotlight. Two body facts fold when they have the same text. Two type facts fold when they have the same
/// type change (trial 4, C5): "type `u32` → `u64` in 8 places: …". The places go to the `sites`
/// of the fact, and the text of a type fold names each place. A fact with a different text or a
/// different category or compare result never folds.
pub fn fold(facts: &mut Vec<Fact>, fact_of: &mut [Option<usize>]) {
    let key = |fact: &Fact| -> Option<(String, String)> {
        if fact.spotlight || fact.reason.is_some() || !fact.sites.is_empty() {
            return None;
        }
        // Facts with different notes stay apart: the note of one fact is not true for the
        // bodies of a different fact (batch 5u, part A).
        // Design 38.1: the full texts (the content) are a part of the key. Two facts with the
        // same cut text and a different full text stay apart.
        // Design 42: the "branches:" line is a part of the key. A fact whose compiled code
        // changes its branches does not fold with a fact whose branches stay.
        let class = format!(
            "{:?} {:?} {:?} {:?} {:?}",
            fact.category, fact.compare, fact.note, fact.content, fact.branches
        );
        if let Some((old, new, _)) = type_change(fact) {
            let text = format!("type `{old}` → `{new}`");
            // Facts with different API notes stay apart (batch 6a, A1).
            return Some((format!("type {class} {text} {}", api_note(&fact.description).1.unwrap_or("")), text));
        }
        let at = fact.at.as_ref()?;
        match fact.part.as_str() {
            "edit" => {
                let text = fact.description.strip_suffix(&format!(" at `{at}`")).unwrap_or(&fact.description);
                Some((format!("edit {class} {text}"), text.to_string()))
            }
            "body" => {
                let text = fact.description.strip_prefix(&format!("`{}`: ", at.item))?;
                let text = text.rsplit_once(", ").map_or(text, |(proof, _)| proof);
                Some((format!("body {class} {text}"), text.to_string()))
            }
            _ => None,
        }
    };
    let mut groups: Vec<(String, String, Vec<usize>)> = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        let Some((k, text)) = key(fact) else { continue };
        match groups.iter_mut().find(|(g, _, _)| *g == k) {
            Some((_, _, members)) => members.push(index),
            None => groups.push((k, text, vec![index])),
        }
    }
    let mut target: Vec<usize> = (0..facts.len()).collect();
    let mut drop = vec![false; facts.len()];
    for (k, text, members) in groups.iter().filter(|(_, _, m)| m.len() > 1) {
        let first = members[0];
        let anchors: Vec<Anchor> = members.iter().filter_map(|&i| facts[i].at.clone()).collect();
        let mut affected: Vec<String> = members.iter().flat_map(|&i| facts[i].affected.clone()).collect();
        affected.sort();
        affected.dedup();
        let what = if k.starts_with("body") { "bodies" } else { "site(s)" };
        // A type fold names each place: the fold does not hide a site.
        let places: Vec<String> = if k.starts_with("type ") {
            members
                .iter()
                .filter_map(|&i| type_change(&facts[i]))
                .flat_map(|(_, _, places)| places)
                .collect()
        } else {
            Vec::new()
        };
        let note = if places.is_empty() {
            String::new()
        } else {
            api_note(&facts[first].description).1.unwrap_or("").to_string()
        };
        let fact = &mut facts[first];
        fact.description = if places.is_empty() {
            format!("{} {what}: {text}", members.len())
        } else {
            format!("{text} in {} places: {}{note}", places.len(), places.join(", "))
        };
        fact.sites = vec![semilla_core::SiteGroup {
            edit: text.clone(),
            sites: anchors,
        }];
        fact.affected = affected;
        for &other in &members[1..] {
            target[other] = first;
            drop[other] = true;
        }
    }
    drop_facts(facts, fact_of, &target, &drop);
}

/// Removes the facts with a `drop` mark. An edit of a removed fact goes to the fact `target`.
/// Each fact gets its new number.
fn drop_facts(facts: &mut Vec<Fact>, fact_of: &mut [Option<usize>], target: &[usize], drop: &[bool]) {
    // The new index of each kept fact.
    let mut new_index = vec![0; facts.len()];
    let mut next = 0;
    for index in 0..facts.len() {
        if !drop[index] {
            new_index[index] = next;
            next += 1;
        }
    }
    for slot in fact_of.iter_mut() {
        if let Some(index) = *slot {
            *slot = Some(new_index[target[index]]);
        }
    }
    let mut index = 0;
    facts.retain(|_| {
        index += 1;
        !drop[index - 1]
    });
    for (index, fact) in facts.iter_mut().enumerate() {
        fact.id = format!("f{}", index + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Design 54.7: the two sides of a long pair are the full texts. No side has a cut mark.
    /// The negative test: a short pair does not change.
    #[test]
    fn a_long_pair_shows_the_full_text_of_each_side() {
        let tail = "first_parameter + second_parameter + third_parameter + fourth_parameter + fifth_parameter";
        let (old, new) = sides(&format!("let total  = alpha(1) + {tail};"), &format!("let total = alpha(2) + {tail};"));
        assert_eq!(old, format!("let total = alpha(1) + {tail};"));
        assert_eq!(new, format!("let total = alpha(2) + {tail};"));
        assert!(!old.contains('…') && !new.contains('…'));
        assert_eq!(sides("pad(\" \")", "pad(\"  \")"), ("pad(\" \")".to_string(), "pad(\"  \")".to_string()));
    }

    /// Design 54.7: a text with more than one line keeps its lines and the indent of each
    /// line. The negative tests: a text with one line has no line mark, and a token with more
    /// than one line (a string) gives the form with one line.
    #[test]
    fn a_text_with_more_than_one_line_keeps_its_lines() {
        let source = "for item in items.iter().filter(|item| **item > 0) {\n        if *item > limit {\n            total += item;\n        }\n        count += 1;\n    }";
        assert_eq!(
            short(Some(source), None),
            "⏎for item in items.iter().filter(|item| **item > 0) {⏎    if *item > limit {⏎        total += item;⏎    }⏎    count += 1;⏎}⏎"
        );
        // A text with more than one line that is short on one line stays in the fact line.
        assert_eq!(short(Some("if a {\n        b();\n    }"), None), "if a { b(); }");
        assert_eq!(short(Some("let pad  = \"  \";"), None), "let pad = \"  \";");
        let text = "let text = \"a\n    b\";";
        assert_eq!(short(Some(text), None), one_line(text));
        // A long statement with one line: the full text, no cut. It is a block text.
        let long = format!("let total = {};", ["a_long_name_of_a_value"; 12].join(" + "));
        assert_eq!(short(Some(long.clone()).as_deref(), None), format!("⏎{long}⏎"));
    }
}
