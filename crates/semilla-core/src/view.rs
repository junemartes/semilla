//! The data that the UI shows.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// The status of a node or an edge in a diff view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Same,
    Added,
    Removed,
    Changed,
    Moved,
}

impl Status {
    /// The marker in the change tree (design section 11.4).
    #[must_use]
    pub fn marker(self) -> &'static str {
        match self {
            Status::Same => "≡",
            Status::Added => "+",
            Status::Removed => "−",
            Status::Changed => "~",
            Status::Moved => "→",
        }
    }
}

/// One node of the change tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    /// The anchor text, or a file path for non-Rust files.
    pub id: String,
    pub label: String,
    pub status: Status,
    /// The head line of the judgment of a statement, for example `no code: no pair of the
    /// statement is in Rust code`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    /// Prints the tree as text, as in design section 11.4.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.render_into(&mut out, "", true, true);
        out
    }

    fn render_into(&self, out: &mut String, prefix: &str, last: bool, root: bool) {
        let branch = if root {
            ""
        } else if last {
            "└─ "
        } else {
            "├─ "
        };
        out.push_str(prefix);
        out.push_str(branch);
        out.push_str(self.status.marker());
        out.push(' ');
        // A label can hold a file name or a literal text: no hidden character gets out (5k, A2).
        out.push_str(&crate::text::inline(&self.label));
        if let Some(summary) = &self.summary {
            let _ = write!(out, "   ({})", crate::text::inline(summary));
        }
        out.push('\n');
        let child_prefix = if root {
            String::new()
        } else {
            format!("{prefix}{}", if last { "   " } else { "│  " })
        };
        for (index, child) in self.children.iter().enumerate() {
            child.render_into(out, &child_prefix, index + 1 == self.children.len(), false);
        }
    }
}

/// The kind of a node in the workspace graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphNodeKind {
    Crate,
    Module,
    Function,
    Type,
    Trait,
    Impl,
    Other,
    /// A function outside the workspace (design option B).
    External,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    /// The item path.
    pub id: String,
    pub label: String,
    pub kind: GraphNodeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub status: Status,
    /// The number of changes inside this node.
    #[serde(default)]
    pub changes: usize,
    /// For external leaves: badges from the signature (`err`, `mut`, `async`, `unsafe`, `never`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<String>,
    /// True for the entry points (`main`, `pub` items, tests).
    #[serde(default)]
    pub entry: bool,
    /// True for test functions.
    #[serde(default)]
    pub test: bool,
    /// The file of the item, relative to the workspace root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphEdgeKind {
    /// A crate depends on another crate.
    Depends,
    /// A function calls another function.
    Call,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: GraphEdgeKind,
    pub status: Status,
}

/// The workspace graph (design section 10): crates, modules, items, and calls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    /// [R114-10] True when the tree has no record of the compiler: each test mark and each
    /// entry waits for the build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_render() {
        let node = |label: &str, status, summary: Option<&str>, children| TreeNode {
            id: label.into(),
            label: label.into(),
            status,
            summary: summary.map(str::to_string),
            children,
        };
        let pairs = vec![node("moved a", Status::Moved, None, vec![]), node("added b", Status::Added, None, vec![])];
        let tree = node("[1] move fn a", Status::Changed, Some("no body: no pair"), pairs);
        assert_eq!(tree.render(), "~ [1] move fn a   (no body: no pair)\n├─ → moved a\n└─ + added b\n");
    }
}
