//! A pair under a different chain of parent items moves.
//!
//! The rule: the chain of parent items of an element is the list of the items around it (a
//! module, an impl, a trait, a function, each item of the grammar), from the outermost. A pair
//! of an old element and a new element has the same chain when the two lists have the same
//! length and each old item has the new item at the same index as its partner (a pair of one
//! old and one new element). Only such a pair is kept. A pair with a different chain (a
//! `wrap` into a new module, an unwrap of a module, a move of its parent item) is moved by
//! the statement that carries it, also when each token is equal: the definition path of the
//! node changes. Code that goes into a new block of one function keeps its chain.

use std::collections::{BTreeMap, BTreeSet};

use crate::pairs::{At, Kind, Pairs};
use crate::trace::Carry;

impl Pairs {
    /// Makes each kept or changed pair whose chain of parent items differs a moved pair.
    pub(crate) fn moved_chains(&mut self) {
        let partner: BTreeMap<At, At> = self
            .records
            .iter()
            .filter(|r| r.kind != Kind::Group && r.old.len() == 1 && r.new.len() == 1)
            .map(|r| (r.new[0].clone(), r.old[0].clone()))
            .collect();
        let found: Vec<(usize, BTreeSet<usize>)> = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r.kind, Kind::Kept | Kind::Changed) && r.old.len() == 1 && r.new.len() == 1)
            .filter(|(_, r)| !self.same_chain(&r.old[0], &r.new[0], &partner))
            .map(|(i, r)| (i, self.chain_carrier(&r.old[0], &r.new[0])))
            .collect();
        for (i, stmts) in found {
            let record = &mut self.records[i];
            record.changed = record.kind == Kind::Changed;
            record.kind = Kind::Moved;
            record.stmts.extend(stmts);
        }
    }

    /// True if old element `o` and new element `f` have the same chain of parent items.
    fn same_chain(&self, o: &At, f: &At, partner: &BTreeMap<At, At>) -> bool {
        let olds = Pairs::items_around(&self.old_els[&o.0], o.1);
        let news = Pairs::items_around(&self.new_els[&f.0], f.1);
        olds.len() == news.len()
            && olds
                .iter()
                .zip(&news)
                .all(|(a, b)| partner.get(&(f.0.clone(), *b)) == Some(&(o.0.clone(), *a)))
    }

    /// The items around element `i`, from the outermost.
    fn items_around(els: &crate::elems::Els, i: usize) -> Vec<usize> {
        let mut items: Vec<usize> = std::iter::successors(els.list[i].parent, |p| els.list[*p].parent)
            .filter(|p| els.list[*p].node.as_ref().is_some_and(crate::source::Source::is_item))
            .collect();
        items.reverse();
        items
    }

    /// The statement that carries old element `o` to new element `f`: the move of its first
    /// old token, else the smallest edit with a hole that holds it. With none, the statements
    /// of the unit name it.
    fn chain_carrier(&self, o: &At, f: &At) -> BTreeSet<usize> {
        match self.carry(f) {
            Some(Carry::Move(stmt)) => BTreeSet::from([stmt]),
            _ => self.hole_stmt(o).into_iter().collect(),
        }
    }
}
