//! The similarity of each whole thing that a statement adds or removes with the code of the
//! other tree (see "The similarity of a whole thing" in `README.md`). It is a measure: it
//! refuses no statement.
//!
//! - A WHOLE THING is a top list element whose tokens a statement that names or writes whole
//!   things (`add fn f`, `remove fn f`, `replace fn f`, `add { … }`, `remove { … }`) makes or
//!   removes, or the file of `add file` and `remove file`.
//! - The SIMILARITY of a thing X with a candidate Y is the count of the tokens of one longest
//!   common run of the token texts of X and Y (in order; no layout, no plain comment), divided
//!   by the count of the tokens of the larger of the two. So a high similarity needs a large
//!   common part of EACH of them: a small thing in a large candidate is not similar.
//! - The candidates of a thing are elements of the same kind (files for a file) of the other
//!   side, in two classes: (i) the whole things of the other side of the same intent file;
//!   (ii) the elements with the same kind and name, and for an element with no name, the
//!   elements of its kind in the twin of its parent.
//! - The best candidate of a class is exact: the candidates go in the order of a bound (the
//!   count of the tokens of X that Y also holds, by text, divided by the larger count), and a
//!   candidate whose bound is not more than the best similarity found so far is not compared.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::SyntaxKind;

use crate::holes::Ref;
use crate::intent::{Entry, Op, Parser};
use crate::mapcount::Sides;
use crate::stmttokens::{Align, At, StmtTokens};
use crate::trace::Prov;

/// The best candidate of one class for a whole thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The count of the tokens of the thing in one longest common run with the candidate.
    pub common: usize,
    /// The count of the tokens of the candidate.
    pub tokens: usize,
    /// The file and the first line (from 1) of the candidate.
    pub at: (String, usize),
    /// The kind and name of the candidate, or its kind and first tokens.
    pub label: String,
    /// The element of the candidate, or its file with `usize::MAX`.
    pub(crate) el: Ref,
}

/// A whole thing that a statement adds or removes, and its best candidate in each class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Similar {
    pub stmt: usize,
    /// True for a thing of the new tree that the statement adds.
    pub added: bool,
    /// The kind of the element, or `file`.
    pub kind: String,
    pub label: String,
    /// The file and the first line (from 1) of the thing.
    pub at: (String, usize),
    /// The count of the tokens of the thing.
    pub tokens: usize,
    /// The best candidate of the classes (i) and (ii); `None` when a class is empty.
    pub best: [Option<Candidate>; 2],
    /// The element of the thing, or its file with `usize::MAX`.
    pub(crate) el: Ref,
}

impl Similar {
    /// The similarity with the best candidate of a class, in percent: the common tokens divided
    /// by the tokens of the larger of the two. A thing has one token or more.
    #[must_use]
    pub fn percent(&self, class: usize) -> Option<usize> {
        self.best[class].as_ref().map(|best| best.common * 100 / self.tokens.max(best.tokens))
    }
}

/// One whole thing of one side: an element, or a whole file.
#[derive(Clone)]
struct Thing {
    stmt: usize,
    old: bool,
    /// The element, or the file with `usize::MAX`.
    at: Ref,
    kind: String,
}

