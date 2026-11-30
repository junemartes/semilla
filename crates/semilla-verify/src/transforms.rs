//! The transformations of the map of the diff (design 94): extract, inline, and reorder.
//!
//! The MIR checks are in `semilla_normal::transform` (the callee put in at its call, and a new
//! order of the same parts). This module reads their results and the syntax tree, and gives
//! the nodes of each transformation their kind:
//!
//! - [R94.1-1] [R94.2-1] an extract or an inline of a function: the nodes at the call (the
//!   region) and the node of the callee are one entry "extract" ("inline"); the elements that
//!   the check does not explain are one real edit of their own (R94.1-2);
//! - [R94.1-3] a tie of two candidates for one region gives no pair, and a template of each;
//! - [R94.3-1] [R94.3-2] an extracted or an inlined variable;
//! - [R94.4-1] [R94.4-2] [R94.4-3] a new order of statements, arms, fields, variants, items;
//! - [R94.5-1] the cases where a call is not its inlined body (`#[track_caller]`);
//! - [R94.6-1] the statements `#[extract]` and `#[inline]` anchor a candidate.
//!
//! Each rule reads data that the step already has: no search, no solver. When the data is not
//! sure, the node is a real edit (never the reverse).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{EntryKind, Fact};
use semilla_syntax::{Edit, EditKind, ItemKind, Workspace};

use crate::diffmap::NodeKind;
use crate::{BodyComparison, BodyStatus, MirPlace, MirTransform, StepInput, StepOutcome};

mod apply;
mod orders;
mod planning;

use orders::OpenNode;
use planning::Planner;

pub const RULE_EXTRACT: &str = "R94.1-1";
pub const RULE_LEFT: &str = "R94.1-2";
pub const RULE_TIE: &str = "R94.1-3";
pub const RULE_INLINE: &str = "R94.2-1";
pub const RULE_VARIABLE: &str = "R94.3-1";
pub const RULE_VARIABLE_ORDER: &str = "R94.3-2";
pub const RULE_SAME_ORDER: &str = "R94.4-1";
pub const RULE_INDEPENDENT: &str = "R94.4-2";
pub const RULE_ORDER: &str = "R94.4-3";
pub const RULE_REFUSED: &str = "R94.5-1";
pub const RULE_STATEMENT: &str = "R94.6-1";
pub const RULE_REGION_ORDER: &str = "R95.1-1";
pub const RULE_REGION_VARIABLE: &str = "R95.1-2";
pub const RULE_REGION_EXTRACT: &str = "R95.1-3";
pub const RULE_PURE_CALL: &str = "R95.2-1";
pub const RULE_GENERIC: &str = "R95.3-1";
pub const RULE_IMPL: &str = "R95.4-1";
pub const RULE_EARLY_RETURN: &str = "R95.5-1";
pub const RULE_WRITTEN_PARAMETER: &str = "R95.5-2";
pub const RULE_RESULT_PLACE: &str = "R95.5-3";
pub const RULE_CLOSURE: &str = "R95.6-1";

/// The mark of an order that can matter.
pub const ORDER_MATTERS: &str = "the order can matter";

/// One entry of the code that a transformation does not explain (R94.1-2).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Left {
    pub inline: bool,
    pub body: String,
    pub callee: String,
    /// The places of the elements that differ after the check: old (0) and new (1).
    pub places: [Vec<MirPlace>; 2],
    /// The edit of the node of the call.
    pub node: usize,
    /// [R98.6-1] The id of the entry of the code left (R94.1-2): the graph changes of its places
    /// go to it (design 98).
    #[serde(default)]
    pub fact: String,
}

/// One transformation of the step that the map applies (for the check of a statement).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Applied {
    pub inline: bool,
    pub body: String,
    pub callee: String,
    /// The edits of the nodes of the entry.
    pub edits: Vec<usize>,
    /// The count of the elements that the check explains, and of the elements left.
    pub explained: usize,
    pub left: usize,
}

