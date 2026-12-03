//! The flags of the review view. A flag is a complete fact of the two syntax trees:
//!
//! - `unsafe`: the units of a statement have more `unsafe` tokens on the new side than on the
//!   old side (a moved node keeps its count; a copy repeats it).
//! - `cfg`: a `cfg` or a `cfg_attr` attribute that changes, or that is added to or removed
//!   from an item that stays.
//!
//! The view gives no flag for the public API and for tests: the syntax cannot give these
//! facts completely (a bound, a supertrait, an impl for a type, the visibility of a type).
//! They come from the compiled level.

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

    /// The flag of one unit: a `cfg` attribute of an item that stays.
    pub(crate) fn of_record(&self, record: &Record) -> Option<String> {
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
