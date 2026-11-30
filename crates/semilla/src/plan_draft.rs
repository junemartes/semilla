//! The draft plan of `semilla replay plan`: the units of the hunks, the pairs, the drafts of the
//! steps in a safe order, and the takes and draft claims of each step.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use semilla_syntax::Workspace;

use super::{PlanClaim, PlanEdit, PlanStep, collapse_expression_claims, draft_intent, overlaps};
use crate::app::App;
use crate::git::Hunk;

/// The connected sets of units: each unit points to a parent unit, and a root points to itself.
#[derive(Default)]
struct Units {
    parent: BTreeMap<String, String>,
}

impl Units {
    /// The root of the set of `key`. Adds `key` as a root if it is new.
    fn root(&mut self, key: &str) -> String {
        let next = self.parent.entry(key.to_string()).or_insert_with(|| key.to_string()).clone();
        if next == key {
            return next;
        }
        let found = self.root(&next);
        self.parent.insert(key.to_string(), found.clone());
        found
    }

    /// Joins the sets of `a` and `b`.
    fn join(&mut self, a: &str, b: &str) {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra != rb {
            self.parent.insert(ra, rb);
        }
    }
}

/// The draft of one step: its order in the plan, its intent, its units, and its hand edits.
pub(super) struct Draft {
    order: u8,
    intent: String,
    members: Vec<String>,
    edits: Vec<PlanEdit>,
}

/// The last name of an item path.
fn name(path: &str) -> String {
    path.rsplit("::").next().unwrap_or(path).to_string()
}

/// The path of the parent of an item.
fn owner(path: &str) -> String {
    path.rsplit_once("::").map_or_default(|(p, _)| p.to_string())
}

/// The names of a list of items, each one in backticks.
fn list(items: &[String]) -> String {
    items.iter().map(|i| format!("`{}`", name(i))).collect::<Vec<_>>().join(", ")
}

