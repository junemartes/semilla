//! The rule table: every claim operation, as data.
//!
//! The verifier, the subgroup suggestions, the agent tool schema, and the docs all use this table.

use serde::{Deserialize, Serialize};

use crate::claim::Role;

/// The category of a fact (design 35). It says what kind of change the text shows. It never
/// says if the change has an effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// A new name of an item, a member, a local, or a parameter, with the forced edits.
    Rename,
    /// An item or a file in a different module.
    Move,
    /// The visibility of an item or a member.
    Visibility,
    /// A signature, generics, bounds, a member type, the set or the order of members, a qualifier.
    Declaration,
    /// A new item, member, `impl`, or test.
    Added,
    /// A removed item, member, `impl`, or test.
    Removed,
    /// A change of the code in a body: a literal, the value of a constant, a statement, an
    /// operand, a call, a condition, a branch, a loop, or an exit (design 42). The old names
    /// `value`, `logic`, and `control flow` of a stored record read as this category.
    #[serde(alias = "value", alias = "logic", alias = "control_flow")]
    Semantics,
    /// An attribute.
    Attribute,
    /// A doc comment or a comment.
    Docs,
    /// Changed lines with equal tokens (design 55.5): white space, line breaks, line endings,
    /// a comma with no meaning, or the same items in a new order.
    Layout,
    /// A `use` line, a `mod` line, an `extern crate` line.
    Import,
    /// A macro definition or a macro call.
    Macro,
    /// A key of a manifest or of a cargo or rustup configuration.
    Manifest,
    /// A file that is not Rust code.
    File,
    /// A change of build code.
    BuildCode,
    /// The compiled code of a body changes, and its text does not.
    Indirect,
    /// Changed source text with no other fact.
    #[default]
    Text,
}