/// [R110.1-5] The result of one stated extract, inline, or map of code by the syntax (pass A):
/// the nodes of its site, or the cause of a false or a not placed statement (`false: …`,
/// `not placed: …`). The compiled check gives only the judgment of a statement that holds.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MovedSite {
    pub inline: bool,
    pub body: String,
    pub callee: String,
    pub nodes: std::collections::BTreeSet<usize>,
    pub miss: Option<String>,
}

/// The plan of the transformations of a step: the kind of each node that a transformation
/// gives, the nodes whose facts make one entry, and the entries of the code left.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Plan {
    pub nodes: BTreeMap<usize, NodeKind>,
    pub joins: Vec<(usize, usize)>,
    pub left: Vec<Left>,
    pub applied: Vec<Applied>,
    /// [R94.6-1] The candidates of each statement of the agent that does not hold, with the
    /// cause: `(inline, body, callee)`.
    #[serde(with = "semilla_core::stored::pairs")]
    pub failed: BTreeMap<(bool, String, String), String>,
    /// [R94.1-3] The notes of the ties, and the templates of each candidate.
    pub notes: Vec<String>,
    pub templates: Vec<String>,
    /// [R97.2-2] [R97.7-1] The statements `#[rewrite]` of the closure form, the groups of the
    /// repeated edits, and the templates of the closure form (design 97).
    pub rewrites: crate::rewrites::Plan,
    /// [R103.4-1] The pairs of types (design 103): the statements `#[relation]` of the
    /// conversion form and the pairs that Semilla derives alone.
    pub types: Vec<crate::typepair::Checked>,
    /// [R104.6-1] The entries of the maps of code across functions (design 104).
    #[serde(default)]
    pub maps: Vec<crate::codemap::MapEntry>,
    /// [R104.7-2] The nodes of a possible move across methods that Semilla is not sure of, with
    /// the cause.
    #[serde(default)]
    pub possible: BTreeMap<usize, String>,
    /// [R106.1-1] The nodes that a statement of the agent owns (phase 1 of design 106). A part
    /// that Semilla derives never takes such a node, and a statement can take a node of a part
    /// that Semilla derives.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub stated: std::collections::BTreeSet<usize>,
    /// [R110.1-5] The result of each stated extract, inline, and map of code by the syntax.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<MovedSite>,
}

impl Plan {
    /// [R110.1-5] The compiled form of a stated extract, inline, or map of code (pass B): the
    /// text of the compiled check that holds, or the cause of a compiled check that does not
    /// hold. It gives only the judgment of the statement.
    pub(crate) fn translation(&self, inline: bool, body: &str, callee: &str) -> Result<String, String> {
        let key = (inline, body.to_string(), callee.to_string());
        if let Some(cause) = self.failed.get(&key) {
            return Err(cause.clone());
        }
        let applied = self
            .applied
            .iter()
            .find(|applied| (applied.inline, &applied.body, &applied.callee) == (inline, &key.1, &key.2))
            .ok_or_else(|| {
                format!(
                    "the compiled check has no {} `{body}` → `{callee}` in the map ({RULE_STATEMENT})",
                    word(inline)
                )
            })?;
        // [R104.6-1] A map of code across functions (design 104).
        let map = self
            .maps
            .iter()
            .any(|map| (map.inline, &map.body, &map.callee) == (inline, &key.1, &key.2) && map.source.is_empty());
        let left = match (applied.left, map) {
            (0, _) => String::new(),
            (count, true) => format!(
                "; {count} element place(s) differ: real edits inside the map ({})",
                crate::codemap::RULE_INSIDE
            ),
            (count, false) => format!("; {count} element place(s) differ: a real edit of its own"),
        };
        Ok(if map {
            format!(
                "the map check finds {} element place(s) of moved code (equal under the maps){left} ({})",
                applied.explained,
                crate::codemap::RULE_MAP
            )
        } else {
            format!(
                "the MIR of `{callee}` put in at the call explains {} element place(s) of the {} body{left} ({RULE_STATEMENT})",
                applied.explained,
                if inline { "new" } else { "old" }
            )
        })
    }

