//! The flags of the review view. A flag is a complete fact of the two syntax trees:
//!
//! - A check that is off: the units of a statement have more signs such as `unsafe` on the new side
//!   than on the old side (a moved node keeps its count; a copy repeats it). Each language says which
//!   token and which comment is such a sign ([`Lang::unchecked`]).
//! - A condition of the build: a `cfg` attribute, or a line `#if`, that changes, or that is added to or
//!   removed from an item that stays. A `cfg` that moves to a different owner has a flag too. Each
//!   language says which element is a condition ([`Lang::condition`]).
//!
//! The view gives no flag for the public API and for tests: the syntax cannot give these
//! facts completely (a bound, a supertrait, an impl for a type, the visibility of a type).
//! They come from the compiled level.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::lang::{Lang, Sign};
use semilla_syntax::rs::SyntaxKind;

use crate::elems::Els;
use crate::pairs::{At, Kind, Pairs, Record};
use crate::review::View;
use crate::trace::{Carry, Prov};

/// The kinds of the child node that is the body of an item.
const BODIES: &[SyntaxKind] = &[
    SyntaxKind::BLOCK_EXPR,
    SyntaxKind::ITEM_LIST,
    SyntaxKind::ASSOC_ITEM_LIST,
    SyntaxKind::RECORD_FIELD_LIST,
    SyntaxKind::VARIANT_LIST,
    SyntaxKind::EXTERN_ITEM_LIST,
];

