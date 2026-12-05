//! The edits of a step and the rename map of its items: the data types of the reports.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, View};
use serde::Serialize;

use crate::load::{ItemKind, Workspace};
use crate::tree::Pos;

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

/// The kind of an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditKind {
    ItemAdded,
    ItemRemoved,
    Visibility,
    Signature,
    Docs,
    /// A plain `//` or `/* */` comment changed. A comment is not a doc.
    Comment,
    Attrs,
    Members,
    /// A statement exists only after.
    Inserted,
    /// A statement exists only before.
    Deleted,
    /// The same statement at another place.
    Moved,
    /// The node itself changed (an operator, an annotation); its children are the same.
    Modified,
    /// The node changed to a different node.
    Replaced,
    FileAdded,
    FileRemoved,
    FileChanged,
}

/// One difference between the two workspaces.
#[derive(Clone, Debug, Serialize)]
pub struct Edit {
    pub kind: EditKind,
    pub view: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Anchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Anchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_before: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_after: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attr_before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attr_after: Option<String>,
    /// The source text of the old and the new node, for views (the token text is for compares).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_after: Option<String>,
    /// True if the old or the new subtree contains statements.
    pub block_like: bool,
    /// The file and the line, for views and hints.
    pub file: Option<String>,
    pub line: usize,
    /// What changed in a file edit, for example `binary file changed` or `mode 100644 → 100755`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The refactoring of a statement edit (design 41): a move, or a part of an extracted or an
    /// inlined variable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refactor: Option<Refactor>,
    /// [R123-13] The doc tests of a doc edit by the record of rustdoc: `None` for each other
    /// edit and for a change of the doc text only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_tests: Option<crate::doc::DocTests>,
}

/// [R93.1-1] The read form of an [`Edit`] (the stored form of a step result, design 93.1): the
/// node kinds are texts, and the read keeps each text one time.
#[derive(serde::Deserialize)]
struct EditRead {
    kind: EditKind,
    view: View,
    before: Option<Anchor>,
    after: Option<Anchor>,
    node_before: Option<String>,
    node_after: Option<String>,
    text_before: Option<String>,
    text_after: Option<String>,
    attr_before: Option<String>,
    attr_after: Option<String>,
    source_before: Option<String>,
    source_after: Option<String>,
    block_like: bool,
    file: Option<String>,
    line: usize,
    note: Option<String>,
    refactor: Option<Refactor>,
    #[serde(default)]
    doc_tests: Option<crate::doc::DocTests>,
}

impl<'de> serde::Deserialize<'de> for Edit {
    fn deserialize<D: serde::Deserializer<'de>>(reader: D) -> Result<Edit, D::Error> {
        <EditRead as serde::Deserialize>::deserialize(reader).map(Edit::from)
    }
}

impl From<EditRead> for Edit {
    fn from(read: EditRead) -> Edit {
        let kind = |text: Option<String>| text.map(|text| semilla_core::stored::static_text(&text));
        Edit {
            kind: read.kind,
            view: read.view,
            before: read.before,
            after: read.after,
            node_before: kind(read.node_before),
            node_after: kind(read.node_after),
            text_before: read.text_before,
            text_after: read.text_after,
            attr_before: read.attr_before,
            attr_after: read.attr_after,
            source_before: read.source_before,
            source_after: read.source_after,
            block_like: read.block_like,
            file: read.file,
            line: read.line,
            note: read.note,
            refactor: read.refactor,
            doc_tests: read.doc_tests,
        }
    }
}