/// The words of the lines of a list of hunks.
fn words(hunks: &[&Hunk]) -> BTreeSet<String> {
    hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .flat_map(|line| {
            line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The units of the diff from the base to the target, and the relations between them.
pub(super) struct Drafter<'w> {
    base_ws: &'w Workspace,
    target_ws: &'w Workspace,
    units: Units,
    /// The hunks of each unit.
    pub(super) unit_hunks: BTreeMap<String, Vec<&'w Hunk>>,
    keys: Vec<String>,
    added: Vec<String>,
    pairs: Vec<(String, String, f64)>,
    /// The pairs with one parent: renames.
    renamed: Vec<(String, String)>,
    signature_changes: Vec<String>,
}

impl<'w> Drafter<'w> {
    /// Part 1: Each hunk touches the innermost item on each side (or its file). A hunk can replace
    /// one item with another, so the items of one hunk must go in one step.
    pub(super) fn new(base_ws: &'w Workspace, target_ws: &'w Workspace, hunks: &'w [Hunk]) -> Self {
        let innermost = |ws: &Workspace, file: &str, (lo, hi): (usize, usize)| -> Option<String> {
            ws.items
                .values()
                .filter(|item| item.file == file && item.line_start <= hi && lo <= item.line_end && item.kind != semilla_syntax::ItemKind::Use)
                .min_by_key(|item| item.line_end - item.line_start)
                .map(|item| item.path.clone())
        };
        let mut units = Units::default();
        let mut unit_hunks: BTreeMap<String, Vec<&Hunk>> = BTreeMap::new();
        for hunk in hunks {
            let mut keys = Vec::new();
            if hunk.file.as_bytes().ends_with(b".rs") {
                if hunk.new_count > 0 {
                    keys.extend(innermost(target_ws, &hunk.file, hunk.new_range()));
                }
                if hunk.old_count > 0 {
                    keys.extend(innermost(base_ws, &hunk.file, hunk.old_range()));
                }
            }
            if keys.is_empty() {
                keys.push(format!("file:{}", hunk.file));
            }
            keys.dedup();
            for key in &keys {
                units.root(key);
                units.join(&keys[0], key);
            }
            unit_hunks.entry(keys[0].clone()).or_default().push(hunk);
        }
        let keys: Vec<String> = units.parent.keys().cloned().collect();
        Drafter {
            base_ws,
            target_ws,
            units,
            unit_hunks,
            keys,
            added: Vec::new(),
            pairs: Vec::new(),
            renamed: Vec::new(),
            signature_changes: Vec::new(),
        }
    }

    /// Part 2: The pairs: a removed item and an added item that look like one item. A pair and a
    /// signature change go with the changed items whose hunks use the name.
    pub(super) fn join_pairs(&mut self) {
        let (base_ws, target_ws) = (self.base_ws, self.target_ws);
        let removed: Vec<String> = self
            .keys
            .iter()
            .filter(|u| base_ws.items.contains_key(*u) && !target_ws.items.contains_key(*u))
            .cloned()
            .collect();
        self.added = self
            .keys
            .iter()
            .filter(|u| target_ws.items.contains_key(*u) && !base_ws.items.contains_key(*u))
            .cloned()
            .collect();
        let mut candidates: Vec<(f64, String, String)> = Vec::new();
        for old in &removed {
            for new in self.added.iter().filter(|new| base_ws.items[old].kind == target_ws.items[*new].kind) {
                let score = semilla_verify::hints::similarity(&base_ws.items[old], &target_ws.items[new]);
                if score >= semilla_verify::PAIR_THRESHOLD {
                    candidates.push((score, old.clone(), new.clone()));
                }
            }
        }
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (score, old, new) in candidates {
            if !self.pairs.iter().any(|(o, n, _)| *o == old || *n == new) {
                self.pairs.push((old, new, score));
            }
        }
        // A pair with one parent is a rename: its own step renames the item and all its users,
        // so the users do not join the pair, and the pair is one changed item (not new, not removed).
        self.renamed = self
            .pairs
            .iter()
            .filter(|(old, new, _)| owner(old) == owner(new))
            .map(|(old, new, _)| (old.clone(), new.clone()))
            .collect();
        self.signature_changes = self
            .keys
            .iter()
            .filter(|u| {
                base_ws
                    .items
                    .get(*u)
                    .zip(target_ws.items.get(*u))
                    .is_some_and(|(a, b)| a.signature != b.signature)
            })
            .cloned()
            .collect();
        self.join_users();
    }

    /// Joins each pair, and the users of a moved item, of a changed signature, and of a new item.
    fn join_users(&mut self) {
        let hunk_words: BTreeMap<String, BTreeSet<String>> = self.unit_hunks.iter().map(|(key, hunks)| (key.clone(), words(hunks))).collect();
        let users = |word: &str| -> Vec<String> { hunk_words.iter().filter(|(_, w)| w.contains(word)).map(|(key, _)| key.clone()).collect() };
        let units = &mut self.units;
        for (old, new, _) in &self.pairs {
            units.join(old, new);
            if owner(old) != owner(new) {
                for user in users(&name(old)) {
                    units.join(old, &user);
                }
            }
        }
        for item in &self.signature_changes {
            for user in users(&name(item)) {
                units.join(item, &user);
            }
        }
        // A unit that uses a new item goes in the step that adds it, so that each step compiles.
        let renamed = &self.renamed;
        for item in self.added.iter().filter(|item| !renamed.iter().any(|(_, new)| new == *item)) {
            for user in users(&name(item)) {
                units.join(item, &user);
            }
        }
    }

    fn is_pair_old(&self, u: &String) -> bool {
        self.renamed.iter().any(|(old, _)| old == u)
    }

    fn is_pair_new(&self, u: &String) -> bool {
        self.renamed.iter().any(|(_, new)| new == u)
    }

    /// Part 3: One step for each connected set of units, in a safe order: renames first (an identity
    /// step has no other change, design 22.4), then new items, moves, signature changes,
    /// other changes, removed items, and the other files.
    pub(super) fn drafts(&mut self) -> Vec<Draft> {
        let mut components: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for key in &self.keys {
            let found = self.units.root(key);
            components.entry(found).or_default().push(key.clone());
        }
        let mut drafts = self.rename_drafts();
        let mut new_by_file: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for members in components.into_values() {
            self.push_component(members, &mut drafts, &mut new_by_file);
        }
        for (file, items) in new_by_file {
            drafts.push(Draft {
                order: 0,
                intent: format!("add {} in `{file}`", list(&items)),
                members: items,
                edits: Vec::new(),
            });
        }
        drafts.sort_by_key(|draft| draft.order);
        drafts
    }

    /// The honest split of a pair: a rename (a neutral claim), then the other changes. The
    /// components take the hunks that remain after the renames.
    fn rename_drafts(&self) -> Vec<Draft> {
        let mut drafts = Vec::new();
        for (old, new) in &self.renamed {
            // A field changes at its field positions only, so a local variable with the same name
            // and the comments keep the old name (the rename step must have no other change).
            let field = self
                .base_ws
                .items
                .get(old)
                .is_some_and(|item| item.kind == semilla_syntax::ItemKind::Field);
            let short = |path: &str| {
                if field {
                    path.rsplit_once('.').map_or_else(|| name(path), |(_, f)| f.to_string())
                } else {
                    name(path)
                }
            };
            let rename = PlanEdit {
                file: "*".into(),
                find: short(old),
                replace: short(new),
                word: !field,
                field,
            };
            drafts.push(Draft {
                order: 0,
                intent: format!("rename `{}` to `{}`", name(old), name(new)),
                members: Vec::new(),
                edits: vec![rename],
            });
        }
        drafts
    }

    /// The draft of one connected set of units. The new items of a set with only new items go
    /// to `new_by_file`.
    fn push_component(&self, members: Vec<String>, drafts: &mut Vec<Draft>, new_by_file: &mut BTreeMap<String, Vec<String>>) {
        let (base_ws, target_ws) = (self.base_ws, self.target_ws);
        let is_new = |u: &String| target_ws.items.contains_key(u) && !base_ws.items.contains_key(u) && !self.is_pair_new(u);
        let is_removed = |u: &String| base_ws.items.contains_key(u) && !target_ws.items.contains_key(u) && !self.is_pair_old(u);
        let draft = |order: u8, intent: String, members: Vec<String>| Draft {
            order,
            intent,
            members,
            edits: Vec::new(),
        };
        if let Some((old, new, score)) = self.pairs.iter().find(|(old, new, _)| members.contains(old) && owner(old) != owner(new)) {
            // A pair with the same text has no change for a later step.
            let rest = if *score >= 0.9995 {
                "the move in a step with no other change"
            } else {
                "the move and its other changes; each other change is its own fact"
            };
            drafts.push(draft(
                1,
                format!("move `{old}` to `{new}` ({:.0}% similar: {rest})", score * 100.0),
                members,
            ));
        } else if let Some(item) = members.iter().find(|m| self.signature_changes.contains(m)) {
            drafts.push(draft(2, format!("change the signature of `{}` and its call sites", name(item)), members));
        } else if members.iter().all(is_new) {
            let file = target_ws.items[&members[0]].file.clone();
            new_by_file.entry(file).or_default().extend(members);
        } else if members.iter().all(is_removed) {
            drafts.push(draft(4, format!("remove {}", list(&members)), members));
        } else if members.iter().all(|m| m.starts_with("file:") && !m.as_bytes().ends_with(b".rs")) {
            drafts.push(draft(
                5,
                format!(
                    "change {}",
                    members.iter().map(|m| format!("`{}`", &m[5..])).collect::<Vec<_>>().join(", ")
                ),
                members,
            ));
        } else {
            let (new, gone): (Vec<String>, Vec<String>) = (
                members.iter().filter(|m| is_new(m)).cloned().collect(),
                members.iter().filter(|m| is_removed(m)).cloned().collect(),
            );
            // The old item of a renamed pair is the new item, under its old name.
            let changed: Vec<String> = members
                .iter()
                .filter(|m| !is_new(m) && !is_removed(m) && !self.is_pair_old(m))
                .cloned()
                .collect();
            let mut parts = Vec::new();
            if !new.is_empty() {
                parts.push(format!("add {}", list(&new)));
            }
            if !changed.is_empty() {
                parts.push(format!("change {}", list(&changed)));
            }
            if !gone.is_empty() {
                parts.push(format!("remove {}", list(&gone)));
            }
            drafts.push(draft(3, parts.join("; "), members));
        }
    }
}

/// The trees of the simulation of the draft steps.
pub(super) struct DraftTrees<'a> {
    pub(super) base: &'a str,
    pub(super) target: &'a str,
    /// The tree after the steps so far.
    pub(super) current: String,
    /// The contents of the files that the steps so far change.
    pub(super) contents: BTreeMap<String, Option<String>>,
}

impl App {
    /// Part 4: The takes of one draft step, and its draft claims from a simulation of the step.
    /// Returns `None` for a step with no change. Moves `trees` to the tree after the step.
    pub(super) fn draft_step(&mut self, trees: &mut DraftTrees, draft: Draft, unit_hunks: &BTreeMap<String, Vec<&Hunk>>) -> Result<Option<PlanStep>> {
        let Draft { intent, members, edits, .. } = draft;
        let step_hunks: Vec<&Hunk> = members
            .iter()
            .flat_map(|unit| unit_hunks.get(unit).cloned().unwrap_or_default())
            .collect();
        // Only the hunks that still remain: an earlier step (a rename) can make one equal.
        let mut take = Vec::new();
        for hunk in &step_hunks {
            let remaining = self.repo.hunks(&trees.current, trees.target, Some(&hunk.file))?;
            if remaining.iter().any(|r| overlaps(r.new_range(), hunk.new_range())) {
                take.push(format!("{}:{}-{}", hunk.file, hunk.new_range().0, hunk.new_range().1));
            }
        }
        take.dedup();
        if take.is_empty() && edits.is_empty() {
            return Ok(None);
        }
        let step = PlanStep {
            intent,
            take,
            edits,
            ..Default::default()
        };
        let (changed, problems) = self.step_contents(&trees.current, trees.target, &step)?;
        if !problems.is_empty() {
            bail!("the draft of step `{}` failed: {}", step.intent, problems.join("; "));
        }
        trees.contents.extend(changed);
        let after_tree = self.repo.tree_with(trees.base, &trees.contents)?;
        let (before_ws, after_ws) = (self.workspace(&trees.current)?, self.workspace(&after_tree)?);
        let (claims, edits) = draft_claims(&before_ws, &after_ws);
        let todo = draft_todo(&edits, &after_ws);
        // The intent names the items of the claims: the units name only the innermost items.
        let intent = if step.edits.is_empty() {
            draft_intent(&claims).unwrap_or(step.intent.clone())
        } else {
            step.intent.clone()
        };
        trees.current = after_tree;
        Ok(Some(PlanStep {
            intent,
            // Design 24.2: only the claims that stay go into the plan. Semilla derives the rest,
            // also the renames and the moves of a step with no other change.
            claims: claims
                .into_iter()
                .filter(|c| crate::onestep::CLAIMS.contains(&c.op.as_str()))
                .map(|c| PlanClaim {
                    op: c.op,
                    at: c.at.map(|a| a.to_string()),
                    up: 0,
                    args: c.args,
                })
                .collect(),
            todo,
            ..step
        }))
    }
}

/// The draft claims of a step, and the edits of the step after the rename map.
fn draft_claims(before_ws: &Workspace, after_ws: &Workspace) -> (Vec<semilla_core::Claim>, Vec<semilla_syntax::Edit>) {
    // The renames first: the other drafts use the diff after the rename map.
    let plain_edits = semilla_syntax::diff(before_ws, after_ws, &semilla_syntax::Renames::default());
    let likely_renames = semilla_verify::hints::likely_renames(&plain_edits, before_ws, after_ws);
    let mut claims = semilla_verify::hints::suggest_claims_with_renames(&[], &[], &likely_renames);
    claims.extend(semilla_verify::hints::local_rename_claims(&semilla_verify::hints::likely_local_renames(
        &plain_edits,
        before_ws,
        after_ws,
    )));
    let rename_step = semilla_core::Step {
        index: 0,
        intent: String::new(),
        claims: claims.clone(),
        tree_before: String::new(),
        tree_after: String::new(),
        reasons: BTreeMap::default(),
        syntax_only: false,
        build_check: None,
        agent: semilla_core::AgentFacts::default(),
        tags: Vec::new(),
        configurations: None,
    };
    let mut map = semilla_verify::checks::renames(&rename_step, before_ws);
    semilla_verify::sites::resolve(&mut map, before_ws, after_ws);
    let edits = semilla_syntax::diff(before_ws, after_ws, &map);
    let owners = vec![None; edits.len()];
    let mut rest = semilla_verify::hints::suggest_claims(&edits, &owners);
    collapse_expression_claims(&mut rest, after_ws, before_ws);
    claims.extend(rest);
    (claims, edits)
}

/// The open work of a draft step: each rename and move to check, and the property claims of each
/// new function.
fn draft_todo(edits: &[semilla_syntax::Edit], after_ws: &Workspace) -> Vec<String> {
    let mut todo: Vec<String> = edits
        .iter()
        .filter(|edit| {
            let hint = semilla_verify::hints::suggest(edit);
            hint.starts_with("rename (") || hint.starts_with("move-item (")
        })
        .map(|edit| {
            format!(
                "{}: {} (at {})",
                semilla_verify::hints::suggest(edit),
                semilla_verify::hints::describe(edit),
                edit.before
                    .as_ref()
                    .or(edit.after.as_ref())
                    .map_or_default(std::string::ToString::to_string)
            )
        })
        .collect();
    todo.extend(
        edits
            .iter()
            .filter(|e| e.kind == semilla_syntax::EditKind::ItemAdded)
            .filter_map(|edit| edit.after.as_ref().and_then(|a| after_ws.items.get(&a.item)))
            .filter(|item| item.body.is_some())
            .filter_map(|item| new_function_line(after_ws, &item.path)),
    );
    todo
}

/// [R114-1, R114-10] The line of a new function: the property claims for code that is not test
/// code, by the record of the compiler. With no record the line says that it waits.
fn new_function_line(after_ws: &Workspace, path: &str) -> Option<String> {
    match after_ws.test_code(path) {
        Some(false) => Some(format!(
            "new function `{path}`: add the property claims that are true (no-panic, no-unsafe, no-io, calls-only, tested-by)"
        )),
        Some(true) => None,
        None if after_ws.names.get().is_none() => Some(format!(
            "new function `{path}`: waits for the build: the record of the compiler decides if it is test code"
        )),
        None => Some(format!(
            "new function `{path}`: the compiler did not see the code: no checked unit builds it"
        )),
    }
}
