//! The rename map of the items of a step, and the helpers of the item lists of two trees.

use std::collections::BTreeMap;

use crate::load::ItemKind;

/// True for a doc line (`///`, `//!`, or a `#[doc]` attribute). A plain `//` comment is not one.
#[must_use]
pub fn is_doc_line(line: &str) -> bool {
    line.starts_with("///") || line.starts_with("//!") || is_doc_attribute(line)
}

/// True for a doc attribute in its token form (`#[doc = …]`, `#![doc = …]`): a doc text that the
/// parser does not give as a doc comment.
fn is_doc_attribute(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    compact.starts_with("#[doc=") || compact.starts_with("#![doc=")
}

/// The rename map of a step: the old path of each item to its new path. The pairs of the tree
/// intent file of the step fill it. It applies to the "before" side.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Renames {
    /// Item paths: before to after.
    pub items: BTreeMap<String, String>,
}

/// The name of an item kind, as in the JSON form.
#[must_use]
pub fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Fn => "fn",
        ItemKind::Struct => "struct",
        ItemKind::Enum => "enum",
        ItemKind::Trait => "trait",
        ItemKind::Impl => "impl",
        ItemKind::Const => "const",
        ItemKind::Static => "static",
        ItemKind::Type => "type",
        ItemKind::Use => "use",
        ItemKind::Mod => "mod",
        ItemKind::Macro => "macro",
        ItemKind::Field => "field",
        ItemKind::Variant => "variant",
        ItemKind::Other => "other",
    }
}
