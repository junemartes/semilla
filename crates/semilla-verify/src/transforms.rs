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

use crate::MirPlace;
use crate::diffmap::NodeKind;

pub const RULE_SAME_ORDER: &str = "R94.4-1";
pub const RULE_ORDER: &str = "R94.4-3";
pub const RULE_IMPL: &str = "R95.4-1";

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