impl Category {
    /// Each category, in the order of the summary table.
    pub const ALL: &'static [Category] = &[
        Category::Rename,
        Category::Move,
        Category::Visibility,
        Category::Declaration,
        Category::Added,
        Category::Removed,
        Category::Semantics,
        Category::Attribute,
        Category::Docs,
        Category::Layout,
        Category::Import,
        Category::Macro,
        Category::Manifest,
        Category::File,
        Category::BuildCode,
        Category::Indirect,
        Category::Text,
    ];

    /// The text of the category in each output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Category::Rename => "rename",
            Category::Move => "move",
            Category::Visibility => "visibility",
            Category::Declaration => "declaration",
            Category::Added => "added",
            Category::Removed => "removed",
            Category::Semantics => "semantics",
            Category::Attribute => "attribute",
            Category::Docs => "docs",
            Category::Layout => "layout",
            Category::Import => "import",
            Category::Macro => "macro",
            Category::Manifest => "manifest",
            Category::File => "file",
            Category::BuildCode => "build code",
            Category::Indirect => "indirect",
            Category::Text => "text",
        }
    }

    /// The category with this text, or `None`. The old names `value`, `logic`, and
    /// `control flow` (before design 42) give `semantics`: a saved search can have them.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Category> {
        match name {
            "value" | "logic" | "control flow" => Some(Category::Semantics),
            _ => Category::ALL.iter().copied().find(|category| category.name() == name),
        }
    }

    /// True if the text of the change gives no cause for different compiled code. Such a fact
    /// with the result `code different` gets the mismatch mark (design 35.2).
    #[must_use]
    pub fn expects_equal(self) -> bool {
        matches!(
            self,
            Category::Rename | Category::Move | Category::Visibility | Category::Import | Category::Docs | Category::Layout | Category::Attribute
        )
    }

    /// The table of design 54.2, column 1: true if an edit with this category can change the
    /// behavior of existing code. A `change` fact of the agent holds for an item with such an
    /// edit. `added` and `removed` are not in the column: the code is new, or it is gone.
    #[must_use]
    pub fn can_change_behavior(self) -> bool {
        match self {
            Category::Semantics
            | Category::Macro
            | Category::Text
            | Category::Declaration
            | Category::Attribute
            | Category::Manifest
            | Category::File
            | Category::BuildCode
            | Category::Indirect => true,
            Category::Rename
            | Category::Move
            | Category::Visibility
            | Category::Import
            | Category::Docs
            | Category::Layout
            | Category::Added
            | Category::Removed => false,
        }
    }

    /// The table of design 58.2: true if a fact with this category makes its item a changed
    /// item, so the output shows the comments of the item. A `rename` fact makes only the
    /// item that declares the name a changed item. The fact of a new item and of a removed
    /// item is the full item. A fact of the other categories with `false` has no edit in the
    /// body or the declaration of an item.
    #[must_use]
    pub fn changes_item(self) -> bool {
        match self {
            Category::Semantics
            | Category::Macro
            | Category::Text
            | Category::Declaration
            | Category::Attribute
            | Category::Visibility
            | Category::Import
            | Category::Rename => true,
            Category::Docs
            | Category::Layout
            | Category::Added
            | Category::Removed
            | Category::Move
            | Category::Manifest
            | Category::File
            | Category::BuildCode
            | Category::Indirect => false,
        }
    }

    /// The table of design 54.2, column 2: true if an edit with this category is in the gap
    /// list when the agent states no fact for it. The agent writes no fact for a declaration,
    /// an attribute, or a build input (design 48.2): Semilla shows them alone.
    #[must_use]
    pub fn agent_states(self) -> bool {
        matches!(self, Category::Semantics | Category::Macro | Category::Text)
    }

    /// The role of the subgroup of a fact with this category (design 35.7).
    #[must_use]
    pub fn role(self) -> Role {
        match self {
            Category::Rename | Category::Move | Category::Import | Category::Visibility => Role::Mechanical,
            Category::Declaration => Role::Interface,
            Category::Docs | Category::Layout => Role::Docs,
            Category::Manifest | Category::File | Category::BuildCode | Category::Attribute => Role::Config,
            Category::Indirect => Role::Propagation,
            Category::Added | Category::Removed | Category::Semantics | Category::Macro | Category::Text => Role::Core,
        }
    }

    /// The weight of the category in a merge of many facts on one tree node: the node shows
    /// the category with the highest weight.
    #[must_use]
    pub fn weight(self) -> u8 {
        match self {
            Category::Docs | Category::Layout => 0,
            Category::Rename | Category::Move | Category::Import | Category::Visibility => 1,
            Category::Attribute | Category::Manifest | Category::File | Category::Text => 2,
            Category::Declaration | Category::Added | Category::Removed | Category::Macro => 3,
            Category::Indirect => 5,
            // Design 42: the highest weight of `value`, `logic`, and `control flow`.
            Category::Semantics => 6,
            Category::BuildCode => 7,
        }
    }
}

/// The compare result of a fact (design 35). It is an observation. It is not a verdict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    /// Each body in the scope of the fact has the same compiled code before and after, in
    /// each checked configuration.
    CodeEqual,
    /// One body or more has different compiled code, or is new, or no longer exists.
    CodeDifferent,
    /// Semilla made no compare. The note of the fact gives the cause.
    NoCompare,
    /// The fact has no compiled code: a doc comment, a manifest key, a file that no body reads.
    NoCode,
    /// No compare yet: the command had `--fast`, and phase 2 did not run.
    #[default]
    Pending,
    /// No compare: the step uses build code that the change set changes, and the command had
    /// `--no-build-code` (design 28).
    NotChecked,
    /// The step has no compiled check (design 50): the fact comes from the syntax tree only. No
    /// output shows a compare result for it, and the JSON form of the fact has no `compare`
    /// field.
    Off,
}

impl Compare {
    /// The value of a fact with no `compare` field (design 50).
    #[must_use]
    pub fn off() -> Compare {
        Compare::Off
    }

    /// True for a fact of a step with no compiled check.
    #[must_use]
    pub fn is_off(&self) -> bool {
        *self == Compare::Off
    }

