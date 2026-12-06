//! The units of the review view: which records of the pairs the view shows, the statements
//! of each, and which unit lies inside which.
//!
//! - A unit is a record that is not kept and not a pair whose change is only in its children.
//!   A plain comment of a pair outside its children is a part of its own change.
//!   An added node that is also the new side of a moved or a copied node is no unit of its
//!   own: the move shows it.
//! - The statements of a unit: for a changed pair, the statements that make or remove its own
//!   tokens (the tokens outside its child elements); for a moved or a copied node, also the
//!   statement that carries it; else the statements of the record. A separator that goes or
//!   comes with a child element is a token of that child (see `holders.rs`).
//! - A unit lies inside a different unit when an element of the other unit is an ancestor of
//!   its first element on the same side (the new side when it has one). A pair that moves out
//!   of removed code (an unwrap) lies inside the removed code by its old side.

use std::collections::{BTreeMap, BTreeSet};

use crate::pairs::{At, Kind, Pairs, Record};
use crate::trace::{Carry, Prov};

/// An element of one side: true for the old side, the file, and the index.
pub(crate) type Side<'a> = (bool, &'a str, usize);

/// The units of the view.
pub(crate) struct Plan<'a> {
    /// For each record: its statements, or `None` when the view does not show it.
    pub(crate) stmts: Vec<Option<BTreeSet<usize>>>,
    /// For each record: the ancestors of its first element (on the new side when it has one).
    chains: Vec<Vec<Side<'a>>>,
    /// For each record: the ancestors of its first old element.
    old_chains: Vec<Vec<Side<'a>>>,
    /// For each record: its elements.
    els: Vec<BTreeSet<Side<'a>>>,
    /// The units of each statement, in the order of the records.
    pub(crate) by_stmt: BTreeMap<usize, Vec<usize>>,
}

impl<'a> Plan<'a> {
    pub(crate) fn of(pairs: &'a Pairs) -> Plan<'a> {
        let carried: BTreeSet<&At> = pairs
            .records
            .iter()
            .filter(|record| matches!(record.kind, Kind::Moved | Kind::Copied))
            .flat_map(|record| record.new.iter())
            .collect();
        let stmts: Vec<Option<BTreeSet<usize>>> = pairs
            .records
            .iter()
            .map(|record| {
                let hidden = record.kind == Kind::Kept
                    || record.with_file.is_some()
                    || (record.kind == Kind::Changed && !record.own && !Plan::own_comments_change(pairs, record))
                    || (record.kind == Kind::Added && record.new.iter().all(|at| carried.contains(at)));
                (!hidden).then(|| Plan::stmts_of(pairs, record))
            })
            .collect();
        let by_stmt = stmts
            .iter()
            .enumerate()
            .flat_map(|(i, set)| set.iter().flatten().map(move |stmt| (*stmt, i)))
            .fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<usize>>, (stmt, i)| {
                map.entry(stmt).or_default().push(i);
                map
            });
        Plan {
            stmts,
            chains: pairs
                .records
                .iter()
                .map(|record| Plan::chain(pairs, record.new.first().map_or_else(|| (true, &record.old[0]), |at| (false, at))))
                .collect(),
            old_chains: pairs
                .records
                .iter()
                .map(|record| record.old.first().map_or_else(Vec::new, |at| Plan::chain(pairs, (true, at))))
                .collect(),
            els: pairs.records.iter().map(Plan::els_of).collect(),
            by_stmt,
        }
    }

    /// True if the plain comments of a pair outside its child elements differ.
    fn own_comments_change(pairs: &Pairs, record: &Record) -> bool {
        let ((ofile, o), (nfile, n)) = (&record.old[0], &record.new[0]);
        let texts = |old: bool, file: &str, i: usize| {
            let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
            Plan::own_spans(pairs, (old, file, i), src.tokens.comments.iter().map(|c| (c.start, c.end)))
                .into_iter()
                .map(|k| src.tokens.comments[k].text.clone())
                .collect::<Vec<String>>()
        };
        texts(true, ofile, *o) != texts(false, nfile, *n)
    }

    /// The indexes of the byte ranges of `spans` that lie inside element `i` of a side and
    /// inside no child element of it.
    fn own_spans(pairs: &Pairs, (old, file, i): Side<'_>, spans: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        let el = &els.list[i];
        let children: Vec<(usize, usize)> = (i + 1..els.list.len())
            .take_while(|k| els.list[*k].start < el.end)
            .filter(|k| els.list[*k].parent == Some(i))
            .map(|k| (els.list[k].start, els.list[k].end))
            .collect();
        spans
            .enumerate()
            .filter(|(_, (start, end))| el.start <= *start && *end <= el.end && !children.iter().any(|(a, b)| a <= start && end <= b))
            .map(|(k, _)| k)
            .collect()
    }