    /// [R106.1-1] A statement takes a node: the kind of the node is the kind of the statement,
    /// and the node leaves each join and each possible move of a part that Semilla derives.
    pub(crate) fn take(&mut self, edit: usize, kind: NodeKind) {
        if self.nodes.contains_key(&edit) && !self.stated.contains(&edit) {
            self.joins.retain(|(a, b)| *a != edit && *b != edit);
            self.possible.remove(&edit);
        }
        self.nodes.insert(edit, kind);
        self.stated.insert(edit);
    }
}

fn kind_of(inline: bool) -> EntryKind {
    if inline { EntryKind::Inline } else { EntryKind::Extract }
}

fn word(inline: bool) -> &'static str {
    if inline { "inline" } else { "extract" }
}

/// [R94.6-1] The statements of the agent: `--same 'extract BODY CALLEE'` and `--same 'inline
/// BODY CALLEE'` (the short forms of `#[extract]` and `#[inline]`): `(inline, body, callee)`.
#[must_use]
pub fn statements(input: &StepInput) -> Vec<(bool, String, String)> {
    input
        .step
        .agent
        .same
        .iter()
        .filter_map(|text| {
            let mut words = text.split_whitespace();
            let inline = match words.next()? {
                "extract" => false,
                "inline" => true,
                _ => return None,
            };
            let (body, callee) = (words.next()?, words.next()?);
            words.next().is_none().then(|| (inline, body.to_string(), callee.to_string()))
        })
        .collect()
}

/// True if the item of a body has the attribute `#[track_caller]` (R94.5-1).
fn track_caller(tree: &Workspace, path: &str) -> bool {
    tree.items.get(path).is_some_and(|item| {
        item.attrs.iter().any(|attr| {
            attr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|part| part == "track_caller")
        })
    })
}

/// The source text of a place, on one line.
pub fn source_text(tree: &Workspace, place: &MirPlace) -> Option<String> {
    let text = tree.rust_files.get(&place.0)?;
    let part = text.get(place.1..place.2)?;
    Some(semilla_core::text::flat_text(part))
}

/// The line of a byte offset in a file of a tree (1 for the first line).
pub fn line_of(tree: &Workspace, file: &str, offset: usize) -> Option<usize> {
    let text = tree.rust_files.get(file)?;
    Some(text.get(..offset.min(text.len()))?.matches('\n').count() + 1)
}

/// The places of a list of elements.
fn places(list: &[crate::MirElement]) -> BTreeSet<MirPlace> {
    list.iter().filter_map(|element| element.tokens.clone()).collect()
}

/// The body comparison of a name.
fn body<'b>(bodies: &'b [BodyComparison], name: &str) -> Option<&'b BodyComparison> {
    bodies.iter().find(|body| body.name == name)
}

/// True if a place is inside the range of a body.
pub(crate) fn inside(place: &MirPlace, body: Option<&BodyComparison>) -> bool {
    match body.and_then(|body| Some((body.span.as_ref()?.0.clone(), body.range?))) {
        Some((file, (start, end))) => place.0 == file && place.1 >= start && place.2 <= end,
        None => false,
    }
}

/// [R94.1-1] The plan of the transformations of a step.
pub(crate) fn plan(input: &StepInput, outcome: &StepOutcome) -> Plan {
    let mut planner = Planner::new(input, outcome);
    planner.run();
    let mut out = planner.out;
    variables_and_orders(input, outcome, &planner.nodes, &mut out);
    one_variable(outcome, &mut out);
    out
}

