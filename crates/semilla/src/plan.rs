//! The replay plan (design section 21.1): the agent submits all steps of a replay at once.
//!
//! - `replay plan` writes a draft plan. The engine splits the remaining hunks into steps (new
//!   items first, then renames and signature changes with their call sites, then the other
//!   changed items, then the removed items and the other files), and drafts the claims of each
//!   step from a simulation of the step.
//! - The agent edits the plan: the intents, the order, the claims, and the hand edits.
//! - `replay apply` starts again from the base, runs every step of the plan, and checks the whole
//!   change set. It reports all problems at once, so that the agent can fix the plan and apply it
//!   again.

use semilla_core::text::put_line;
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use semilla_core::{GroupKind, PairRefusal};
use semilla_syntax::Workspace;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::git::Hunk;

#[path = "plan_take.rs"]
mod take;

#[path = "plan_apply.rs"]
mod apply;

#[path = "plan_draft.rs"]
mod draft;

use apply::{BuildStops, ReplayTrees, StepLines};
use draft::{DraftTrees, Drafter};

/// A whole replay plan.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub steps: Vec<PlanStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<PlanGroup>,
    /// The pair warnings that the agent refuses, with a reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<PairRefusal>,
}

/// One step of a plan.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanStep {
    pub intent: String,
    /// The parts of the target to copy, as for `replay take`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take: Vec<String>,
    /// Hand edits after the takes: each `find` must occur exactly once in its file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<PlanEdit>,
    #[serde(default)]
    pub claims: Vec<PlanClaim>,
    /// The `same` facts of the agent (design 54), as for `semilla step --same`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<String>,
    /// The `change` facts of the agent (design 54), as for `semilla step --change`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change: Vec<String>,
    /// The tags of the agent (design 55.3), as for `semilla step --tag`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tag: Vec<String>,
    /// Notes of the draft for the agent (`apply` ignores them): the changes without a draft claim.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todo: Vec<String>,
}

/// A hand edit. Without `word`, `find` must occur exactly once in `file`. With `word: true`,
/// every whole-word occurrence changes, and `file` can be `*` (all `.rs` files): use it for a
/// rename.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanEdit {
    pub file: String,
    pub find: String,
    pub replace: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub word: bool,
    /// With `field: true`, `find` is a field name: it changes only at the field positions
    /// (`x.find`, `find: …` in a struct, a struct literal, or a pattern), not as a local variable
    /// or in a comment. `file` can be `*`. Use it for the rename of a field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub field: bool,
}

/// Replaces a field name at its field positions in a Rust source text: after `.` (not a method
/// call), and before `:` (not `::`) inside `{ }` after `{`, `,`, or `pub`. Comments and string
/// literals do not change. Returns the text and the count of changes.
pub(crate) fn replace_field(text: &str, field: &str, replace: &str) -> (String, usize) {
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut brackets: Vec<u8> = Vec::new();
    let mut index = 0;
    let mut last = 0;
    let previous = |at: usize| -> (Option<u8>, &str) {
        let head = text[..at].trim_end();
        let word_start = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '(' || c == ')'))
            .map_or(0, |i| i + 1);
        (head.bytes().last(), &head[word_start..])
    };
    while index < bytes.len() {
        let b = bytes[index];
        // A comment or a string literal: skip it.
        if b == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index = text[index..].find('\n').map_or(bytes.len(), |i| index + i);
            continue;
        }
        if b == b'"' {
            index += 1;
            while index < bytes.len() && bytes[index] != b'"' {
                index += if bytes[index] == b'\\' { 2 } else { 1 };
            }
            index += 1;
            continue;
        }
        match b {
            b'{' | b'(' | b'[' => brackets.push(b),
            b'}' | b')' | b']' => {
                brackets.pop();
            }
            _ => {}
        }
        let start_ok = index == 0 || !is_ident(bytes[index - 1]);
        if start_ok && text[index..].starts_with(field) && !bytes.get(index + field.len()).copied().is_some_and(is_ident) {
            let rest = text[index + field.len()..].trim_start();
            let (prev, prev_word) = previous(index);
            let access = prev == Some(b'.') && !text[..index].trim_end().ends_with("..") && !rest.starts_with('(') && !rest.starts_with("::");
            let member = brackets.last() == Some(&b'{')
                && rest.starts_with(':')
                && !rest.starts_with("::")
                && (matches!(prev, Some(b'{' | b',')) || prev_word.starts_with("pub"));
            if access || member {
                out.push_str(&text[last..index]);
                out.push_str(replace);
                count += 1;
                index += field.len();
                last = index;
                continue;
            }
        }
        index += 1;
    }
    out.push_str(&text[last..]);
    (out, count)
}