    fn stmts_of(pairs: &Pairs, record: &Record) -> BTreeSet<usize> {
        let mut stmts = record.stmts.clone();
        if matches!(record.kind, Kind::Moved | Kind::Copied) {
            let carrier = record.new.first().and_then(|at| pairs.carry(at)).and_then(|carry| match carry {
                Carry::Move(stmt) | Carry::Copy(stmt) => Some(stmt),
                Carry::None => None,
            });
            stmts.extend(carrier);
        }
        if record.kind != Kind::Changed {
            return stmts;
        }
        let ((ofile, o), (nfile, n)) = (&record.old[0], &record.new[0]);
        let (oe, ne) = (&pairs.old_els[ofile], &pairs.new_els[nfile]);
        let removed = (oe.list[*o].lo..oe.list[*o].hi)
            .filter(|k| pairs.holder(true, ofile, *k) == Some(*o))
            .filter_map(|k| pairs.map.deleters[ofile].0[k]);
        let made = (ne.list[*n].lo..ne.list[*n].hi)
            .filter(|k| pairs.holder(false, nfile, *k) == Some(*n))
            .filter_map(|k| match pairs.map.toks[nfile].0[k] {
                Prov::Made(stmt) if stmt != 0 => Some(stmt),
                _ => None,
            });
        // The statements that remove or write a plain comment unit of the pair outside its
        // children and no token of the pair: a `text` or a `comment` statement on such a
        // comment. A statement that adds or removes code with its comments shows that code.
        let token_stmts: BTreeSet<usize> = (oe.list[*o].lo..oe.list[*o].hi)
            .filter_map(|k| pairs.map.deleters[ofile].0[k])
            .chain((ne.list[*n].lo..ne.list[*n].hi).filter_map(|k| match pairs.map.toks[nfile].0[k] {
                Prov::Made(stmt) => Some(stmt),
                _ => None,
            }))
            .collect();
        let units = |old: bool, file: &str, i: usize| {
            let src = if old { &pairs.map.old[file] } else { &pairs.map.new[file] };
            Plan::own_spans(pairs, (old, file, i), src.tokens.comment_units().into_iter())
        };
        let removed_units = units(true, ofile, *o).into_iter().filter_map(|k| pairs.map.deleters[ofile].1[k]);
        let made_units = units(false, nfile, *n).into_iter().filter_map(|k| match pairs.map.toks[nfile].1[k] {
            Prov::Made(stmt) if stmt != 0 => Some(stmt),
            _ => None,
        });
        let comment_only = removed_units.chain(made_units).filter(|stmt| !token_stmts.contains(stmt));
        let own: BTreeSet<usize> = removed.chain(made).chain(comment_only).collect();
        if own.is_empty() { stmts } else { own }
    }

    fn chain(pairs: &'a Pairs, (old, (file, i)): (bool, &'a At)) -> Vec<Side<'a>> {
        let els = if old { &pairs.old_els[file] } else { &pairs.new_els[file] };
        std::iter::successors(els.list[*i].parent, |k| els.list[*k].parent)
            .map(|k| (old, file.as_str(), k))
            .collect()
    }

    fn els_of(record: &'a Record) -> BTreeSet<Side<'a>> {
        let old = record.old.iter().map(|(file, i)| (true, file.as_str(), *i));
        old.chain(record.new.iter().map(|(file, i)| (false, file.as_str(), *i))).collect()
    }

    /// True if unit `j` lies inside unit `i`.
    pub(crate) fn inside(&self, j: usize, i: usize) -> bool {
        let removed = || self.els[i].iter().all(|side| side.0) && self.old_chains[j].iter().any(|side| self.els[i].contains(side));
        j != i && (self.chains[j].iter().any(|side| self.els[i].contains(side)) || removed())
    }

    /// The units of a statement that no other unit of it holds.
    pub(crate) fn roots(&self, stmt: usize) -> Vec<usize> {
        let units = self.by_stmt.get(&stmt).map_or(&[][..], Vec::as_slice);
        units.iter().filter(|j| !units.iter().any(|i| self.inside(**j, *i))).copied().collect()
    }

    /// The shown units with a side inside unit `i`: inside by their first element on either
    /// side (a node that moves out of a changed pair lies in it by its old side).
    pub(crate) fn touching(&self, i: usize) -> Vec<usize> {
        let by_old = |j: usize| j != i && self.old_chains[j].iter().any(|side| self.els[i].contains(side));
        (0..self.stmts.len())
            .filter(|j| self.stmts[*j].is_some() && (self.inside(*j, i) || by_old(*j)))
            .collect()
    }

    /// The shown units inside unit `i`.
    pub(crate) fn inner(&self, i: usize) -> Vec<usize> {
        (0..self.stmts.len()).filter(|j| self.stmts[*j].is_some() && self.inside(*j, i)).collect()
    }
}
