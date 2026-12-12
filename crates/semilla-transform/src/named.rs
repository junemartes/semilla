//! The statements of each pair. A pair that is not kept names each statement that writes,
//! removes, or carries a token of it: the statement that removes, adds, moves, changes, or
//! copies the unit. The number 0 is no statement.

use std::collections::BTreeSet;

use crate::pairs::{At, Kind, Pairs, Record};
use crate::trace::{Carry, Prov};

impl Pairs {
    /// The smallest new element holding the images of the source. When a move
    /// carries the whole source, an inner move can send a child to another
    /// helper. Its tokens locate the child, so exclude them from the parent.
    fn image_of(&self, (file, o): &At, carry: Option<Carry>) -> Option<At> {
        let el = &self.old_els[file].list[*o];
        let whole = matches!(carry, Some(Carry::Move(id)) if self.hole_holds(file, *o, |stmt| stmt == id));
        let belongs = |(target, index): &&(String, usize)| {
            !whole || !matches!(self.map.toks[target].0[*index], Prov::Old { carry: other @ Carry::Move(_), .. } if Some(other) != carry)
        };
        let images: Vec<_> = self.map.images[file].0[el.lo..el.hi].iter().flatten().filter(belongs).collect();
        let (nfile, first) = images.first()?;
        let news = &self.new_els[nfile];
        let holds = |d: &usize| {
            images
                .iter()
                .all(|(f, tok)| f == nfile && news.list[*d].lo <= *tok && *tok < news.list[*d].hi)
        };
        std::iter::successors(news.at_tok(*first), |i| news.list[*i].parent)
            .find(holds)
            .map(|d| (nfile.clone(), d))
    }

    /// True if new element `n` is the new side of the old element that holds its old tokens:
    /// that old element is the smallest one that holds each old token of `n`, and `n` is the
    /// smallest new element that holds its images under the same move. A statement may write the first
    /// token of `n` (an inner `rewrite` of a moved statement). New code around old code holds
    /// the image of the old element in a child, so it is no such element.
    pub(crate) fn is_image(&self, n: &At) -> bool {
        self.source_of(n).and_then(|o| self.image_of(&o, self.carry(n))).as_ref() == Some(n)
    }

    /// Gives each pair that is not kept at least one statement. A pair names the statements
    /// of its own edit. A pair with none of them names each statement that writes, removes,
    /// or carries a token of it or of a plain comment in it, else each statement whose edit
    /// meets its old side. An added element also names each statement that carries
    /// code into it (the extract whose run fills the body of a new fn).
    pub(crate) fn name_statements(&mut self) {
        let named: Vec<BTreeSet<usize>> = self.records.iter().map(|record| self.named(record)).collect();
        self.records.iter_mut().zip(named).for_each(|(record, stmts)| record.stmts = stmts);
    }

    fn named(&self, record: &Record) -> BTreeSet<usize> {
        let mut stmts = record.stmts.clone();
        stmts.remove(&0);
        if record.kind == Kind::Added || (stmts.is_empty() && record.kind != Kind::Kept) {
            stmts.extend(self.stmts_of(&record.old, &record.new));
            stmts.extend(record.new.iter().flat_map(|n| self.carriers_new(n)));
            stmts.extend(record.old.iter().flat_map(|o| self.carriers_old(o)));
            stmts.extend(record.old.iter().flat_map(|o| self.comments_old(o)));
            stmts.extend(record.new.iter().flat_map(|n| self.comments_new(n)));
            stmts.remove(&0);
        }
        if stmts.is_empty() && record.kind != Kind::Kept {
            stmts.extend(record.old.iter().flat_map(|o| self.edits_over(o)));
        }
        stmts
    }

    /// The statements of the edits whose old range meets old element `o`: a pair whose
    /// tokens only change their order (a `replace` that swaps two holes) has its statement
    /// there.
    fn edits_over(&self, (file, o): &At) -> BTreeSet<usize> {
        let el = &self.old_els[file].list[*o];
        let edits = self.map.edits.get(file).map_or(&[][..], Vec::as_slice);
        edits
            .iter()
            .filter(|(start, end, _, _)| *start < el.end && el.start < *end)
            .map(|(_, _, stmt, _)| *stmt)
            .collect()
    }

    /// The statements that carry a token of new element `n` to its place.
    fn carriers_new(&self, (file, n): &At) -> BTreeSet<usize> {
        let el = &self.new_els[file].list[*n];
        self.map.toks[file].0[el.lo..el.hi].iter().filter_map(Pairs::carrier).collect()
    }

    /// The statements that carry a token of old element `o` to a new place.
    fn carriers_old(&self, (file, o): &At) -> BTreeSet<usize> {
        let el = &self.old_els[file].list[*o];
        self.map.images[file].0[el.lo..el.hi]
            .iter()
            .flatten()
            .filter_map(|(nfile, tok)| Pairs::carrier(&self.map.toks[nfile].0[*tok]))
            .collect()
    }

    /// The statements that remove a plain comment unit of old element `o`.
    fn comments_old(&self, (file, o): &At) -> BTreeSet<usize> {
        let el = &self.old_els[file].list[*o];
        let units = self.map.old[file].tokens.comment_units();
        units
            .iter()
            .zip(&self.map.deleters[file].1)
            .filter(|((start, _), _)| el.start <= *start && *start < el.end)
            .filter_map(|(_, stmt)| *stmt)
            .collect()
    }

    /// The statements that write a plain comment unit of new element `n`.
    fn comments_new(&self, (file, n): &At) -> BTreeSet<usize> {
        let el = &self.new_els[file].list[*n];
        let units = self.map.new[file].tokens.comment_units();
        units
            .iter()
            .zip(&self.map.toks[file].1)
            .filter(|((start, _), _)| el.start <= *start && *start < el.end)
            .filter_map(|(_, prov)| match prov {
                Prov::Made(stmt) => Some(*stmt),
                _ => None,
            })
            .collect()
    }
}
