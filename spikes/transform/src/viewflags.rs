//! The flags of the review view. Each flag is a fact of the two trees:
//!
//! - Public API: an item, a field, or a variant whose effective visibility is public. An item
//!   or a field is public when it has the visibility `pub` (not `pub(crate)` or a different
//!   path); a variant and an item of a trait take the visibility of their parent. See
//!   `viewvis.rs` for the parents.
//! - A parameter or a generic parameter of a public function changes its signature.
//! - The head of a public item (its tokens from the visibility to its body) changes.
//! - `unsafe`: the units of a statement have more `unsafe` tokens on the new side than on the
//!   old side (a moved node keeps its count; a copy repeats it).
//! - `cfg`: a `cfg` or a `cfg_attr` attribute that changes, or that is added to or removed
//!   from an item that stays.
//! - A removed test function.

use std::collections::BTreeMap;

use semilla_syntax::rs::SyntaxKind;

use crate::elems::Els;
use crate::pairs::{At, Kind, Pairs, Record};

/// The kinds of the child node that is the body of an item.
const BODIES: &[SyntaxKind] = &[
    SyntaxKind::BLOCK_EXPR,
    SyntaxKind::ITEM_LIST,
    SyntaxKind::ASSOC_ITEM_LIST,
    SyntaxKind::RECORD_FIELD_LIST,
    SyntaxKind::VARIANT_LIST,
    SyntaxKind::EXTERN_ITEM_LIST,
];

/// The part of the public API that an element is.
enum Api {
    /// The element is a public item, field, or variant.
    Own(String),
    /// The element is a parameter of a public item.
    Head(String),
}

/// The flags of the units of an accepted file.
pub(crate) struct Flags<'a> {
    pub(crate) pairs: &'a Pairs,
    /// The kind of the record of each element: true for the old side.
    pub(crate) kinds: BTreeMap<(bool, &'a str, usize), Kind>,
}

impl<'a> Flags<'a> {
    pub(crate) fn of(pairs: &'a Pairs) -> Flags<'a> {
        let kinds = pairs
            .records
            .iter()
            .flat_map(|record| {
                let old = record.old.iter().map(|(file, i)| ((true, file.as_str(), *i), record.kind));
                old.chain(record.new.iter().map(|(file, i)| ((false, file.as_str(), *i), record.kind)))
            })
            .collect();
        Flags { pairs, kinds }
    }

    pub(crate) fn els(&self, old: bool, file: &str) -> &'a Els {
        if old { &self.pairs.old_els[file] } else { &self.pairs.new_els[file] }
    }

    /// The flags of one unit.
    pub(crate) fn of_record(&self, record: &Record) -> Vec<String> {
        let mut flags = self.api(record);
        flags.extend(self.cfg(record));
        if record.kind == Kind::Removed && record.old.iter().any(|at| self.attr_is(at, true, Flags::is_test_attr)) {
            flags.push(format!("a test is removed: {}", self.place(&record.old[0], true)));
        }
        flags
    }

    /// `FILE PATH` of an element: the path of the named items that hold it (with itself),
    /// or its own label when no named item holds it.
    pub(crate) fn place(&self, (file, i): &At, old: bool) -> String {
        format!("{file} {}", self.item_path((file, *i), old))
    }

    /// The labels of the named items that hold an element, with the element itself.
    pub(crate) fn item_path(&self, (file, i): (&String, usize), old: bool) -> String {
        let els = self.els(old, file);
        let named = |k: &usize| {
            let word = els.list[*k].label.split(' ').next().unwrap_or_default();
            crate::intent::KINDS.contains(&word)
        };
        let chain: Vec<&str> = std::iter::successors(Some(i), |k| els.list[*k].parent)
            .filter(named)
            .map(|k| els.list[k].label.as_str())
            .collect();
        if chain.is_empty() {
            return els.list[i].label.clone();
        }
        chain.into_iter().rev().collect::<Vec<_>>().join(" > ")
    }

    fn api(&self, record: &Record) -> Vec<String> {
        let old = record.old.first().and_then(|at| self.api_of(at, true));
        let new = record.new.first().and_then(|at| self.api_of(at, false));
        let flag = match (record.kind, old, new) {
            (_, Some(Api::Head(path)), _) | (_, _, Some(Api::Head(path))) => format!("public API changes: {path}"),
            (Kind::Added | Kind::Copied, _, Some(Api::Own(path))) | (Kind::Moved | Kind::Changed | Kind::Group, None, Some(Api::Own(path))) => {
                format!("public API is added: {path}")
            }
            (Kind::Removed, Some(Api::Own(path)), _) | (Kind::Moved | Kind::Changed | Kind::Group, Some(Api::Own(path)), None) => {
                format!("public API is removed: {path}")
            }
            (Kind::Moved | Kind::Changed | Kind::Group, Some(Api::Own(a)), Some(Api::Own(b))) if a != b || !self.same_head(record) => {
                if a == b {
                    format!("public API changes: {b}")
                } else {
                    format!("public API changes: {a} -> {b}")
                }
            }
            _ => return Vec::new(),
        };
        vec![flag]
    }

