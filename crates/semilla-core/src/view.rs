//! The data that the UI shows.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

use crate::ops::{Category, Compare};

/// The status of a node or an edge in a diff view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Same,
    Added,
    Removed,
    Changed,
    Moved,
    /// Code that moved to another node (extract) or from another node (inline).
    Extracted,
    /// A difference without a claim.
    Uncovered,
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
            Status::Extracted => "⤴",
            Status::Uncovered => "✗",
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    /// The compare result of the facts of the node (design 35). With many facts, the node
    /// shows the result that is first in the order of the review report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    /// The step whose build code change the compare with the result `code equal` used (design
    /// 28, invariant I6). `None`: the compare used only the build code of the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_code: Option<usize>,
    /// The claim IDs on this node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<String>,
    /// The diff of a changed leaf, as `⟦old⟧→⟦new⟧` text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// A summary for changed ancestors, for example `2 code different · 1 code equal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The numbers of the steps that made the change of this node. Empty for a change set of one
    /// step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<usize>,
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
        if let Some(diff) = &self.diff {
            out.push_str("   ");
            out.push_str(&crate::text::inline(diff));
        }
        if let Some(category) = self.category {
            match self.compare {
                Some(compare) => {
                    let _ = write!(out, "   [{} · {}]", category.name(), compare.name());
                }
                None => {
                    let _ = write!(out, "   [{}]", category.name());
                }
            }
            if let Some(step) = self.build_code.filter(|_| self.compare == Some(Compare::CodeEqual)) {
                let _ = write!(out, " {}", crate::report::build_code_mark(step));
            }
        }
        if let Some(summary) = &self.summary {
            let _ = write!(out, "   ({})", crate::text::inline(summary));
        }
        if !self.steps.is_empty() {
            let numbers: Vec<String> = self.steps.iter().map(std::string::ToString::to_string).collect();
            let _ = write!(out, "   step{} {}", if numbers.len() == 1 { "" } else { "s" }, numbers.join(", "));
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

/// The kind of a node in a flow graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowKind {
    Entry,
    Exit,
    Statement,
    Branch,
    Loop,
    /// A folded region, for example `… 4 statements unchanged`.
    Summary,
    /// A stub to code outside the frame.
    Stub,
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
        let tree = TreeNode {
            id: "a".into(),
            label: "crate a".into(),
            status: Status::Changed,
            category: None,
            compare: None,
            build_code: None,
            claims: vec![],
            diff: None,
            steps: Vec::new(),
            summary: None,
            children: vec![TreeNode {
                id: "a::f".into(),
                label: "fn f".into(),
                status: Status::Added,
                category: Some(Category::Semantics),
                compare: None,
                build_code: None,
                claims: vec!["c1".into()],
                diff: None,
                steps: Vec::new(),
                summary: None,
                children: vec![],
            }],
        };
        let text = tree.render();
        assert!(text.contains("~ crate a"));
        assert!(text.contains("└─ + fn f   [semantics]"));
        // Design 28, I6: a result `code equal` that used changed build code has the mark.
        let mut tree = tree;
        tree.children[0].compare = Some(Compare::CodeEqual);
        tree.children[0].build_code = Some(1);
        assert!(
            tree.render()
                .contains("└─ + fn f   [semantics · code equal] (with the build code of step 1)")
        );
        tree.children[0].compare = Some(Compare::CodeDifferent);
        assert!(tree.render().contains("└─ + fn f   [semantics · code different]\n"), "{}", tree.render());
    }
}