/// The refactoring of an edit (design 41).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refactor {
    /// A moved statement. `jumped`: the places of the statements that the move passes over, on
    /// the old side and on the new side (design 41.7).
    Moved {
        #[serde(default, skip_serializing_if = "semilla_core::stored::output_only")]
        jumped: [Vec<(Pos, Pos)>; 2],
    },
    /// A part of an extracted variable: its new `let`, or a use. `expr` is the display text of
    /// the expression. `region`: for the `let`, the places of the statements from the `let` to
    /// the end of its block, and from the partner of its next statement on the other side.
    Extract {
        var: String,
        expr: String,
        #[serde(default, skip_serializing_if = "semilla_core::stored::output_only")]
        region: [Vec<(Pos, Pos)>; 2],
    },
    /// A part of an inlined variable: its removed `let`, or a use.
    Inline {
        var: String,
        expr: String,
        #[serde(default, skip_serializing_if = "semilla_core::stored::output_only")]
        region: [Vec<(Pos, Pos)>; 2],
    },
    /// A match arm that the step adds, removes, moves, or changes in its parts (R72.1-1, part
    /// d). `region`: the place of the whole arm on each side; on the side with no arm, the
    /// point where the arm comes in or goes out (a place of no length). `passed`: the arms that
    /// a move passes over.
    Arm {
        #[serde(default, skip_serializing_if = "semilla_core::stored::output_only")]
        region: [Vec<(Pos, Pos)>; 2],
        #[serde(default, skip_serializing_if = "semilla_core::stored::output_only")]
        passed: [Vec<(Pos, Pos)>; 2],
    },
}

/// A statement pair of the mapper that is a move, or that is the same only after replacements
/// (design 41.8). The MIR check of the map uses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementMap {
    pub before: Anchor,
    pub after: Anchor,
    pub moved: bool,
}

/// The extra output of the statement mapper.
#[derive(Clone, Debug, Default)]
pub struct BodyMaps {
    pub maps: Vec<StatementMap>,
    /// The bodies above the limit of the mapper: they keep the alignment of batch 8b.
    pub over_limit: Vec<String>,
    /// The statement pairs of round 3 and of the composite step, and the pairs of the gap
    /// rules of 8b in a mapped body (design 41.8).
    pub round3: usize,
    pub composites: usize,
    pub gap_pairs: usize,
    /// The node pairs of the tree compare of each body, by the path of the old item (design 59,
    /// B-d). The cover check reads them for a changed line with no fact.
    pub pairs: BTreeMap<String, Vec<NodePair>>,
}

/// One node pair of the tree compare (design 59, B-d): the places of the two nodes, and the
/// state of their tokens.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NodePair {
    /// The first place and the place after the end, on the old side and on the new side.
    pub ranges: [(Pos, Pos); 2],
    /// The kinds of the two nodes.
    #[serde(deserialize_with = "semilla_core::stored::read_static_pair")]
    pub kinds: [&'static str; 2],
    /// True if the two nodes have equal tokens.
    pub equal: bool,
    /// True if the own tokens of the two nodes (the tokens that are in no child) are equal, in
    /// order (design 52.1). A token with no meaning (design 52.2) is not in the own tokens.
    pub own_equal: bool,
    /// True for a pair only for the control flow graph (design 60, R60.3-10): the pair of an
    /// arm of two `match` nodes that the compare replaces. The positions of the facts do not
    /// read it.
    pub graph_only: bool,
}

impl Edit {
    /// The anchor of the edit on the "after" side, else on the "before" side.
    #[must_use]
    pub fn anchor(&self) -> Option<&Anchor> {
        self.after.as_ref().or(self.before.as_ref())
    }

    /// The item path on the "after" side, else on the "before" side.
    #[must_use]
    pub fn item(&self) -> Option<&str> {
        self.anchor().map(|anchor| anchor.item.as_str())
    }
}