    /// Each compare result, in the order of the result line. [`Compare::Off`] is not a compare
    /// result.
    pub const ALL: &'static [Compare] = &[
        Compare::CodeDifferent,
        Compare::CodeEqual,
        Compare::NoCompare,
        Compare::Pending,
        Compare::NotChecked,
        Compare::NoCode,
    ];

    /// The text of the compare result in each output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Compare::CodeEqual => "code equal",
            Compare::CodeDifferent => "code different",
            Compare::NoCompare => "no compare",
            Compare::NoCode => "no code",
            Compare::Pending => "pending",
            Compare::NotChecked => "not checked",
            Compare::Off => "",
        }
    }

    /// The compare result with this text, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Compare> {
        Compare::ALL.iter().copied().find(|compare| compare.name() == name)
    }

    /// The place of the compare result in a group of the review report (design 35.7).
    #[must_use]
    pub fn order(self) -> u8 {
        match self {
            Compare::CodeDifferent => 0,
            Compare::NoCompare => 1,
            Compare::Pending => 2,
            Compare::NotChecked => 3,
            Compare::CodeEqual => 4,
            Compare::NoCode => 5,
            // Each fact of a step with no compiled check has the same place.
            Compare::Off => 2,
        }
    }
}

/// The level of the tree that an operation changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpLevel {
    Item,
    Statement,
    Expression,
    File,
}

/// The type of an operation (design section 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    /// `move`, `rename`, `add`, `remove`.
    Identity,
    /// Changes the attributes of one node.
    OwnContent,
    /// Moves a subtree to another parent (`extract-function`).
    AcrossNodes,
    /// A free edit at the expression level. It masks its subtree.
    Free,
    /// A fact about the code after the step (for example `no-panic`). It changes no code, and it
    /// has no category.
    Property,
}

/// One row of the rule table.
#[derive(Clone, Debug, Serialize)]
pub struct OpInfo {
    pub name: &'static str,
    pub level: OpLevel,
    pub kind: OpKind,
    /// The category of the change. `None`: the op is a property.
    pub category: Option<Category>,
    /// The role for the subgroup suggestion.
    pub role: Role,
    /// The argument names that the claim must have, in addition to `at`.
    pub args: &'static [&'static str],
    pub summary: &'static str,
}

macro_rules! ops {
    ($( $name:literal, $level:ident, $kind:ident, $category:expr, $role:ident, [$($arg:literal),*], $summary:literal; )*) => {
        /// All operations.
        pub const OPS: &[OpInfo] = &[
            $( OpInfo {
                name: $name,
                level: OpLevel::$level,
                kind: OpKind::$kind,
                category: $category,
                role: Role::$role,
                args: &[$($arg),*],
                summary: $summary,
            }, )*
        ];
    };
}

const R: Option<Category> = Some(Category::Rename);
const M: Option<Category> = Some(Category::Move);
const A: Option<Category> = Some(Category::Added);
const X: Option<Category> = Some(Category::Removed);
const D: Option<Category> = Some(Category::Declaration);
// Design 42: each change of the code in a body is `semantics`.
const S: Option<Category> = Some(Category::Semantics);
const O: Option<Category> = Some(Category::Docs);
const MC: Option<Category> = Some(Category::Macro);

