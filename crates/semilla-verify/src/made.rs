//! The items that a macro call makes (batch 6b, part 2; design 34.2).
//!
//! The syntax tree does not expand a macro call, so the text of a call does not show the items
//! that it makes. The compiler gives each item of the expanded code with the place of the
//! outermost macro call. An item belongs to a call if its place is in the source range of the
//! call. The report then uses the rules of an item with no macro: the fact text lists the items,
//! the public API list has the reachable items, and the spotlight has an attribute that can
//! change the behavior, `unsafe` code, and an impl that the compiler calls with no call in the
//! text.

use std::collections::BTreeMap;

/// One item of the expanded code, from the compiler.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MadeItem {
    /// The file of the place, relative to the workspace root.
    pub file: String,
    /// The line (from 1) and the column (from 0, in characters) of the place: the start of the
    /// outermost macro call, or the start of the item for an item with no macro.
    pub line: usize,
    pub col: usize,
    /// The module path of the item in the crate (empty for the crate root).
    pub module: String,
    /// The source text of the item after the expansion.
    pub text: String,
    /// True if the item is a `#[test]` function.
    pub test: bool,
    /// True if a different crate can reach the item, by the compiler.
    pub public: bool,
    /// For an associated item that a macro call in an impl or a trait makes: the self type or
    /// the trait (batch 10c, R63.4-2). The label of the item has it: `pub fn Cart::total`.
    pub owner: String,
}

/// The expanded code of one tree, in each checked configuration.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub items: Vec<MadeItem>,
    /// The name of a body from a macro → the file, the line, and the column of the outermost
    /// macro call.
    pub sites: BTreeMap<String, (String, usize, usize)>,
}
