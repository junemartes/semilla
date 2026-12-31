//! The rename map of the items of a step, and the helpers of the item lists of two trees.

use std::collections::BTreeMap;

use crate::load::ItemKind;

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
