//! The category of a fact and its compare result.

use serde::{Deserialize, Serialize};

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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_names_of_a_category_read_as_semantics() {
        // A stored record can have the old names.
        for name in ["value", "logic", "control_flow", "semantics"] {
            assert_eq!(
                serde_json::from_str::<Category>(&format!("\"{name}\"")).unwrap(),
                Category::Semantics,
                "{name}"
            );
        }
        assert_eq!(serde_json::to_string(&Category::Semantics).unwrap(), "\"semantics\"");
    }
}
