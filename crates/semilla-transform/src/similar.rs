//! The similarity of each whole thing that a statement adds or removes with the code of the
//! other tree (see "The similarity of a whole thing" in `README.md`). It is a measure: it
//! refuses no statement.
//!
//! - A WHOLE THING is a top list element whose tokens a statement that names or writes whole
//!   things (`add fn f`, `remove fn f`, `replace fn f`, `add { … }`, `remove { … }`) makes or
//!   removes, or the file of `add file` and `remove file`.
//! - The SIMILARITY of a thing X with a candidate Y is the count of the tokens of one longest
//!   common run of the token texts of X and Y (in order; no layout, no plain comment), divided
//!   by the count of the tokens of X.
//! - The candidates of a thing are elements of the same kind (files for a file) of the other
//!   side, in three classes: (i) the whole things of the other side of the same intent file;
//!   (ii) the elements with the same kind and name, and for an element with no name, the
//!   elements of its kind in the twin of its parent; (iii) each element of the kind.
//! - The best candidate of a class is exact: the candidates go in the order of a bound (the
//!   count of the tokens of X that Y also holds, by text), and a candidate whose bound is not
//!   more than the best run found so far is not compared.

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
    /// The file and the first line (from 1) of the candidate.
    pub at: (String, usize),
    /// The kind and name of the candidate, or its kind and first tokens.
    pub label: String,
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
    /// The best candidate of the classes (i), (ii), and (iii); `None` when a class is empty.
    pub best: [Option<Candidate>; 3],
}

impl Similar {
    /// The share of the tokens of the thing in the best run of a class, in percent. A thing has
    /// one token or more.
    #[must_use]
    pub fn percent(&self, class: usize) -> Option<usize> {
        self.best[class].as_ref().map(|best| best.common * 100 / self.tokens)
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
        let classes = [same_file, self.named_or_placed(thing), self.of_kind(other, &thing.kind)];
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
        }
    }

    /// The best candidate of a class: the candidates in the order of their bound, and a
    /// candidate whose bound is not more than the best run so far is not compared.
    fn best(&self, x: &[&str], old: bool, class: &[Ref]) -> Option<Candidate> {
        let counts = x.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, usize>, text| {
            *map.entry(*text).or_insert(0) += 1;
            map
        });
        let mut bounded: Vec<(usize, &Ref, Vec<&str>)> = class
            .iter()
            .map(|at| {
                let y = self.texts_of(old, at);
                (Thing::bound(&counts, &y), at, y)
            })
            .collect();
        bounded.sort_by_key(|(bound, _, _)| std::cmp::Reverse(*bound));
        let found = bounded
            .iter()
            .try_fold(None, |best: Option<(usize, &Ref)>, (bound, at, y)| {
                if best.is_some_and(|(common, _)| common >= *bound) {
                    return Err(best);
                }
                let common = Align::pairs(x, y).len();
                Ok(if best.is_some_and(|(top, _)| top >= common) {
                    best
                } else {
                    Some((common, *at))
                })
            })
            .unwrap_or_else(|best| best);
        found.map(|(common, at)| {
            let (at, label) = self.place_of(old, at);
            Candidate { common, at, label }
        })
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

    /// Class (iii): each element of a kind of one side, or each file.
    fn of_kind(&self, old: bool, kind: &str) -> Vec<Ref> {
        if kind == "file" {
            let files = if old { &self.pairs.map.old } else { &self.pairs.map.new };
            return files.keys().map(|path| (path.clone(), usize::MAX)).collect();
        }
        self.all_els(old)
            .filter(|(_, that)| format!("{that:?}") == kind)
            .map(|(at, _)| at)
            .collect()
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