/// [R94.6-1] The text of the elements that differ after the check of a candidate.
fn differ_text(trees: [&Workspace; 2], found: &MirTransform) -> String {
    let mut parts = Vec::new();
    for side in 0..2 {
        for element in found.left[side].iter().take(3) {
            if let Some(text) = element.tokens.as_ref().and_then(|place| source_text(trees[side], place)) {
                parts.push(format!("{} `{text}`", if side == 0 { "old" } else { "new" }));
            }
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("; the elements that differ: {}", parts.join(", "))
    }
}

/// [R94.6-1] [R94.1-3] The template of the statement of a candidate. [R104.5-1] A side with a
/// list `A,B` has the list form `[before::A, before::B]`.
#[must_use]
pub fn template(inline: bool, body: &str, callee: &str) -> String {
    let short = |path: &str| path.split(',').next().unwrap_or(path).rsplit("::").next().unwrap_or(path).to_string();
    if inline {
        format!(
            "#[inlined({}, from = {})] fn {}_from_{}() {{}}",
            list_text("after", body),
            list_text("before", callee),
            short(body),
            short(callee)
        )
    } else {
        format!(
            "#[extract({}, into = {})] fn {}_into_{}() {{}}",
            list_text("before", body),
            list_text("after", callee),
            short(body),
            short(callee)
        )
    }
}

/// [R104.5-1] The text of one side of a statement of a map of code: `before::A`, or the list
/// `[before::A, before::B]` for the short form `A,B`.
#[must_use]
pub fn list_text(version: &str, paths: &str) -> String {
    let list: Vec<String> = paths
        .split(',')
        .filter(|path| !path.is_empty())
        .map(|path| format!("{version}::{path}"))
        .collect();
    if list.len() == 1 {
        list[0].clone()
    } else {
        format!("[{}]", list.join(", "))
    }
}

/// The comparison of a body by its name.
fn body_of<'o>(outcome: &'o StepOutcome, name: &str) -> Option<&'o BodyComparison> {
    body(&outcome.bodies, name)
}

/// The block path of a statement anchor: the path without its last segment.
fn block_of(anchor: &semilla_core::Anchor) -> Option<(String, Vec<String>)> {
    let path: Vec<String> = anchor.path.iter().map(std::string::ToString::to_string).collect();
    let (_, parent) = path.split_last()?;
    Some((anchor.item.clone(), parent.to_vec()))
}

/// The text of the places of a dependence of a reorder, for its cause.
fn dependence_text(tree: &Workspace, dependent: &[(Option<MirPlace>, Option<MirPlace>, String)]) -> String {
    // The pair with the longest source texts names the parts best.
    let length = |place: &Option<MirPlace>| place.as_ref().map_or(0, |place| place.2.saturating_sub(place.1));
    match dependent.iter().max_by_key(|(a, b, _)| length(a).min(length(b))) {
        Some((a, b, cause)) => {
            let text = |place: &Option<MirPlace>| place.as_ref().and_then(|place| source_text(tree, place)).map(|text| format!("`{text}`"));
            match (text(a), text(b)) {
                (Some(a), Some(b)) if a != b => format!("{cause}: {a} and {b}"),
                (Some(a), _) | (_, Some(a)) => format!("{cause}: {a}"),
                _ => cause.clone(),
            }
        }
        None => String::new(),
    }
}

/// [R94.4-3] True if two arm patterns are disjoint by their text (Decided by Claude, a
/// conservative rule): two different literals, or two paths of variants with different last
/// segments, for each pair of their alternatives (`|`). A binding, a wildcard, a range, and
/// each other form can match each value.
#[must_use]
pub fn disjoint(first_text: &str, second_text: &str) -> bool {
    fn alternatives(text: &str) -> Vec<String> {
        let mut parts = Vec::new();
        let (mut depth, mut start) = (0i32, 0);
        for (at, c) in text.char_indices() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                '|' if depth == 0 => {
                    parts.push(text[start..at].trim().to_string());
                    start = at + 1;
                }
                _ => {}
            }
        }
        parts.push(text[start..].trim().to_string());
        parts.into_iter().filter(|part| !part.is_empty()).collect()
    }
    enum Form {
        Literal(String),
        Variant(String, String),
        Other,
    }
    fn form(text: &str) -> Form {
        let text = text.trim();
        let literal = text.strip_prefix('-').unwrap_or(text);
        let number =
            literal.chars().next().is_some_and(|c| c.is_ascii_digit()) && literal.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if number
            || (text.starts_with('"') && text.ends_with('"') && text.len() >= 2)
            || (text.starts_with('\'') && text.ends_with('\'') && text.len() >= 3)
            || text == "true"
            || text == "false"
        {
            return Form::Literal(text.to_string());
        }
        let head = text.split(['(', '{']).next().unwrap_or(text).trim();
        let path_like = head.contains("::") && head.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
        if path_like && !text.contains("..=") && !text.contains(" @ ") {
            let (prefix, last) = head.rsplit_once("::").unwrap_or(("", head));
            return Form::Variant(prefix.to_string(), last.to_string());
        }
        Form::Other
    }
    let (left, right) = (alternatives(first_text), alternatives(second_text));
    !left.is_empty()
        && !right.is_empty()
        && left.iter().all(|x| {
            right.iter().all(|y| match (form(x), form(y)) {
                (Form::Literal(p), Form::Literal(q)) => p != q,
                (Form::Variant(p, x), Form::Variant(q, y)) => p == q && x != y,
                _ => false,
            })
        })
}

