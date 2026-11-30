//! The derive of the edit facts (`edits::derive`): a state struct with one method for each phase.
//!
//! The phases run in a fixed order, and each phase sees only the edits that no fact owns yet:
//! the refactorings of the statement mapper, the renames of locals, the `use` lines, and then
//! each other free edit (the module `general`).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, Category, Fact};
use semilla_syntax::tree::one_line;
use semilla_syntax::{Edit, EditKind, Refactor};

use super::{fact_base, in_module, names_text, push, short, sides_text, use_prefix};
use crate::ExprOracle;
use crate::checks::Context;

mod general;

/// The key of an extracted or inlined variable: the item, `true` for an inline, and the name.
type VariableKey = (String, bool, String);

/// The state of one derive: the inputs, and the facts with the owner of each edit.
pub(super) struct Derive<'c, 'a, E: ExprOracle + ?Sized> {
    context: &'c Context<'a, E>,
    edits: &'a [Edit],
    owners: &'c [Option<usize>],
    fact_of: &'c mut [Option<usize>],
    facts: &'c mut Vec<Fact>,
}

/// The item of an edit: the item of its anchor, else the item that the edit names.
fn item_of(edit: &Edit) -> Option<String> {
    edit.anchor().map(|a| a.item.clone()).or_else(|| edit.item().map(str::to_string))
}

/// The text of a `use` line on one line.
fn line_text(edit: &Edit) -> String {
    one_line(edit.source_before.as_deref().or(edit.source_after.as_deref()).unwrap_or(""))
        .trim()
        .to_string()
}

impl<'c, 'a, E: ExprOracle + ?Sized> Derive<'c, 'a, E> {
    pub(super) fn new(context: &'c Context<'a, E>, owners: &'c [Option<usize>], fact_of: &'c mut [Option<usize>], facts: &'c mut Vec<Fact>) -> Self {
        Self {
            context,
            edits: context.edits,
            owners,
            fact_of,
            facts,
        }
    }

    /// Runs the phases in order, then the compare of the inner edits on the new facts.
    pub(super) fn run(mut self) {
        let start = self.facts.len();
        let variables = self.statement_moves();
        self.variable_facts(&variables);
        self.local_renames();
        self.use_lines();
        self.other_edits();
        crate::inner::compare(self.edits, self.fact_of, self.facts, start);
    }

    /// An edit is free if no claim owns it and no fact owns it.
    fn free(&self, index: usize) -> bool {
        self.owners[index].is_none() && self.fact_of[index].is_none()
    }

    fn push(&mut self, indexes: &[usize], fact: Fact) {
        push(self.facts, self.fact_of, indexes, fact);
    }