/// The renames that the claims declare. They are applied to the "before" side.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Renames {
    /// Item paths: before to after (from `rename` and `move-item`).
    pub items: BTreeMap<String, String>,
    /// Identifier renames: (scope item, or `None` for all items) → (old ident, new ident).
    pub idents: Vec<(Option<String>, String, String)>,
    /// Field renames (old name, new name). They apply only where a field name can be: after `.`,
    /// before `:` in a struct literal or pattern, and as a shorthand field (`S { old }` gives
    /// `S { new: old }`). A local variable with the same name does not change.
    pub fields: Vec<(String, String)>,
    /// The site table (design section 51): for an item of the "before" side, the key of each
    /// place that is a site of a rename, with the new name. With a table, the map changes a
    /// name only at a site: `idents` with no scope and `fields` do not apply. `None`: the map
    /// has no table (a map that a test builds by hand). Then the map of words applies.
    pub sites: Option<BTreeMap<String, BTreeMap<String, String>>>,
    /// The count of the sites of each renamed item (the key is the old path).
    pub counts: BTreeMap<String, SiteCount>,
    /// The references that can follow a rename (design 54.17). The first key is the old path
    /// of the renamed item. The second key is an item of the "before" side. The value is the
    /// count of its sites (no declaration) whose new item has the new name at a place of the
    /// same kind.
    pub followed: BTreeMap<String, BTreeMap<String, usize>>,
}

/// The count of the places of one renamed item, by class (design 51.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SiteCount {
    /// The places that the syntax tree resolves to the item.
    pub sure: usize,
    /// The places that have the name, that the tree cannot resolve, and that the rename has.
    pub by_name: usize,
    /// The changed places that have the name, that the tree cannot resolve, and that the rename
    /// does not have (the name is not free). Each one is an edit of its own.
    pub own: usize,
}