/// The index of an arm anchor (`…/arm[2].pat` gives 2).
fn arm_index(anchor: &semilla_core::Anchor) -> Option<usize> {
    anchor.path.last()?.to_string().strip_prefix("arm[")?.split(']').next()?.parse().ok()
}

/// The pattern of the arm of an arm anchor (`…/arm[2].pat`) in a tree, and the patterns of the
/// arms that it passes when it goes to the index `to` (the arms between the two places).
fn arm_patterns(tree: &Workspace, anchor: &semilla_core::Anchor, to: usize) -> Option<(String, Vec<String>)> {
    let item = tree.items.get(&anchor.item)?;
    let (last, parent) = anchor.path.split_last()?;
    let from = arm_index(anchor)?;
    let mut node = item.body.as_ref()?;
    for segment in parent {
        let role = segment.to_string();
        node = node.children.iter().find(|child| child.role == role)?;
    }
    let own = node.children.iter().find(|child| child.role == last.to_string())?.text.clone();
    let (low, high) = (from.min(to), from.max(to));
    let passed: Vec<String> = (low..=high)
        .filter(|index| *index != from)
        .filter_map(|index| {
            node.children
                .iter()
                .find(|child| child.role == format!("arm[{index}].pat"))
                .map(|child| child.text.clone())
        })
        .collect();
    Some((own, passed))
}

/// [R94.3-1] [R94.3-2] [R94.4-1] [R94.4-2] [R94.4-3] The kinds of the extracted and the inlined
/// variables, of the statements and the arms with a new place in their block, and of the
/// fields and the variants in another order.
fn variables_and_orders(input: &StepInput, outcome: &StepOutcome, nodes: &[usize], out: &mut Plan) {
    let trees = [input.before, input.after];
    let open: Vec<usize> = nodes.iter().copied().filter(|index| !out.nodes.contains_key(index)).collect();
    for index in open {
        let Some(node) = OpenNode::new(trees, outcome, index) else {
            continue;
        };
        let edit = &outcome.edits[index];
        match &edit.refactor {
            Some(semilla_syntax::Refactor::Extract { .. } | semilla_syntax::Refactor::Inline { .. }) => {
                let inline = matches!(edit.refactor, Some(semilla_syntax::Refactor::Inline { .. }));
                out.nodes.insert(index, node.variable(inline));
            }
            Some(semilla_syntax::Refactor::Moved { .. } | semilla_syntax::Refactor::Arm { .. }) => {
                let arm = matches!(edit.refactor, Some(semilla_syntax::Refactor::Arm { .. }));
                if let Some(found) = node.moved(arm) {
                    out.nodes.insert(index, found);
                }
            }
            None if edit.kind == EditKind::Members => {
                if let Some(found) = members(input, outcome, edit) {
                    out.nodes.insert(index, found);
                }
            }
            _ => {}
        }
    }
}