/// Replaces each whole-word occurrence of `word` (an identifier) in `text`.
pub(crate) fn replace_word(text: &str, word: &str, replace: &str) -> (String, usize) {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut rest = text;
    let mut previous: Option<char> = None;
    while let Some(index) = rest.find(word) {
        let before = rest[..index].chars().last().or(previous);
        let after = rest[index + word.len()..].chars().next();
        out.push_str(&rest[..index]);
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            out.push_str(word);
        } else {
            out.push_str(replace);
            count += 1;
        }
        previous = word.chars().last();
        rest = &rest[index + word.len()..];
    }
    out.push_str(rest);
    (out, count)
}

/// A claim of a plan. `at` is an anchor, or a position:
/// - `base:FILE:LINE[:COLUMN]`: old code, at its line in the base tree;
/// - `target:FILE:LINE[:COLUMN]`: new code, at its line in the target tree;
/// - `before:…` and `after:…`: a line in the tree before or after the step itself.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanClaim {
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Go this many levels up from the node at the position.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub up: usize,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub args: serde_json::Map<String, serde_json::Value>,
}

/// Merges draft expression claims under one parent: when one claim's anchor is an ancestor of
/// the others in the same item, one `replace-expression` on the ancestor replaces them all (if the
/// ancestor contains no block).
fn collapse_expression_claims(claims: &mut Vec<semilla_core::Claim>, after: &Workspace, before: &Workspace) {
    let expression = |op: &str| matches!(op, "replace-expression" | "change-operator" | "change-literal" | "change-path");
    let mut index = 0;
    while index < claims.len() {
        let Some(at) = claims[index].at.clone().filter(|_| expression(&claims[index].op)) else {
            index += 1;
            continue;
        };
        let inside: Vec<usize> = claims
            .iter()
            .enumerate()
            .filter(|(j, c)| *j != index && expression(&c.op) && c.at.as_ref().is_some_and(|a| a != &at && at.contains(a)))
            .map(|(j, _)| j)
            .collect();
        let block_free = semilla_syntax::resolve_node(before, &at)
            .or_else(|| semilla_syntax::resolve_node(after, &at))
            .is_some_and(|node| !node.has_block());
        if inside.is_empty() || !block_free {
            index += 1;
            continue;
        }
        claims[index].op = "replace-expression".into();
        claims[index].args.clear();
        for j in inside.into_iter().rev() {
            claims.remove(j);
            if j < index {
                index -= 1;
            }
        }
        index += 1;
    }
}