impl Renames {
    /// Applies the renames to a token text, for an item on the "before" side.
    #[must_use]
    pub fn apply(&self, item: &str, text: &str) -> String {
        if self.sites.is_none() {
            return self.apply_words(item, text);
        }
        let spans = self.spans(item, text);
        if spans.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len() + 16);
        let mut from = 0;
        for (start, end, new) in &spans {
            out.push_str(&text[from..*start]);
            out.push_str(new);
            from = *end;
        }
        out.push_str(&text[from..]);
        out
    }

    /// True if the map has a site table. Then a text is equal only after the map.
    #[must_use]
    pub fn exact(&self) -> bool {
        self.sites.is_some()
    }

    /// The parts of `text` that the map changes: (start, end, new text). A renamed local
    /// changes at a bare name only. Each other name changes only at a site of the table.
    #[must_use]
    pub fn spans(&self, item: &str, text: &str) -> Vec<(usize, usize, String)> {
        use crate::sites::PlaceKind;
        let Some(sites) = &self.sites else { return Vec::new() };
        let table = sites.get(item);
        let locals: Vec<(&str, &str)> = self
            .idents
            .iter()
            .filter(|(scope, _, _)| scope.as_deref() == Some(item))
            .map(|(_, old, new)| (old.as_str(), new.as_str()))
            .collect();
        if table.is_none() && locals.is_empty() {
            return Vec::new();
        }
        let wanted = |word: &str| {
            locals.iter().any(|(old, _)| *old == word) || table.is_some_and(|table| table.keys().any(|key| key.rsplit(':').next() == Some(word)))
        };
        let mut out = Vec::new();
        for place in crate::sites::places(text, &wanted) {
            let local = locals.iter().find(|(old, _)| *old == place.name).map(|(_, new)| *new);
            let new = match (&place.kind, local) {
                (
                    PlaceKind::Path {
                        qualifier: Some(qualifier),
                        more: false,
                    },
                    Some(new),
                ) if qualifier.is_empty() => new.to_string(),
                // `S { old }` is `S { old : old }`: the label stays, the local changes.
                (PlaceKind::Key { short: true, .. }, Some(new)) => format!("{} : {new}", place.name),
                _ => match table.and_then(|table| table.get(&place.key())) {
                    // The label changes, the local stays.
                    Some(new) if matches!(place.kind, PlaceKind::Key { short: true, .. }) => format!("{new} : {}", place.name),
                    Some(new) => new.clone(),
                    None => continue,
                },
            };
            out.push((place.start, place.end, new));
        }
        out
    }

    /// The map of words: the map of a `Renames` with no site table.
    fn apply_words(&self, item: &str, text: &str) -> String {
        let renames: Vec<_> = self
            .idents
            .iter()
            .filter(|(scope, _, _)| scope.as_deref().is_none_or(|scope| scope == item))
            .collect();
        let text = self.apply_fields(text);
        if renames.is_empty() {
            return text;
        }
        // Replace whole identifiers only. Token text can put a delimiter next to a word
        // (`[len ..]`, `(len)`), so the scan looks at character classes, not at spaces.
        let mut out = String::with_capacity(text.len());
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String| {
            if !word.is_empty() {
                let replaced = renames.iter().find(|(_, old, _)| old == word).map(|(_, _, new)| new.as_str());
                out.push_str(replaced.unwrap_or(word));
                word.clear();
            }
        };
        for c in text.chars() {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
            } else {
                flush(&mut word, &mut out);
                out.push(c);
            }
        }
        flush(&mut word, &mut out);
        out
    }

    /// Applies the field renames to a token text (the tokens are separated by spaces).
    fn apply_fields(&self, text: &str) -> String {
        if self.fields.is_empty() || !self.fields.iter().any(|(old, _)| text.contains(old.as_str())) {
            return text.to_string();
        }
        let words: Vec<&str> = text.split(' ').collect();
        let keyword = |w: &str| {
            matches!(
                w,
                "if" | "while"
                    | "match"
                    | "for"
                    | "else"
                    | "loop"
                    | "unsafe"
                    | "async"
                    | "move"
                    | "in"
                    | "return"
                    | "break"
                    | "const"
                    | "static"
                    | "let"
                    | "mut"
                    | "ref"
                    | "where"
                    | "impl"
                    | "fn"
                    | "dyn"
                    | "as"
            )
        };
        let ident = |w: &str| w.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && !keyword(w);
        // The open brackets: `(`, `[`, or `{` with true for a struct literal or pattern.
        let mut stack: Vec<(&str, bool)> = Vec::new();
        // The conditions of `if`, `while`, `match`, and `for`: (depth, true while a pattern comes
        // before `=` or `in`). Their `{` opens a block, not a struct literal.
        let mut pending: Vec<(usize, bool)> = Vec::new();
        let mut out: Vec<String> = Vec::with_capacity(words.len());
        for (index, word) in words.iter().enumerate() {
            let prev = index.checked_sub(1).map_or("", |i| words[i]);
            let next = words.get(index + 1).copied().unwrap_or("");
            match *word {
                "if" | "while" | "match" => pending.push((stack.len(), false)),
                "for" => pending.push((stack.len(), true)),
                "let" if pending.last().is_some_and(|(depth, _)| *depth == stack.len()) => pending.last_mut().unwrap().1 = true,
                "=" | "in" if pending.last().is_some_and(|(depth, _)| *depth == stack.len()) => pending.last_mut().unwrap().1 = false,
                "{" => {
                    let condition = pending.last().copied().filter(|(depth, _)| *depth == stack.len());
                    let literal = match condition {
                        Some((_, true)) | None => ident(prev) || prev == ">",
                        Some((_, false)) => {
                            pending.pop();
                            false
                        }
                    };
                    stack.push(("{", literal));
                }
                "(" | "[" => stack.push((word, false)),
                ")" | "]" | "}" => {
                    stack.pop();
                }
                _ => {}
            }
            let Some((_, new)) = self.fields.iter().find(|(old, _)| old == word) else {
                out.push(word.to_string());
                continue;
            };
            let in_literal = stack.last().is_some_and(|(kind, literal)| *kind == "{" && *literal) && (prev == "{" || prev == ",");
            if prev == "." && next != "(" && next != "::" || in_literal && next == ":" {
                out.push(new.clone());
            } else if in_literal && (next == "," || next == "}") {
                out.push(format!("{new} : {word}"));
            } else {
                out.push(word.to_string());
            }
        }
        out.join(" ")
    }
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