impl StmtTokens<'_> {
    /// The similarity of each whole thing of an accepted file, in the order of the statements.
    pub(crate) fn similar(&self, sides: &Sides) -> Vec<Similar> {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let none = Vec::new();
        let things: Vec<Thing> = stmts
            .iter()
            .flat_map(|stmt| {
                let (adds, removes) = Thing::sides(&stmt.op);
                let new_toks = if adds { sides.made.get(&stmt.id).unwrap_or(&none) } else { &none };
                let old_toks = if removes { sides.removed.get(&stmt.id).unwrap_or(&none) } else { &none };
                let file = matches!(stmt.op, Op::AddFile { .. } | Op::RemoveFile(_));
                [
                    self.things(stmt.id, (false, new_toks), file),
                    self.things(stmt.id, (true, old_toks), file),
                ]
                .concat()
            })
            .collect();
        things.iter().map(|thing| self.similar_of(thing, &things)).collect()
    }

    /// The whole things of the tokens of one side that a statement makes or removes.
    fn things(&self, stmt: usize, (old, toks): (bool, &[At]), file: bool) -> Vec<Thing> {
        if file {
            let files: BTreeSet<&String> = toks.iter().map(|(file, _)| file).collect();
            return files
                .into_iter()
                .map(|path| Thing {
                    stmt,
                    old,
                    at: (path.clone(), usize::MAX),
                    kind: "file".to_string(),
                })
                .collect();
        }
        let covered = self.covered(old, toks);
        self.top(old, &covered)
            .into_iter()
            .filter_map(|at| {
                let kind = self.el_of(old, &at)?.kind;
                Some(Thing {
                    stmt,
                    old,
                    at,
                    kind: format!("{kind:?}"),
                })
            })
            .collect()
    }

    fn el_of(&self, old: bool, (file, i): &Ref) -> Option<&crate::elems::El> {
        self.els(old, file).and_then(|els| els.list.get(*i))
    }

    /// The token texts of a thing or of a candidate of one side.
    fn texts_of(&self, old: bool, (file, i): &Ref) -> Vec<&str> {
        let Some(src) = self.source(old, file) else {
            return Vec::new();
        };
        let (lo, hi) = if *i == usize::MAX {
            (0, src.tokens.toks.len())
        } else {
            self.el_of(old, &(file.clone(), *i)).map_or((0, 0), |el| (el.lo, el.hi))
        };
        src.tokens.toks[lo..hi].iter().map(|tok| tok.text.as_str()).collect()
    }

    /// The first line and the label of a thing or of a candidate of one side.
    fn place_of(&self, old: bool, (file, i): &Ref) -> ((String, usize), String) {
        if *i == usize::MAX {
            return ((file.clone(), 1), format!("file {file}"));
        }
        let el = self.el_of(old, &(file.clone(), *i));
        let line = el.map_or((file.clone(), 0), |el| self.line_of(old, &(file.clone(), el.lo)));
        (line, el.map_or_else(String::new, |el| el.label.clone()))
    }

    /// The similarity of one thing with the best candidate of each class.
    fn similar_of(&self, thing: &Thing, all: &[Thing]) -> Similar {
        let x = self.texts_of(thing.old, &thing.at);
        let other = !thing.old;
        let same_file: Vec<Ref> = all
            .iter()
            .filter(|that| that.old == other && that.kind == thing.kind)
            .map(|that| that.at.clone())
            .collect();
        let classes = [same_file, self.named_or_placed(thing)];
        let best = classes.map(|class| self.best(&x, other, &class));
        let (at, label) = self.place_of(thing.old, &thing.at);
        Similar {
            stmt: thing.stmt,
            added: !thing.old,
            kind: thing.kind.clone(),
            label,
            at,
            tokens: x.len(),
            best,
            el: thing.at.clone(),
        }
    }

    /// The best candidate of a class: the candidates in the order of their bound, and a
    /// candidate whose bound is not more than the best similarity so far is not compared. A
    /// share is the pair (common tokens, larger count); two shares compare by cross products.
    fn best(&self, x: &[&str], old: bool, class: &[Ref]) -> Option<Candidate> {
        let counts = x.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, text| {
            *map.entry(*text).or_insert(0) += 1;
            map
        });
        let share = |common: usize, y: &[&str]| (common, x.len().max(y.len()));
        let above = |(a, b): (usize, usize), (c, d): (usize, usize)| a * d > c * b;
        let mut bounded: Vec<((usize, usize), &Ref, Vec<&str>)> = class
            .iter()
            .map(|at| {
                let y = self.texts_of(old, at);
                (share(Thing::bound(&counts, &y), &y), at, y)
            })
            .collect();
        bounded.sort_by(|(a, _, _), (b, _, _)| (b.0 * a.1).cmp(&(a.0 * b.1)));
        let found = bounded
            .iter()
            .try_fold(None, |best: Option<((usize, usize), &Ref, usize)>, (bound, at, y)| {
                if best.is_some_and(|(top, _, _)| !above(*bound, top)) {
                    return Err(best);
                }
                let now = share(Align::pairs(x, y).len(), y);
                Ok(if best.is_some_and(|(top, _, _)| !above(now, top)) {
                    best
                } else {
                    Some((now, *at, y.len()))
                })
            })
            .unwrap_or_else(|best| best);
        found.map(|((common, _), at, tokens)| {
            let (place, label) = self.place_of(old, at);
            Candidate {
                common,
                tokens,
                at: place,
                label,
                el: at.clone(),
            }
        })
    }

    /// The `SIMILAR:` answer of a whole thing whose best candidate is more than
    /// [`crate::convert::SIMILAR_PERCENT`] similar, with the restated form: a `replace` of the
    /// old one of the two by the new one, written out (`refine` puts a `$keep` hole for each
    /// part that stays). `None` for a thing with no such candidate.
    pub(crate) fn similar_line(&self, thing: &Similar) -> Option<String> {
        let class = (0..2)
            .filter(|class| thing.percent(*class).is_some_and(|percent| percent > crate::convert::SIMILAR_PERCENT))
            .max_by_key(|class| thing.percent(*class))?;
        let best = thing.best[class].as_ref()?;
        let (word, other) = match (thing.added, class) {
            (true, 0) => ("added", "removed"),
            (false, 0) => ("removed", "added"),
            (true, _) => ("added", "old"),
            (false, _) => ("removed", "new"),
        };
        let head = format!(
            "SIMILAR: the {word} {} (\"{}\" line {}, {} tokens) is {} % similar to the {other} {} (\"{}\" line {}, {} tokens{}): state the change, the move, or the copy with its edits",
            thing.label,
            thing.at.0,
            thing.at.1,
            thing.tokens,
            thing.percent(class)?,
            best.label,
            best.at.0,
            best.at.1,
            best.tokens,
            if class == 0 {
                ", of this intent file"
            } else {
                ", of the same name or place"
            },
        );
        let (old, new) = if thing.added { (&best.el, &thing.el) } else { (&thing.el, &best.el) };
        let form = self.code_of(true, old).zip(self.code_of(false, new)).map(|(old, new)| {
            let form = crate::coarse::Checker::layout(&format!("replace {{ {old} }} => {{ {new} }}"));
            format!("; the restated form (not tried):\n{}", crate::coarse::Finer::indent(&form))
        });
        Some(head + &form.unwrap_or_default())
    }

    /// The code of an element of one side, with `$$` for each `$` token; `None` for a file.
    fn code_of(&self, old: bool, (file, i): &Ref) -> Option<String> {
        let el = self.el_of(old, &(file.clone(), *i))?;
        let src = self.source(old, file)?;
        let (start, end) = src.tokens.bytes(el.lo, el.hi);
        Some(crate::pattern::Pattern::side_text(&src.tokens.text[start..end]))
    }

    /// Class (ii): the elements of the other side with the same kind and name; for an element
    /// with no name, the elements of its kind in the twin of its parent; for a file, the files
    /// with the same file name.
    fn named_or_placed(&self, thing: &Thing) -> Vec<Ref> {
        let other = !thing.old;
        if thing.at.1 == usize::MAX {
            let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
            let files = if other { &self.pairs.map.old } else { &self.pairs.map.new };
            return files
                .keys()
                .filter(|path| name(path) == name(&thing.at.0))
                .map(|path| (path.clone(), usize::MAX))
                .collect();
        }
        let Some(el) = self.el_of(thing.old, &thing.at) else {
            return Vec::new();
        };
        if !el.label.contains('`') {
            let label = el.label.clone();
            return self
                .all_els(other)
                .filter(|(at, kind)| *kind == el.kind && self.el_of(other, at).is_some_and(|that| that.label == label))
                .map(|(at, _)| at)
                .collect();
        }
        let Some(twin) = self.twin_parent(thing.old, (&thing.at.0, el.parent)) else {
            return Vec::new();
        };
        let Some(els) = self.els(other, &twin.0) else {
            return Vec::new();
        };
        let parent = (twin.1 != usize::MAX).then_some(twin.1);
        els.children(parent)
            .into_iter()
            .filter(|i| els.list[*i].kind == el.kind)
            .map(|i| (twin.0.clone(), i))
            .collect()
    }

    /// The element of the other side that holds the partner of the first token of a parent
    /// and has its kind; for the root, the root of the file of the partner (`usize::MAX`).
    fn twin_parent(&self, old: bool, (file, parent): (&String, Option<usize>)) -> Option<Ref> {
        let map = &self.pairs.map;
        let Some(parent) = parent else {
            let path = if old {
                map.images.get(file).map(|_| file.clone())
            } else {
                map.toks.get(file).map(|_| file.clone())
            };
            return path.map(|path| (path, usize::MAX));
        };
        let el = self.el_of(old, &(file.clone(), parent))?;
        let partner = if old {
            map.images.get(file)?.0.get(el.lo)?.clone()?
        } else {
            match map.toks.get(file)?.0.get(el.lo)? {
                Prov::Old { file, index, .. } => (file.clone(), *index),
                _ => return None,
            }
        };
        let els = self.els(!old, &partner.0)?;
        let at = std::iter::successors(els.at_tok(partner.1), |i| els.list[*i].parent).find(|i| els.list[*i].kind == el.kind)?;
        Some((partner.0, at))
    }

    /// Each element of one side with its kind.
    fn all_els(&self, old: bool) -> impl Iterator<Item = (Ref, SyntaxKind)> + '_ {
        let all = if old { &self.pairs.old_els } else { &self.pairs.new_els };
        all.iter()
            .flat_map(|(file, els)| els.list.iter().enumerate().map(move |(i, el)| ((file.clone(), i), el.kind)))
    }
}

impl Thing {
    /// The sides of a statement that names or writes whole things: (adds, removes).
    fn sides(op: &Op) -> (bool, bool) {
        match op {
            Op::AddItem(..) | Op::AddFile { .. } | Op::Add { .. } => (true, false),
            Op::RemoveItem(_) | Op::RemoveFile(_) | Op::Remove { .. } => (false, true),
            Op::ReplaceItem(_) => (true, true),
            _ => (false, false),
        }
    }

    /// The count of the tokens of X that Y also holds, by text: no common run is longer.
    fn bound(counts: &BTreeMap<&str, usize>, y: &[&str]) -> usize {
        let held = y.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, text| {
            *map.entry(*text).or_insert(0) += 1;
            map
        });
        counts
            .iter()
            .map(|(text, count)| (*count).min(held.get(text).copied().unwrap_or(0)))
            .sum()
    }
}