    /// True if the first elements of the two sides have equal head tokens.
    fn same_head(&self, record: &Record) -> bool {
        let head = |at: &At, old: bool| {
            let src = if old { &self.pairs.map.old[&at.0] } else { &self.pairs.map.new[&at.0] };
            let (lo, hi) = self.head(at, old);
            src.tokens.toks[lo..hi].iter().map(|tok| tok.text.clone()).collect::<Vec<_>>()
        };
        head(&record.old[0], true) == head(&record.new[0], false)
    }

    /// The token range of the head of an element: from its first token that is not an
    /// attribute or a doc comment to its body.
    pub(crate) fn head(&self, (file, i): &At, old: bool) -> (usize, usize) {
        let src = if old { &self.pairs.map.old[file] } else { &self.pairs.map.new[file] };
        let el = &self.els(old, file).list[*i];
        let Some(node) = &el.node else {
            return (el.lo, el.hi);
        };
        let start = node
            .children_with_tokens()
            .filter(|child| !matches!(child.kind(), SyntaxKind::ATTR | SyntaxKind::DOC_COMMENT | SyntaxKind::COMMENT) && !child.kind().is_trivia())
            .map(|child| src.tok_range(&child).0)
            .next()
            .unwrap_or(el.lo);
        let body = node
            .children()
            .find(|child| BODIES.contains(&child.kind()))
            .map_or(el.hi, |body| src.tok_range(&body.into()).0);
        (start, body.clamp(start, el.hi))
    }

    /// The part of the public API that an element is.
    fn api_of(&self, at: &At, old: bool) -> Option<Api> {
        let els = self.els(old, &at.0);
        let el = &els.list[at.1];
        let head_part = matches!(
            el.kind,
            SyntaxKind::PARAM | SyntaxKind::SELF_PARAM | SyntaxKind::TYPE_PARAM | SyntaxKind::LIFETIME_PARAM | SyntaxKind::CONST_PARAM
        );
        if head_part {
            let parent = (at.0.clone(), el.parent?);
            return self.public(&parent, old).then(|| Api::Head(self.place(&parent, old)));
        }
        self.public(at, old).then(|| Api::Own(self.place(at, old)))
    }

    /// True if an attribute of an element fits a test of its text.
    pub(crate) fn attr_is(&self, (file, i): &At, old: bool, test: impl Fn(&str) -> bool) -> bool {
        let node = self.els(old, file).list[*i].node.as_ref();
        node.is_some_and(|node| {
            node.children()
                .filter(|child| child.kind() == SyntaxKind::ATTR)
                .any(|attr| test(&attr.text().to_string().split_whitespace().collect::<String>()))
        })
    }

    /// True if an attribute text (with no spaces) marks a test function.
    pub(crate) fn is_test_attr(text: &str) -> bool {
        text == "#[test]" || (text.starts_with("#[") && text.ends_with("::test]"))
    }

    /// The count of `unsafe` tokens of the elements of one side.
    pub(crate) fn unsafe_count(&self, run: &[At], old: bool) -> usize {
        run.iter()
            .map(|(file, i)| {
                let el = &self.els(old, file).list[*i];
                let src = if old { &self.pairs.map.old[file] } else { &self.pairs.map.new[file] };
                src.tokens.toks[el.lo..el.hi].iter().filter(|tok| tok.text == "unsafe").count()
            })
            .sum()
    }

    /// The flag of a `cfg` attribute of an item that stays.
    fn cfg(&self, record: &Record) -> Option<String> {
        let text = |at: &At, old: bool| {
            let src = if old { &self.pairs.map.old[&at.0] } else { &self.pairs.map.new[&at.0] };
            let el = &self.els(old, &at.0).list[at.1];
            let text = src.tokens.pretty(el.lo, el.hi);
            (el.kind == SyntaxKind::ATTR && text.trim_start_matches("#[").trim_start_matches("#![").starts_with("cfg")).then_some(text)
        };
        let stays = |at: &At, old: bool, gone: Kind| {
            let parent = self.els(old, &at.0).list[at.1].parent;
            parent.is_some_and(|p| {
                self.kinds
                    .get(&(old, at.0.as_str(), p))
                    .is_none_or(|kind| *kind != gone && *kind != Kind::Copied)
            })
        };
        match record.kind {
            Kind::Changed | Kind::Group => {
                let (a, b) = (text(&record.old[0], true)?, text(&record.new[0], false)?);
                Some(format!(
                    "a `cfg` condition changes: {a} -> {b} on {}",
                    self.parent_place(&record.new[0], false)
                ))
            }
            Kind::Added if stays(&record.new[0], false, Kind::Added) => {
                let a = text(&record.new[0], false)?;
                Some(format!("a `cfg` condition is added: {a} on {}", self.parent_place(&record.new[0], false)))
            }
            Kind::Removed if stays(&record.old[0], true, Kind::Removed) => {
                let a = text(&record.old[0], true)?;
                Some(format!(
                    "a `cfg` condition is removed: {a} on {}",
                    self.parent_place(&record.old[0], true)
                ))
            }
            _ => None,
        }
    }

    /// `FILE PATH` of the parent of an element.
    fn parent_place(&self, at: &At, old: bool) -> String {
        let parent = self.els(old, &at.0).list[at.1].parent;
        parent.map_or_else(|| at.0.clone(), |p| self.place(&(at.0.clone(), p), old))
    }
}