/// A sign that turns a check of the language off, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unchecked {
    Token(&'static str),
    Comment(&'static str),
}

impl Unchecked {
    /// The text of the flag when the signs grow.
    pub(crate) fn grows(self, old: usize, new: usize) -> String {
        let (name, what) = match self {
            Unchecked::Token(name) => (name, "tokens"),
            Unchecked::Comment(name) => (name, "comments"),
        };
        format!("`{name}` {what} grow from {old} to {new}")
    }
}

/// The flags of the units of an accepted file.
pub(crate) struct Flags<'a> {
    pub(crate) pairs: &'a Pairs,
    /// The record of each element: true for the old side.
    records: BTreeMap<(bool, &'a str, usize), &'a Record>,
}

impl<'a> Flags<'a> {
    pub(crate) fn of(pairs: &'a Pairs) -> Flags<'a> {
        let records = pairs
            .records
            .iter()
            .flat_map(|record| {
                let old = record.old.iter().map(move |(file, i)| ((true, file.as_str(), *i), record));
                old.chain(record.new.iter().map(move |(file, i)| ((false, file.as_str(), *i), record)))
            })
            .collect();
        Flags { pairs, records }
    }

    pub(crate) fn els(&self, old: bool, file: &str) -> &'a Els {
        if old { &self.pairs.old_els[file] } else { &self.pairs.new_els[file] }
    }

    fn source(&self, old: bool, file: &str) -> &crate::source::Source {
        if old { &self.pairs.map.old[file] } else { &self.pairs.map.new[file] }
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
        let src = self.source(old, file);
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

    /// The count of each sign that turns a check off, in the elements of one side.
    pub(crate) fn unchecked(&self, run: &[At], old: bool) -> BTreeMap<Unchecked, usize> {
        let signs = run.iter().flat_map(|(file, i)| {
            let el = &self.els(old, file).list[*i];
            let src = self.source(old, file);
            let tokens = (el.lo..el.hi).filter_map(|at| {
                let text = src.tokens.toks[at].text.as_str();
                let sign = |is_type| src.lang.unchecked(Sign::Token { text, is_type });
                // The place matters only for a word such as `any`: no other token needs the tree.
                sign(true)
                    .filter(|name| sign(false) == Some(name) || src.is_in_type(at))
                    .map(Unchecked::Token)
            });
            let inside = src.tokens.comments.iter().filter(|comment| (el.start..el.end).contains(&comment.start));
            let comments = inside.filter_map(|comment| src.lang.unchecked(Sign::Comment(&comment.text)).map(Unchecked::Comment));
            tokens.chain(comments).collect::<Vec<_>>()
        });
        signs.fold(BTreeMap::new(), |mut counts, sign| {
            *counts.entry(sign).or_default() += 1;
            counts
        })
    }

    /// The name and the full text of a condition of the build.
    fn condition(&self, at: &At, old: bool) -> Option<(&'static str, String)> {
        let el = &self.els(old, &at.0).list[at.1];
        let src = self.source(old, &at.0);
        let first: Vec<&str> = src.tokens.toks[el.lo..el.hi].iter().take(4).map(|tok| tok.text.as_str()).collect();
        let name = src.lang.condition(el.kind, &first)?;
        // A mark ends a line of the preprocessor. The code after it can be in the same element.
        let end = (el.lo..el.hi).find(|i| src.tokens.is_mark(*i)).unwrap_or(el.hi);
        Some((name, src.tokens.pretty(el.lo, end)))
    }

    /// An attribute on an item is a pair element. An attribute on an expression can be part
    /// of its statement. The token map identifies the same moved attribute in both forms.
    fn moved_cfg(&self, at: &At, old: bool) -> Option<String> {
        let (_, text) = self.condition(at, old)?;
        let el = &self.els(old, &at.0).list[at.1];
        let map = &self.pairs.map;
        let (file, token) = if old {
            let (file, token) = map.images[&at.0].0[el.lo].as_ref()?;
            (file, *token)
        } else {
            (&at.0, el.lo)
        };
        let Prov::Old {
            file: from,
            index,
            carry: Carry::Move(_),
        } = &map.toks[file].0[token]
        else {
            return None;
        };
        let length = el.hi - el.lo;
        let owner = |file: &String, lo: usize, old| {
            let src = self.source(old, file);
            src.node_of((lo, lo.checked_add(length)?), SyntaxKind::ATTR)?;
            let els = self.els(old, file);
            let i = els.at_tok(lo)?;
            let parent = if els.list[i].kind == SyntaxKind::ATTR { els.list[i].parent? } else { i };
            Some((file.clone(), parent))
        };
        let (before, after) = (owner(from, *index, true)?, owner(file, token, false)?);
        let before_record = self.records.get(&(true, before.0.as_str(), before.1))?;
        let after_record = self.records.get(&(false, after.0.as_str(), after.1))?;
        if std::ptr::eq(*before_record, *after_record) {
            return None;
        }
        let describe = |at: &At, old: bool, attr: usize| {
            let el = &self.els(old, &at.0).list[at.1];
            let (head, _) = self.head(at, old);
            let tokens = &self.source(old, &at.0).tokens;
            let lo = if el.label.starts_with("stmt ") && head == attr {
                attr.checked_add(length)?
            } else {
                head
            };
            let line = tokens.line(tokens.toks[lo].start);
            let place = if el.label.starts_with("stmt ") {
                format!("statement `{}`", tokens.short(lo, el.hi, 8))
            } else {
                self.item_path((&at.0, at.1), old)
            };
            Some(format!("{}:{line} {place}", at.0))
        };
        Some(format!(
            "a `cfg` condition moves: {text} from {} to {}",
            describe(&before, true, *index)?,
            describe(&after, false, token)?
        ))
    }

    /// A group can contain several attributes that move between different owners.
    pub(crate) fn moved_cfgs(&self, record: &Record) -> Vec<String> {
        if !matches!(record.kind, Kind::Group | Kind::Moved) {
            return Vec::new();
        }
        record
            .old
            .iter()
            .filter_map(|at| self.moved_cfg(at, true))
            .chain(record.new.iter().filter_map(|at| self.moved_cfg(at, false)))
            .collect()
    }

    /// The flag of one unit: a condition of an item that stays.
    pub(crate) fn of_record(&self, record: &Record) -> Option<String> {
        let stays = |at: &At, old: bool, gone: Kind| {
            let Some(parent) = self.els(old, &at.0).list[at.1].parent else {
                return self.has_file(&at.0, old);
            };
            let record = self.records.get(&(old, at.0.as_str(), parent));
            record.is_none_or(|record| record.kind != gone && record.kind != Kind::Copied)
        };
        match record.kind {
            Kind::Changed | Kind::Group => {
                let ((_, a), (name, b)) = (self.condition(&record.old[0], true)?, self.condition(&record.new[0], false)?);
                let place = self.parent_place(&record.new[0], false);
                (a != b).then(|| format!("a `{name}` condition changes: {a} -> {b} on {place}"))
            }
            Kind::Added if stays(&record.new[0], false, Kind::Added) => {
                let (name, a) = self.condition(&record.new[0], false)?;
                let place = self.parent_place(&record.new[0], false);
                Some(format!("a `{name}` condition is added: {a} on {place}"))
            }
            Kind::Removed if stays(&record.old[0], true, Kind::Removed) => {
                let (name, a) = self.condition(&record.old[0], true)?;
                let place = self.parent_place(&record.old[0], true);
                Some(format!("a `{name}` condition is removed: {a} on {place}"))
            }
            _ => None,
        }
    }

    /// True for a file with code that is on the two sides. Each other file is new or removed.
    fn has_file(&self, file: &str, old: bool) -> bool {
        let map = &self.pairs.map;
        if old {
            map.images[file].0.iter().any(Option::is_some)
        } else {
            map.toks[file].0.iter().any(|token| matches!(token, Prov::Old { .. }))
        }
    }

    /// `FILE PATH` of the parent of an element.
    fn parent_place(&self, at: &At, old: bool) -> String {
        let parent = self.els(old, &at.0).list[at.1].parent;
        parent.map_or_else(|| at.0.clone(), |p| self.place(&(at.0.clone(), p), old))
    }
}

impl View<'_> {
    /// The line for the files of the view in a language that has no compiled check: a reader
    /// must not take the check of the syntax trees for a judgment of the compiled code.
    pub(crate) fn not_compiled(&self) -> String {
        let map = &self.review.pairs.map;
        let sources = self.files.iter().filter_map(|path| map.new.get(path).or_else(|| map.old.get(path)));
        let langs: Vec<Lang> = sources.map(|src| src.lang).filter(|lang| lang.is_lowered()).collect();
        let names: BTreeSet<&str> = langs.iter().map(|lang| lang.name()).collect();
        let names: Vec<&str> = names.into_iter().collect();
        match langs.len() {
            0 => String::new(),
            1 => format!("not compiled: 1 file ({}): only its syntax trees are compared\n", names.join(", ")),
            count => format!(
                "not compiled: {count} files ({}): only their syntax trees are compared\n",
                names.join(", ")
            ),
        }
    }
}
