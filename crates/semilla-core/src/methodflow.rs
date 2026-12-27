//! The index of the declarations of a checked intent, with the statements that change them.

use serde::{Deserialize, Serialize};

use crate::view::Status;

/// The declarations of the two trees, and the files of each statement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFlow {
    /// Declaration sites include items without an executable body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ProjectItem>,
    /// Both sides of each statement, including moves with no changed lines.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub statement_files: std::collections::BTreeMap<usize, std::collections::BTreeSet<String>>,
    /// The new path of each old file that a statement moves.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub moved_files: std::collections::BTreeMap<String, String>,
}

impl ProjectFlow {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.statement_files.is_empty() && self.moved_files.is_empty()
    }
}

/// An unchanged site shared by both trees is stored once on the new side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<ItemSite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<ItemSite>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statements: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionSource {
    pub first: usize,
    pub text: String,
}

/// Identity is local to one revision and file. The parent is the
/// enclosing declaration, even for nested items in a function body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSite {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<FunctionSource>,
    pub file: String,
    pub id: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    pub kind: String,
    pub name: String,
    pub line: usize,
    pub end: usize,
    /// The first byte identifies the exact node in a lossless syntax tree.
    pub start: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<(String, String)>,
}