ops! {
    // ----- items -----
    "rename",                 Item,       Identity,    R, Mechanical,  ["to"],            "Rename an item. All references follow the rename. Semilla derives it: it is not a claim of the agent.";
    "move-item",              Item,       Identity,    M, Mechanical,  ["to"],            "Move an item to another module or crate. Semilla derives it: it is not a claim of the agent.";
    "add-item",               Item,       Identity,    A, Core, [],                "Add a new item (fn, struct, enum, impl, const).";
    "remove-item",            Item,       Identity,    X, Core, [],                "Remove an item.";
    "change-signature",       Item,       OwnContent,  D, Interface,   [],                "Change an item signature that no fact covers: a const or static value, a `macro_rules!` body.";
    "edit-doc",               Item,       OwnContent,  O, Docs,        [],                "Change doc comments.";
    "extract-function",       Item,       AcrossNodes, M, Mechanical,  ["new"],           "Move statements or an expression into a new function.";
    "inline-function",        Item,       AcrossNodes, M, Mechanical,  [],                "Replace a call with the body of the function.";
    "rewrite-item",           Item,       Free,        S, Core, ["note"],          "Rewrite an item as a whole (optional `new`: its new path). Always in the spotlight.";
    // ----- files -----
    // ----- statements: add -----
    "add-let",                Statement,  OwnContent,  S, Core,        [],                "Add a let statement.";
    "add-expression-statement", Statement, OwnContent, S, Core,        [],                "Add an expression statement (a call, an assignment).";
    "add-if",                 Statement,  OwnContent,  S, Core,        [],                "Add an if statement.";
    "add-match",              Statement,  OwnContent,  S, Core,        [],                "Add a match statement.";
    "add-loop",               Statement,  OwnContent,  S, Core,        [],                "Add a loop (for, while, loop).";
    "add-return",             Statement,  OwnContent,  S, Core,        [],                "Add a return statement.";
    "add-early-exit",         Statement,  OwnContent,  S, Core,        [],                "Add `if cond { return/break/continue }`.";
    "add-break",              Statement,  OwnContent,  S, Core,        [],                "Add a break statement.";
    "add-continue",           Statement,  OwnContent,  S, Core,        [],                "Add a continue statement.";
    "add-macro-statement",    Statement,  OwnContent,  S, Core,        [],                "Add a macro call statement.";
    // ----- statements: structure -----
    "delete-statement",       Statement,  OwnContent,  S, Core, [],                "Delete a statement.";
    "move-statement",         Statement,  OwnContent,  S, Core, ["to"],            "Move a statement in its block or to another block.";
    "wrap-statements",        Statement,  OwnContent,  S, Core,        ["count", "with"], "Put statements inside a new if, loop, block, or unsafe block.";
    "unwrap-statements",      Statement,  OwnContent,  S, Core,        [],                "Remove a construct and keep its body.";
    "extract-variable",       Statement,  OwnContent,  M, Mechanical,  ["name"],          "Move an expression into a new let.";
    "inline-variable",        Statement,  OwnContent,  M, Mechanical,  [],                "Replace a variable with its value.";
    "rename-local",           Statement,  Identity,    R, Mechanical,  ["to"],            "Rename a local variable, or a parameter (optional `from`: the old name; the anchor is then the function).";
    "change-mutability",      Statement,  OwnContent,  S, Mechanical,  [],                "Add or remove `mut`.";
    "change-type-annotation", Statement,  OwnContent,  S, Mechanical,  [],                "Add, remove, or change a type annotation on a let.";
    "add-else",               Statement,  OwnContent,  S, Core,        [],                "Add an else branch.";
    "add-else-if",            Statement,  OwnContent,  S, Core,        [],                "Add an else-if branch.";
    "remove-else",            Statement,  OwnContent,  S, Core,        [],                "Remove an else branch.";
    "remove-if",              Statement,  OwnContent,  S, Core,        ["keep"],          "Remove an if and keep one branch.";
    "invert-if",              Statement,  OwnContent,  S, Mechanical,  [],                "Negate the condition and swap the branches.";
    "swap-branches",          Statement,  OwnContent,  S, Core, [],                "Swap the branches of an if.";
    "add-arm",                Statement,  OwnContent,  S, Core,        [],                "Add a match arm.";
    "remove-arm",             Statement,  OwnContent,  S, Core,        [],                "Remove a match arm.";
    "move-arm",               Statement,  OwnContent,  S, Core, [],                "Move a match arm.";
    "change-loop-kind",       Statement,  OwnContent,  S, Core,        [],                "Change a loop between for, while, and loop.";
    "if-to-match",            Statement,  OwnContent,  S, Mechanical,  [],                "Convert an if into a match.";
    "match-to-if",            Statement,  OwnContent,  S, Mechanical,  [],                "Convert a match into an if.";
    "guard-clause",           Statement,  OwnContent,  S, Mechanical,  [],                "Replace an if/else with an early exit.";
    "reorder-statements",     Statement,  OwnContent,  S, Mechanical,  [],                "Reorder independent statements.";
    "question-mark",          Statement,  OwnContent,  S, Mechanical,  [],                "Replace a manual match on Option or Result with `?`.";
    // ----- expressions -----
    "change-literal",         Expression, OwnContent,  S, Core,        [],                "Change a literal.";
    "change-path",            Expression, OwnContent,  S, Core,        [],                "Change a path: another variable, const, or function.";
    "change-operator",        Expression, OwnContent,  S, Core, [],                "Change a binary or unary operator.";
    "change-condition",       Expression, OwnContent,  S, Core, [],                "Change a condition. The engine computes the effect.";
    "negate",                 Expression, OwnContent,  S, Core, [],                "Negate an expression.";
    "swap-operands",          Expression, OwnContent,  S, Core, [],                "Swap the operands of a binary operator.";
    "wrap-expression",        Expression, OwnContent,  S, Core,        ["with"],          "Wrap an expression: Ok(x), Some(x), &x, x.clone(), x as T, x?.";
    "unwrap-expression",      Expression, OwnContent,  S, Core,        [],                "Remove a wrapper from an expression.";
    "add-argument",           Expression, OwnContent,  S, Propagation, [],                "Add an argument to a call.";
    "remove-argument",        Expression, OwnContent,  S, Propagation, [],                "Remove an argument from a call.";
    "chain-method",           Expression, OwnContent,  S, Core,        ["method"],        "Add a method call to the end of an expression.";
    "add-clone",              Expression, OwnContent,  S, Core,        [],                "Add `.clone()` (a borrow checker fix).";
    "rewrite-pattern",        Expression, OwnContent,  S, Propagation, ["from", "to"],    "Apply one rewrite rule at many sites.";
    "replace-expression",     Expression, Free,        S, Core, [],                "Replace a block-free expression (free edit).";
    "replace-pattern",        Expression, Free,        S, Core, [],                "Replace a pattern (free edit).";
    "add-alternative",        Expression, OwnContent,  S, Core, [],                "Add alternatives to an or-pattern (`a | b` becomes `a | b | c`).";
    "remove-alternative",     Expression, OwnContent,  S, Core, [],                "Remove alternatives from an or-pattern.";
    "replace-type",           Expression, Free,        S, Core, [],                "Replace a type (free edit).";
    "replace-macro-input",    Expression, Free,        MC, Core, [],                "Replace the input of one macro call (free edit, always in the spotlight).";
    // ----- properties of the code after the step -----
    "no-panic",               Item,       Property,    None, Core,     [],                "The local code that can run from the function has no explicit panic site.";
    "no-unsafe",              Item,       Property,    None, Core,     [],                "The local code that can run from the function has no unsafe code.";
    "no-io",                  Item,       Property,    None, Core,     [],                "The local code that can run from the function calls no I/O function (`core` and `alloc`: no I/O; `std`: an allow list of modules).";
    "calls-only",             Item,       Property,    None, Core,     ["calls"],         "Each call to another crate from the local code that can run is under a path in `calls` (full path segments). Calls to `core` and `alloc` are always allowed.";
    "tested-by",              Item,       Property,    None, Core,     ["test"],          "The test `test` calls the function on each path to its normal return (directly or through local calls). A reachable call that is not on each path gives `partial`.";
}

