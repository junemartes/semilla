//! An overlay of two complete source-level control flow graphs. Each side
//! contains exactly the nodes and edges that have a value for that revision.
//! Indices refer to the common node array, even when only one side is visible.

use serde::{Deserialize, Serialize};

use crate::view::{FlowKind, Status};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodGraph {
    pub old: Option<MethodSite>,
    pub new: Option<MethodSite>,
    /// Original intent statement numbers in this method.
    pub statements: Vec<usize>,
    pub nodes: Vec<MethodNode>,
    pub edges: Vec<MethodEdge>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSite {
    pub file: String,
    pub line: usize,
    /// The enclosing items disambiguate methods with the same name.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodNode {
    pub old: Option<NodeLabel>,
    pub new: Option<NodeLabel>,
    pub status: Status,
    pub statements: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeLabel {
    pub line: usize,
    pub text: String,
    pub kind: FlowKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodEdge {
    pub from: usize,
    pub to: usize,
    /// An empty label is fallthrough. None means this edge is absent.
    pub old: Option<String>,
    pub new: Option<String>,
    pub status: Status,
    pub statements: Vec<usize>,
}
