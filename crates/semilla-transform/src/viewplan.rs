//! The units of the review view: which records of the pairs the view shows, the statements
//! of each, and which unit lies inside which.
//!
//! - A unit is a record that is not kept and not a pair whose change is only in its children.
//!   An added node that is also the new side of a moved or a copied node is no unit of its
//!   own: the move shows it.
//! - The statements of a unit: for a changed pair, the statements that make or remove its own
//!   tokens (the tokens outside its child elements); for a moved or a copied node, also the
//!   statement that carries it; else the statements of the record.
//! - A unit lies inside a different unit when an element of the other unit is an ancestor of
//!   its first element on the same side.

use std::collections::{BTreeMap, BTreeSet};

use crate::pairs::{At, Kind, Pairs, Record};
use crate::trace::{Carry, Prov};

/// An element of one side: true for the old side, the file, and the index.
pub(crate) type Side<'a> = (bool, &'a str, usize);

/// The units of the view.
pub(crate) struct Plan<'a> {
    /// For each record: its statements, or `None` when the view does not show it.
    pub(crate) stmts: Vec<Option<BTreeSet<usize>>>,
    /// For each record: the ancestors of its first element.
    chains: Vec<Vec<Side<'a>>>,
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
                    || (record.kind == Kind::Changed && !record.own)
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
            chains: pairs.records.iter().map(|record| Plan::chain(pairs, record)).collect(),
            els: pairs.records.iter().map(Plan::els_of).collect(),
            by_stmt,
        }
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
            .filter(|k| oe.at_tok(*k) == Some(*o))
            .filter_map(|k| pairs.map.deleters[ofile].0[k]);
        let made = (ne.list[*n].lo..ne.list[*n].hi)
            .filter(|k| ne.at_tok(*k) == Some(*n))
            .filter_map(|k| match pairs.map.toks[nfile].0[k] {
                Prov::Made(stmt) if stmt != 0 => Some(stmt),
                _ => None,
            });
        let own: BTreeSet<usize> = removed.chain(made).collect();
        if own.is_empty() { stmts } else { own }
    }

    fn chain(pairs: &'a Pairs, record: &'a Record) -> Vec<Side<'a>> {
        let (old, (file, i)) = match record.new.first() {
            Some(at) => (false, at),
            None => (true, &record.old[0]),
        };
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
        j != i && self.chains[j].iter().any(|side| self.els[i].contains(side))
    }

    /// The units of a statement that no other unit of it holds.
    pub(crate) fn roots(&self, stmt: usize) -> Vec<usize> {
        let units = self.by_stmt.get(&stmt).map_or(&[][..], Vec::as_slice);
        units.iter().filter(|j| !units.iter().any(|i| self.inside(**j, *i))).copied().collect()
    }

    /// The shown units inside unit `i`.
    pub(crate) fn inner(&self, i: usize) -> Vec<usize> {
        (0..self.stmts.len()).filter(|j| self.stmts[*j].is_some() && self.inside(*j, i)).collect()
    }
}
