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

use std::collections::BTreeMap;

use semilla_core::EntryKind;
use semilla_syntax::{EditKind, Workspace};

use crate::diffmap::NodeKind;
use crate::{BodyComparison, BodyStatus, MirPlace, StepOutcome};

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