    /// Phase 0, the refactorings of the statement mapper (design 41): a moved statement, an extracted
    /// variable, and an inlined variable. Each one is one fact with the category `move`. Each
    /// other change of the statements has its own edit, so its own fact. Pushes the fact of each
    /// moved statement, and gives the edits of each variable.
    fn statement_moves(&mut self) -> BTreeMap<VariableKey, Vec<usize>> {
        let (context, edits) = (self.context, self.edits);
        let mut variables: BTreeMap<VariableKey, Vec<usize>> = BTreeMap::new();
        for (index, edit) in edits.iter().enumerate() {
            if !self.free(index) {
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
                    self.push(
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
        variables
    }

    /// The fact of each extracted or inlined variable.
    fn variable_facts(&mut self, variables: &BTreeMap<VariableKey, Vec<usize>>) {
        let (context, edits) = (self.context, self.edits);
        for ((_, inline, var), indexes) in variables {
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
            self.push(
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
    }

    /// Phase 1, a rename of a local variable: the edits of the body fold under one fact. The text of
    /// the item changes only by the new names, so the fact text shows each edit (design 35).
    fn local_renames(&mut self) {
        let mut by_item: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for index in (0..self.edits.len()).filter(|&i| self.free(i)) {
            if let Some(item) = item_of(&self.edits[index]) {
                by_item.entry(item).or_default().push(index);
            }
        }
        for (item, indexes) in &by_item {
            self.local_rename(item, indexes);
        }
    }

    /// The rename fact of the locals of one item, if the renames give the edits of its body.
    fn local_rename(&mut self, item: &str, indexes: &[usize]) {
        let (context, edits) = (self.context, self.edits);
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
            return;
        }
        let renamed = crate::hints::likely_local_renames(&body.iter().map(|&i| edits[i].clone()).collect::<Vec<_>>(), context.before, context.after);
        // The pattern `_` is not a local: `let _h = f();` → `let _ = f();` moves a drop. Such an
        // edit keeps its own fact ("changed pattern").
        if renamed.iter().any(|(owner, old, new)| owner == item && (old == "_" || new == "_")) {
            return;
        }
        // Design 51, rule R5: the sites of a local are the bare names of the body. A member
        // after `.`, a path with `::`, and a literal are not its sites. If the map of the sites
        // does not give the new text, the names come from the binding places (rule 7 below),
        // and each other edit keeps its own fact.
        // A function with a new name or a new module has a different path before the step.
        let old_path = context
            .renames
            .items
            .iter()
            .find(|(_, new)| *new == item)
            .map_or(item, |(old, _)| old.as_str());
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
            let Some(binding_pairs) = self.binding_renames(item, old_path, &mut body) else {
                return;
            };
            pairs = binding_pairs;
        }
        let what = if pairs.len() == 1 { "renamed local" } else { "renamed locals" };
        self.push(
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

    /// Design 36.1, rule 7: the body has other edits too. The binding places give the name
    /// changes: a parameter rename, or a pattern edit that changes one name. The edits that
    /// change only these names fold under the rename fact, and `body` keeps only them. Each other
    /// edit keeps its own fact, with the full text of its two sides. Gives the shown name pairs,
    /// or `None` if no rename fact folds the body.
    fn binding_renames(&self, item: &str, old_path: &str, body: &mut Vec<usize>) -> Option<Vec<String>> {
        let (context, edits) = (self.context, self.edits);
        let (Some(old_item), Some(new_item)) = (context.before.items.get(old_path), context.after.items.get(item)) else {
            return None;
        };
        let mut places: Vec<(String, String)> = self
            .facts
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
        let pairs: Vec<String> = renamed
            .iter()
            .filter(|pair| shown(pair))
            .map(|(old, new)| format!("`{old}` → `{new}`"))
            .collect();
        if pairs.is_empty() || body.is_empty() {
            return None;
        }
        Some(pairs)
    }

    /// A `use` edit: a removed or an added item that is a `use` line.
    fn is_use(edit: &Edit) -> bool {
        matches!(edit.kind, EditKind::ItemRemoved | EditKind::ItemAdded)
            && (edit.attr_before.as_deref() == Some("use") || edit.attr_after.as_deref() == Some("use"))
    }

    /// The item of a `use` edit: the old item of a removed line, else the new item.
    fn use_item(&self, edit: &Edit) -> Option<&'a semilla_syntax::Item> {
        match edit.kind {
            EditKind::ItemRemoved => self.context.before.items.get(&edit.before.as_ref()?.item),
            _ => self.context.after.items.get(&edit.after.as_ref()?.item),
        }
    }

    /// The `use` lines (batch 6a, A4). A changed line is the pair of a removed line and an
    /// added line of one module with the same visibility and the same path before the braces.
    /// Each other line is a removed line or an added line. A fact has the text of its line. A
    /// `pub use` line that a different crate can use also gives the public names.
    fn use_lines(&mut self) {
        let edits = self.edits;
        let use_edits: Vec<usize> = (0..edits.len())
            .filter(|&i| self.free(i) && Self::is_use(&edits[i]) && item_of(&edits[i]).is_some())
            .collect();
        let mut paired: BTreeSet<usize> = BTreeSet::new();
        for &index in use_edits.iter().filter(|&&i| edits[i].kind == EditKind::ItemRemoved) {
            self.removed_use_line(index, &use_edits, &mut paired);
        }
        for &index in use_edits.iter().filter(|&&i| edits[i].kind == EditKind::ItemAdded) {
            if !self.free(index) {
                continue;
            }
            self.added_use_line(index);
        }
    }

    /// The fact of a removed `use` line: a changed line if an added line of its module pairs with
    /// it (the pair goes into `paired`), else a removed line.
    fn removed_use_line(&mut self, index: usize, use_edits: &[usize], paired: &mut BTreeSet<usize>) {
        let (context, edits) = (self.context, self.edits);
        let edit = &edits[index];
        let item = item_of(edit).unwrap_or_default();
        let module = item.rsplit_once("::").map_or_default(|(owner, _)| owner.to_string());
        let key = self.use_item(edit).map(|item| (item.vis.replace(' ', ""), use_prefix(&item.signature)));
        let same_module = |j: usize| {
            edits[j].kind == EditKind::ItemAdded
                && !paired.contains(&j)
                && self.free(j)
                && item_of(&edits[j]).is_some_and(|other| other.rsplit_once("::").map(|(owner, _)| owner) == Some(module.as_str()))
        };
        // The same line with a different visibility or attribute is one changed line (batch 6a, A6).
        let signature = self.use_item(edit).map(|item| item.signature.clone());
        let added = use_edits
            .iter()
            .copied()
            .find(|&j| same_module(j) && signature.is_some() && self.use_item(&edits[j]).map(|item| item.signature.clone()) == signature)
            .or_else(|| {
                use_edits.iter().copied().find(|&j| {
                    same_module(j)
                        && key.is_some()
                        && self
                            .use_item(&edits[j])
                            .map(|item| (item.vis.replace(' ', ""), use_prefix(&item.signature)))
                            == key
                })
            });
        let names = crate::reexport::Exports::changes(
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
        self.push(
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

    /// The fact of an added `use` line with no pair.
    fn added_use_line(&mut self, index: usize) {
        let (context, edits) = (self.context, self.edits);
        let edit = &edits[index];
        let item = item_of(edit).unwrap_or_default();
        let names = crate::reexport::Exports::changes(context.before, context.after, None, edit.after.as_ref().map(|a| a.item.as_str()));
        self.push(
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
}