/// [R94.3-2] The nodes of one extracted or inlined variable (its `let` and its uses, in one
/// item) have one result: a node that is a real edit makes each node of the variable one.
fn one_variable(outcome: &StepOutcome, out: &mut Plan) {
    let mut groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (index, found) in &out.nodes {
        let Some(edit) = outcome.edits.get(*index) else { continue };
        let var = match &edit.refactor {
            Some(semilla_syntax::Refactor::Extract { var, .. } | semilla_syntax::Refactor::Inline { var, .. }) => var.clone(),
            _ => continue,
        };
        let item = edit.after.as_ref().or(edit.before.as_ref()).map_or_default(|anchor| anchor.item.clone());
        let _ = found;
        groups.entry((item, var)).or_default().push(*index);
    }
    for indexes in groups.values() {
        let strong = indexes
            .iter()
            .filter_map(|index| out.nodes.get(index))
            .find(|found| found.kind.is_real() || found.order.is_some())
            .cloned();
        if let Some(strong) = strong {
            for index in indexes {
                out.nodes.insert(*index, strong.clone());
            }
        }
    }
}

/// [R94.4-1] [R94.4-3] A new order of the fields of a struct with names, or of the variants of an
/// enum: the same members in another order. `None`: not a reorder (a tuple struct keeps the
/// type change: its fields have no names).
fn members(input: &StepInput, outcome: &StepOutcome, edit: &Edit) -> Option<NodeKind> {
    let (old, new) = (edit.before.as_ref()?, edit.after.as_ref()?);
    let (a, b) = (input.before.items.get(&old.item)?, input.after.items.get(&new.item)?);
    if !matches!(a.kind, ItemKind::Struct | ItemKind::Enum) || a.kind != b.kind {
        return None;
    }
    let (mut x, mut y) = (a.members.clone(), b.members.clone());
    if x == y {
        return None;
    }
    x.sort();
    y.sort();
    // A field with no name (a tuple struct) has a number as its member.
    let unnamed = a.members.iter().any(|member| {
        member
            .rsplit(['.', ':'])
            .next()
            .is_some_and(|last| last.chars().all(|c| c.is_ascii_digit()))
    });
    if x != y || unnamed {
        return None;
    }
    let what = if a.kind == ItemKind::Struct { "fields" } else { "variants" };
    // [R94.4-3] A `repr` fixes the layout; a derive or an attribute macro makes code that reads
    // the members in order (R65.3-3, `facts::order_reader`).
    let attributes = |item: &semilla_syntax::Item| {
        item.attrs
            .iter()
            .map(|attr| {
                if attr.trim_start().starts_with('#') {
                    attr.clone()
                } else {
                    format!("#[{attr}]")
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let texts = [attributes(a), attributes(b)];
    let repr = texts.iter().any(|text| text.split_whitespace().collect::<String>().contains("#[repr("));
    let reader = crate::facts::order_reader(&texts[1]).or_else(|| crate::facts::order_reader(&texts[0]));
    let changed: Vec<String> = changed_by(outcome, &new.item).iter().map(|body| format!("`{}`", body.name)).collect();
    let listed = |list: &[String]| {
        if list.len() > 3 {
            format!("{} and {} more", list[..3].join(", "), list.len() - 3)
        } else {
            list.join(", ")
        }
    };
    // The variants of a public enum with no explicit discriminant: the values change, and a
    // different crate can read them (`as`).
    let public_values = a.kind == ItemKind::Enum && b.vis.trim() == "pub" && !b.text.contains('=');
    let cause = if repr {
        Some(format!(
            "a `#[repr]` of the type fixes the layout: the order of the {what} is a part of it"
        ))
    } else if !changed.is_empty() {
        Some(format!(
            "the MIR of {} body(ies) reads the order of the {what}: {}",
            changed.len(),
            listed(&changed)
        ))
    } else if let Some(reader) = reader {
        Some(reader)
    } else if public_values {
        Some("the discriminant values of the variants change (no explicit value), and a different crate can read them (`as`)".to_string())
    } else {
        None
    };
    if let Some(cause) = cause {
        return Some(NodeKind {
            kind: EntryKind::Reorder,
            syntax_only: false,
            rule: RULE_ORDER,
            check: cause.clone(),
            order: Some(cause),
        });
    }
    let check =
        format!("the {what} in another order; the MIR of each body is equal under the map of the {what} by name; the compiled code is the same");
    Some(NodeKind {
        kind: EntryKind::Reorder,
        syntax_only: false,
        rule: RULE_SAME_ORDER,
        check,
        order: None,
    })
}

/// [R94.4-3] The changed bodies of a step with no edit at their place that a new order of the
/// members of `ty` changes: a trait impl of the type (a derived `Debug`, `PartialOrd`, `Ord`,
/// `Hash`), or a body whose changed elements name the type.
#[must_use]
pub fn changed_by<'o>(outcome: &'o StepOutcome, ty: &str) -> Vec<&'o BodyComparison> {
    let impl_of = format!("<{ty} as ");
    outcome
        .bodies
        .iter()
        .filter(|body| matches!(body.status, BodyStatus::Different { .. }))
        .filter(|body| {
            body.name.starts_with(&impl_of)
                || body.elements.as_ref().is_some_and(|diff| {
                    diff.old.iter().chain(&diff.new).any(|element| {
                        element
                            .symbols
                            .iter()
                            .any(|symbol| symbol.path == ty || symbol.path.starts_with(&format!("{ty}::")))
                    })
                })
        })
        .collect()
}

/// [R94.4-3] The types of the step whose members get a new order (a reorder entry).
#[must_use]
pub fn reordered_types(outcome: &StepOutcome) -> Vec<(String, String)> {
    outcome
        .transforms
        .nodes
        .iter()
        .filter(|(_, found)| found.kind == EntryKind::Reorder)
        .filter_map(|(index, _)| {
            let edit = outcome.edits.get(*index)?;
            (edit.kind == EditKind::Members).then(|| {
                edit.after.as_ref().map(|anchor| {
                    (
                        anchor.item.clone(),
                        outcome
                            .fact_of
                            .get(*index)
                            .copied()
                            .flatten()
                            .and_then(|fact| outcome.report.facts.get(fact))
                            .map_or_default(|fact| fact.id.clone()),
                    )
                })
            })?
        })
        .collect()
}

/// [R94.1-2] The fact of the code that a transformation does not explain: a real edit with the
/// lines of its elements.
pub(crate) fn left_fact(trees: [&Workspace; 2], left: &Left, id: usize) -> Fact {
    let mut positions = Vec::new();
    let mut texts: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for side in 0..2 {
        for place in &left.places[side] {
            if let Some(line) = line_of(trees[side], &place.0, place.1) {
                positions.push(semilla_core::Position {
                    file: place.0.clone(),
                    old: side == 0,
                    start: line,
                    end: line_of(trees[side], &place.0, place.2).unwrap_or(line),
                });
            }
            if let Some(text) = source_text(trees[side], place)
                && !texts[side].contains(&text)
            {
                texts[side].push(text);
            }
        }
    }
    let quote = |list: &[String]| list.iter().map(|text| format!("`{text}`")).collect::<Vec<_>>().join(", ");
    let sides = match (texts[0].is_empty(), texts[1].is_empty()) {
        (false, false) => format!("{} → {}", quote(&texts[0]), quote(&texts[1])),
        (false, true) => format!("old {}", quote(&texts[0])),
        (true, false) => format!("new {}", quote(&texts[1])),
        (true, true) => "no source text".into(),
    };
    let kind = match (left.places[0].is_empty(), left.places[1].is_empty()) {
        (true, false) => EntryKind::Add,
        (false, true) => EntryKind::Delete,
        _ => EntryKind::Replace,
    };
    let count = left.places[0].len() + left.places[1].len();
    Fact {
        id: format!("f{id}"),
        at: Some(semilla_core::Anchor::item(&left.body)),
        file: positions.first().map(|position: &semilla_core::Position| position.file.clone()),
        positions: semilla_core::Position::normal(positions),
        part: "transformation".into(),
        description: format!(
            "the code of the {} of `{}` that the MIR does not explain: {sides}",
            word(left.inline),
            left.callee
        ),
        status: "derived".into(),
        category: semilla_core::Category::Semantics,
        compare: semilla_core::Compare::CodeDifferent,
        affected: vec![left.body.clone()],
        kind: Some(kind),
        check: format!("{RULE_LEFT}, {count} MIR element place(s) that differ after the callee is put in at the call"),
        ..Default::default()
    }
}