/// Finds an operation by name.
#[must_use]
pub fn op(name: &str) -> Option<&'static OpInfo> {
    OPS.iter().find(|info| info.name == name)
}

/// The optional arguments of an op, in addition to its required arguments. Each argument has a
/// check in the verifier; a claim with another argument name is malformed.
#[must_use]
pub fn optional_args(name: &str) -> Vec<&'static str> {
    let mut args = Vec::new();
    args.extend(match name {
        "extract-function" => &["count"][..],
        "inline-function" => &["count", "removes"][..],
        "add-if" | "add-early-exit" => &["cond"][..],
        "rewrite-pattern" => &["sites"][..],
        "rewrite-item" => &["new"][..],
        "rename-local" => &["from"][..],
        "extract-variable"
        | "inline-variable"
        | "change-mutability"
        | "change-type-annotation"
        | "invert-if"
        | "swap-branches"
        | "if-to-match"
        | "match-to-if"
        | "guard-clause"
        | "reorder-statements"
        | "question-mark" => &["count"][..],
        _ => &[][..],
    });
    args
}

/// The ops that facts replace (design 22.7). The diff determines these changes, so Semilla
/// derives them as facts, and the agent writes no claim.
pub const RETIRED: &[&str] = &[
    "change-visibility",
    "add-struct-field",
    "add-enum-variant",
    "change-attribute",
    "add-trait-impl",
    "edit-config",
    "bump-dependency",
];

