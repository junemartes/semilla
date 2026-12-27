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
    /// A nested execution context is keyed by its opening token in this file and revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback: Option<usize>,
    /// File-local declaration that owns this body or closure.
    #[serde(default)]
    pub item: usize,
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
pub struct CallStage {
    pub name: String,
    /// The callbacks are separate bodies. No edge runs from their exits to the caller.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callbacks: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeLabel {
    /// Each chain follows receivers in source order. Independent calls have separate chains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<Vec<CallStage>>,
    /// Half-open UTF-8 byte ranges of checked edits in the displayed label.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<(usize, usize)>,
    pub line: usize,
    pub text: String,
    pub kind: FlowKind,
    /// The lexical parent on this side of the edit, independent of flow edges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enclosing: Option<Enclosing>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enclosing {
    /// Index in the overlay node array.
    pub parent: usize,
    pub part: Part,
}

/// Which part of the parent statement contains the operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Then,
    Else,
    Body,
    Arm,
    Guard,
    Condition,
    Value,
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

/// Files in either tree and the syntax of methods outside the checked edits.
/// No node ids, edges, or layout are assigned until a reader opens a method.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFlow {
    pub files: std::collections::BTreeMap<String, Status>,
    pub context: Vec<MethodSource>,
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
        self.files.is_empty() && self.items.is_empty() && self.context.is_empty() && self.statement_files.is_empty() && self.moved_files.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSource {
    pub old: MethodSite,
    pub new: MethodSite,
    /// Moves and comment edits can leave the flow unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statements: Vec<usize>,
    pub body: Vec<Expression>,
}

/// A compact outline of the syntax of a method for the offline viewer. Expressions
/// retain source order, including operands evaluated before their parent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expression {
    /// Each chain follows receivers in source order. Independent calls have separate chains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<Vec<CallStage>>,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_line: Option<usize>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Self>,
    #[serde(flatten)]
    pub form: Syntax,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Syntax {
    Statement,
    Return,
    Break {
        name: Option<String>,
    },
    Continue {
        name: Option<String>,
    },
    Try,
    Throw,
    /// `a ?? b`: the inputs are of the left side.
    Default {
        right: Vec<Expression>,
    },
    /// A `try` statement with its handlers. `last` is the `finally`: a point whose body runs on
    /// each path out of the statement.
    Attempt {
        body: Vec<Expression>,
        handlers: Vec<Expression>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        other: Vec<Expression>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last: Option<Box<Expression>>,
    },
    Handler {
        all: bool,
        body: Vec<Expression>,
    },
    Block {
        name: Option<String>,
        catches: bool,
        body: Vec<Expression>,
    },
    If {
        condition: Box<Expression>,
        yes: Vec<Expression>,
        no: Vec<Expression>,
    },
    LetElse {
        failure: Vec<Expression>,
    },
    Match {
        arms: Vec<Expression>,
        /// How the arms follow each other. Rust arms hold each value, so they have none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        misses: Option<Misses>,
    },
    Arm {
        wildcard: bool,
        guard: Vec<Expression>,
        body: Vec<Expression>,
    },
    Loop {
        name: Option<String>,
        keyword: String,
        condition: Vec<Expression>,
        body: Vec<Expression>,
        /// The `else` of a loop: it runs when the loop ends with no `break`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        other: Vec<Expression>,
    },
    Logical {
        and: bool,
        left: Box<Expression>,
        right: Vec<Expression>,
    },
}

/// What a value does that no arm fits, and where the end of an arm leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Misses {
    /// A value with no arm goes on after the `match` (Python).
    GoOn,
    /// The same, and an arm with no `break` runs into the next one (a `switch` of JavaScript).
    FallThrough,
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

/// A named call in a function, including calls inside local callbacks.
/// The byte offset is relative to the function source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSite {
    pub name: String,
    pub offset: usize,
    pub line: usize,
    /// An explicit path, "Self" for self, or "." for an unknown receiver.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub qualifier: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionSource {
    pub first: usize,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<CallSite>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trait_path: Option<String>,
    /// The classes and the interfaces that a class of Python or JavaScript names as its bases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<(String, String)>,
}