/// The intent of a draft step from its claims: "add `a`; change `b`; remove `c`". A new item
/// inside a new item (a test in a new test module) is not named.
fn draft_intent(claims: &[semilla_core::Claim]) -> Option<String> {
    let item = |claim: &semilla_core::Claim| claim.at.as_ref().map(|a| a.item.clone());
    let short = |path: &str| path.rsplit("::").next().unwrap_or(path).to_string();
    let added: Vec<String> = claims
        .iter()
        .filter(|c| c.op == "add-item")
        .filter_map(item)
        .filter(|p| !p.contains("use#"))
        .collect();
    let added: Vec<String> = added
        .iter()
        .filter(|p| !added.iter().any(|q| p.starts_with(&format!("{q}::"))))
        .cloned()
        .collect();
    let removed: Vec<String> = claims.iter().filter(|c| c.op == "remove-item").filter_map(item).collect();
    let mut changed: Vec<String> = Vec::new();
    for path in claims.iter().filter(|c| c.op != "add-item" && c.op != "remove-item").filter_map(item) {
        if !added.contains(&path) && !changed.contains(&path) {
            changed.push(path);
        }
    }
    let files: Vec<String> = claims
        .iter()
        .filter(|c| c.at.is_none())
        .filter_map(|c| c.arg_str("file").map(str::to_string))
        .collect();
    let list = |items: &[String]| items.iter().map(|i| format!("`{}`", short(i))).collect::<Vec<_>>().join(", ");
    let mut parts = Vec::new();
    for (verb, items) in [("add", &added), ("change", &changed), ("remove", &removed), ("change", &files)] {
        if !items.is_empty() {
            parts.push(format!("{verb} {}", list(items)));
        }
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

fn overlaps(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanGroup {
    pub id: String,
    pub kind: GroupKind,
    pub title: String,
    #[serde(default)]
    pub why: String,
    pub steps: Vec<usize>,
}

/// The result of `replay apply`.
pub(crate) struct Applied {
    pub text: String,
    /// True when every step applied, every claim was accepted, and phase 1 passed.
    pub ok: bool,
}

/// Maps a line through the hunks of one file (from the "old" to the "new" version). `None` when
/// the line itself changed.
pub(crate) fn map_line(hunks: &[Hunk], line: usize) -> Option<usize> {
    let mut offset: isize = 0;
    for hunk in hunks {
        if hunk.old_count > 0 && hunk.old_start <= line && line < hunk.old_start + hunk.old_count {
            return None;
        }
        let ends_before = if hunk.old_count == 0 {
            hunk.old_start < line
        } else {
            hunk.old_start + hunk.old_count <= line
        };
        if ends_before {
            offset += signed(hunk.new_count) - signed(hunk.old_count);
        }
    }
    line.checked_add_signed(offset)
}

/// A count of lines as an `isize`: a count in memory is at most `isize::MAX`.
fn signed(count: usize) -> isize {
    isize::try_from(count).expect("a count in memory is at most isize::MAX")
}

/// Splits `FILE:LINE[:COLUMN]`.
fn parse_position(text: &str) -> Result<(String, usize, Option<usize>)> {
    let parts: Vec<&str> = text.rsplitn(3, ':').collect();
    match parts.as_slice() {
        [column, line, file] if line.parse::<usize>().is_ok() && column.parse::<usize>().is_ok() => {
            Ok((file.to_string(), line.parse()?, Some(column.parse()?)))
        }
        [line, rest @ ..] if line.parse::<usize>().is_ok() => {
            let file = rest.iter().rev().copied().collect::<Vec<_>>().join(":");
            Ok((file, line.parse()?, None))
        }
        _ => bail!("`{text}` is not FILE:LINE[:COLUMN]"),
    }
}

/// The contents of the files of a step, and the deleted files.
type StepContents = Result<(BTreeMap<String, Option<String>>, Vec<String>)>;

impl App {
    /// Resolves the anchor of a plan claim in the step from `before` to `after`.
    fn plan_anchor(&mut self, claim: &PlanClaim, base: &str, target: &str, before: &str, after: &str) -> Result<Option<String>> {
        let Some(at) = &claim.at else { return Ok(None) };
        let Some((side @ ("base" | "target" | "before" | "after"), rest)) = at.split_once(':') else {
            anyhow::ensure!(claim.up == 0, "`up` needs a position, not an anchor");
            return Ok(Some(at.clone()));
        };
        let (file, line, column) = parse_position(rest)?;
        let (tree, line) = match side {
            "base" => {
                let hunks = self.repo.hunks(base, before, Some(&file))?;
                (
                    before,
                    map_line(&hunks, line).with_context(|| format!("{at}: an earlier step changed this line; use a `before:` position"))?,
                )
            }
            "target" => {
                let hunks = self.repo.hunks(target, after, Some(&file))?;
                (
                    after,
                    map_line(&hunks, line).with_context(|| format!("{at}: this line is not in the tree after the step yet"))?,
                )
            }
            "before" => (before, line),
            _ => (after, line),
        };
        let ws = self.workspace(tree)?;
        let mut anchor = semilla_syntax::anchor_at(&ws, &file, line, column.map(|c| c.saturating_sub(1)))
            .with_context(|| format!("{at}: no item at {file}:{line}"))?;
        for _ in 0..claim.up {
            anchor = anchor
                .parent()
                .with_context(|| format!("{at}: the anchor has no parent inside its item"))?;
        }
        Ok(Some(anchor.to_string()))
    }

    /// Writes a draft plan for the remaining replay: from the base to the target.
    pub(crate) fn replay_plan(&mut self) -> Result<Plan> {
        let session = self.load_session()?;
        let replay = session
            .replay
            .clone()
            .context("no replay is in progress; start one with `semilla replay begin`")?;
        let base = session.changeset.base_tree.clone();
        let target = replay.target.clone();
        let (base_ws, target_ws) = (self.workspace(&base)?, self.workspace(&target)?);
        let hunks = self.repo.hunks(&base, &target, None)?;
        let mut drafter = Drafter::new(&base_ws, &target_ws, &hunks);
        drafter.join_pairs();
        let drafts = drafter.drafts();
        let mut trees = DraftTrees {
            base: &base,
            target: &target,
            current: base.clone(),
            contents: BTreeMap::new(),
        };
        let mut plan = Plan::default();
        for draft in drafts {
            if let Some(step) = self.draft_step(&mut trees, draft, &drafter.unit_hunks)? {
                plan.steps.push(step);
            }
        }
        Ok(plan)
    }

    /// The new content of each file that a plan step changes, from the tree before the step:
    /// first the takes (all hunks of one file come from one diff), then the hand edits. Returns
    /// the problems too (a take that matches no hunk, a `find` text that is not unique).
    pub(crate) fn step_contents(&mut self, before: &str, target: &str, step: &PlanStep) -> StepContents {
        let mut problems = Vec::new();
        let (before_ws, target_ws) = (self.workspace(before)?, self.workspace(target)?);
        let by_file = take::take_ranges(&step.take, &before_ws, &target_ws, &mut problems);
        let before_dir = self.repo.materialize(before)?;
        let target_dir = self.repo.materialize(target)?;
        let sides = take::Sides {
            before,
            target,
            before_dir: &before_dir,
            target_dir: &target_dir,
        };
        let mut contents = take::take_contents(&self.repo, &sides, by_file, &mut problems)?;
        // The hand edits work on the result of the takes.
        take::apply_edits(&step.edits, &before_ws, &before_dir, &mut contents, &mut problems);
        Ok((contents, problems))
    }

    /// Applies a whole plan: starts again from the base of the replay, runs each step, and checks
    /// the change set (phase 1, or both phases with `full`).
    pub(crate) fn replay_apply(&mut self, plan: &Plan, full: bool) -> Result<Applied> {
        let mut session = self.load_session()?;
        let replay = session
            .replay
            .clone()
            .context("no replay is in progress; start one with `semilla replay begin`")?;
        let base = session.changeset.base_tree.clone();
        self.apply_from_base(plan, &mut session, &replay.target, &base)?;

        let mut text = String::new();
        let mut problems = 0;
        let mut build_stops = BuildStops::default();
        let trees = ReplayTrees {
            base: &base,
            target: &replay.target,
        };
        let mut plan_lines: Vec<StepLines> = Vec::new();
        for step in &plan.steps {
            let lines = self.apply_plan_step(step, &trees, &mut build_stops)?;
            problems += lines.lines.len();
            plan_lines.push(lines);
        }
        let mut session = self.load_session()?;
        let group_lines = self.apply_plan_groups(plan, &mut problems)?;
        session = self.load_session().unwrap_or(session);
        let remaining = self.replay_remaining(&session)?.unwrap_or_default();
        let at_target = self.repo.write_tree()? == replay.target;

        // Check the whole change set.
        let saved = self.no_bodies;
        self.no_bodies = saved || !full;
        let set = self.current_changeset()?;
        let result = self.check_set(&set, true);
        self.no_bodies = saved;
        let result = result?;
        if !full {
            self.queue_session(&set)?;
        }
        for (index, (step, mut lines)) in plan.steps.iter().zip(plan_lines).enumerate() {
            let report = result
                .report
                .steps
                .iter()
                .find(|report| report.step == index)
                .filter(|report| crate::app::hard_problem(report));
            lines.add_problems_of(report);
            lines.put(&mut text, index, &step.intent);
        }
        text.push_str(&group_lines);
        text.push('\n');
        text.push_str(&result.text);
        put_line(&mut text, &format!("replay: {remaining}"));
        let checked = if full {
            result.report.accepted
        } else {
            crate::phase1_ok(&result.report)
        };
        let ok = problems == 0 && at_target && checked;
        build_stops.put_end_line(&mut text, ok, full);
        Ok(Applied { text, ok })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk(old_start: usize, old_count: usize, new_start: usize, new_count: usize) -> Hunk {
        Hunk {
            file: "f".into(),
            old_start,
            old_count,
            new_start,
            new_count,
            lines: Vec::new(),
        }
    }

    #[test]
    fn lines_map_through_hunks() {
        // Two lines inserted after line 3, line 6 replaced by three lines.
        let hunks = [hunk(3, 0, 4, 2), hunk(6, 1, 8, 3)];
        assert_eq!(map_line(&hunks, 2), Some(2));
        assert_eq!(map_line(&hunks, 3), Some(3));
        assert_eq!(map_line(&hunks, 4), Some(6));
        assert_eq!(map_line(&hunks, 6), None);
        assert_eq!(map_line(&hunks, 7), Some(11));
    }

    #[test]
    fn words_replace_whole() {
        assert_eq!(
            replace_word("scale(v, 2); rescale(v); scale_x; x.scale", "scale", "multiply"),
            ("multiply(v, 2); rescale(v); scale_x; x.multiply".to_string(), 2)
        );
    }

    #[test]
    fn positions_parse() {
        assert_eq!(parse_position("src/a.rs:12:5").unwrap(), ("src/a.rs".into(), 12, Some(5)));
        assert_eq!(parse_position("src/a.rs:12").unwrap(), ("src/a.rs".into(), 12, None));
        assert!(parse_position("src/a.rs").is_err());
    }
}

#[cfg(test)]
mod field_tests {
    use super::replace_field;

    #[test]
    fn a_field_rename_changes_only_the_field_positions() {
        let text = "pub struct A {\n    pub balance: u64,\n}\n/// The new balance.\nfn f(balance: u64, a: &mut A) -> u64 {\n    let b = A { balance: 0 };\n    a.balance += balance;\n    let A { balance: x } = b;\n    a.balance() + x + \"balance\".len() as u64\n}\n";
        let (out, count) = replace_field(text, "balance", "cents");
        assert_eq!(count, 4, "{out}");
        assert!(
            out.contains("pub cents: u64") && out.contains("A { cents: 0 }") && out.contains("a.cents += balance;") && out.contains("A { cents: x }"),
            "{out}"
        );
        assert!(
            out.contains("fn f(balance: u64") && out.contains("The new balance.") && out.contains("a.balance()") && out.contains("\"balance\""),
            "{out}"
        );
    }
}
