//! The partner of an element at a different depth: code that goes into new code (a `wrap`, a
//! hole inside a new block), or code that leaves its block.
//!
//! The rule: the partner of an element is an element of the other side inside the linked
//! child that holds each image (or each source) of its tokens: the outermost one with equal
//! tokens, else the deepest one when it has the same kind and starts with the image of the
//! first token of the old element (the head of the node goes with it). The linked child is then
//! new code around the partner, and the pair is the element with its partner. A head that a
//! statement writes again gives no such partner: the linked child stays the pair.

use crate::pairs::{At, Kind, Pairs, Record};
use crate::trace::Prov;

impl Pairs {
    /// The partner of element `el` in `chain`: the elements of the other side that hold each
    /// image (`old`: `el` is old) or each source of `el`, from the outermost.
    pub(crate) fn depth_image(&self, el: &At, chain: Vec<At>, old: bool) -> Option<At> {
        let equal = |d: &At| if old { self.equal(el, d) } else { self.equal(d, el) };
        let deepest = chain
            .last()
            .filter(|d| if old { self.head_goes(el, d) } else { self.head_goes(d, el) })
            .cloned();
        chain.into_iter().find(equal).or(deepest)
    }

    /// True if new element `n` has the kind of old element `o` and starts with the image of
    /// the first token of `o`.
    fn head_goes(&self, (ofile, o): &At, (nfile, n): &At) -> bool {
        let (a, b) = (&self.old_els[ofile].list[*o], &self.new_els[nfile].list[*n]);
        let image = matches!(&self.map.toks[nfile].0[b.lo], Prov::Old { file, index, .. } if file == ofile && *index == a.lo);
        a.kind == b.kind && image
    }

    /// The record of old element `o` and its partner `f` at a different depth: moved by the
    /// statement of the hole. When its tokens differ, its children are paired the same way.
    pub(crate) fn held_at_depth(&mut self, o: At, f: At) {
        if self.equal(&o, &f) {
            self.held(o, f);
            return;
        }
        let mut stmts = self.stmts_of(std::slice::from_ref(&o), std::slice::from_ref(&f));
        stmts.extend(self.hole_stmt(&o));
        let mut record = Record::of(Kind::Moved, (vec![o.clone()], vec![f.clone()]), stmts);
        record.changed = true;
        record.own = self.own_change(&o, &f);
        self.records.push(record);
        self.relink(&o, &f);
    }
}
