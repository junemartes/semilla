//! The rename map of the items of a step, and the helpers of the item lists of two trees.

use std::collections::{BTreeMap, BTreeSet};

use crate::load::{ItemKind, Workspace};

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

/// The files that the loader parses on one side only because of a parse error (design 37.5):
/// each file with a parse error, and each file that a side with a parse error has and does not
/// parse (a module of a file that does not parse).
pub fn unparsed_files(before: &Workspace, after: &Workspace) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = before.parse_errors.keys().chain(after.parse_errors.keys()).cloned().collect();
    for (side, other) in [(before, after), (after, before)] {
        if !side.parse_errors.is_empty() {
            out.extend(
                other
                    .parsed_files
                    .iter()
                    .filter(|file| side.rust_files.contains_key(*file) && !side.parsed_files.contains(*file))
                    .cloned(),
            );
        }
    }
    out
}

/// True if the item is a member of a trait definition (`shop::Price::label` of
/// `trait Price`). A method of an inherent impl of a type has the same path form.
pub fn in_trait(workspace: &Workspace, path: &str) -> bool {
    path.rsplit_once("::")
        .and_then(|(owner, _)| workspace.items.get(owner))
        .is_some_and(|owner| owner.kind == ItemKind::Trait)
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

/// The longest common subsequence of two lists, as index pairs.
pub fn lcs<T>(a: &[T], b: &[T], equal: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    let (len_a, len_b) = (a.len(), b.len());
    let mut table = vec![vec![0usize; len_b + 1]; len_a + 1];
    for i in (0..len_a).rev() {
        for j in (0..len_b).rev() {
            table[i][j] = if equal(&a[i], &b[j]) {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < len_a && j < len_b {
        if equal(&a[i], &b[j]) {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}