/// The error for a retired op, or `None` for an op that is not retired.
/// The message for a retired argument, or `None`. `affects` is retired: Semilla derives the
/// affected bodies (design 8.16).
#[must_use]
pub fn retired_arg(name: &str) -> Option<String> {
    (name == "affects").then(|| "the argument `affects` is retired: Semilla derives the affected bodies; remove the argument".to_string())
}

#[must_use]
pub fn retired(name: &str) -> Option<String> {
    RETIRED.contains(&name).then(|| {
        format!("the op `{name}` is retired: Semilla derives the fact from the diff (the output of `semilla step` shows it); remove the claim")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = OPS.iter().map(|info| info.name).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn free_ops_are_expression_level() {
        // `rewrite-item` is the one free op at the item level: it is always in the spotlight.
        for info in OPS.iter().filter(|info| info.kind == OpKind::Free && info.name != "rewrite-item") {
            assert_eq!(info.level, OpLevel::Expression, "{} is free above the expression level", info.name);
        }
    }

    #[test]
    fn retired_ops_give_a_clear_error() {
        for name in [
            "change-visibility",
            "add-struct-field",
            "add-enum-variant",
            "change-attribute",
            "add-trait-impl",
        ] {
            assert!(op(name).is_none(), "{name} is retired");
            assert!(
                retired(name).is_some_and(|message| message.contains("Semilla derives the fact")),
                "{name}"
            );
        }
        assert!(
            op("change-signature").is_some(),
            "change-signature stays for the edits that no fact covers"
        );
        assert!(retired("add-if").is_none());
    }

    #[test]
    fn doc_changes_have_their_own_subgroup() {
        assert_eq!(op("edit-doc").unwrap().role, Role::Docs);
        assert_eq!(Category::Docs.role(), Role::Docs);
        for category in [Category::Rename, Category::Move, Category::Import, Category::Visibility] {
            assert_eq!(category.role(), Role::Mechanical, "{}", category.name());
        }
    }

    #[test]
    fn the_category_list_is_closed_and_each_name_is_unique() {
        assert!(Category::ALL.len() <= 20);
        let mut names: Vec<_> = Category::ALL.iter().map(|category| category.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Category::ALL.len());
        assert_eq!(Category::from_name("semantics"), Some(Category::Semantics));
        assert_eq!(Compare::from_name("code equal"), Some(Compare::CodeEqual));
        assert_eq!(serde_json::to_string(&Compare::NoCompare).unwrap(), "\"no_compare\"");
        assert_eq!(serde_json::to_string(&Category::BuildCode).unwrap(), "\"build_code\"");
    }

    #[test]
    fn the_old_names_of_8c_read_as_semantics() {
        // Design 42: a stored record and a saved search can have the old names.
        for name in ["value", "logic", "control flow", "semantics"] {
            assert_eq!(Category::from_name(name), Some(Category::Semantics), "{name}");
        }
        for name in ["value", "logic", "control_flow", "semantics"] {
            assert_eq!(
                serde_json::from_str::<Category>(&format!("\"{name}\"")).unwrap(),
                Category::Semantics,
                "{name}"
            );
        }
        assert_eq!(serde_json::to_string(&Category::Semantics).unwrap(), "\"semantics\"");
        assert_eq!(Category::Semantics.name(), "semantics");
        assert!(
            !Category::ALL
                .iter()
                .any(|category| ["value", "logic", "control flow"].contains(&category.name()))
        );
        // No mismatch mark, the role `Core`, and the highest weight of the three old names.
        assert!(!Category::Semantics.expects_equal());
        assert_eq!(Category::Semantics.role(), Role::Core);
        assert_eq!(Category::Semantics.weight(), 6);
        assert!(Category::Semantics.weight() > Category::Indirect.weight() && Category::Semantics.weight() < Category::BuildCode.weight());
        // Each op that is not a property has a fixed category.
        for info in OPS {
            assert_eq!(info.category.is_none(), info.kind == OpKind::Property, "{}", info.name);
        }
    }

    #[test]
    fn lookup() {
        assert_eq!(op("add-if").unwrap().category, Some(Category::Semantics));
        assert!(op("edit-fn-body").is_none(), "edit-fn-body must not exist");
    }
}
