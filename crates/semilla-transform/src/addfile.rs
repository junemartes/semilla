//! The rest of a new file that `add file "P"` adds when other statements also put code into
//! P: a `move` or a `copy` into P, an `add` at a place in P, a statement in `file "P" { … }`.
//!
//! The other statements run first. Then `add file "P"` adds each top-level element of the new
//! file that no other statement puts there, as an `add` with no anchor of that element would:
//! the element goes after the partner of its neighbor in the new tree. A moved item keeps its
//! inner edits, so a moved item with a false edit makes the file differ. The same rule holds
//! for `remove file "P"`: the other statements move code out of P, and the file goes with the
//! rest.

use crate::edits::Edit;
use crate::eval::{Eval, Outcome};
use crate::place::Added;

impl Eval<'_> {
    /// Adds the rest of each new file that an `add file` with no body names while other
    /// statements fill it. A part that cannot go to its place makes the `add file` false.
    pub(crate) fn fill_files(&mut self) {
        for (id, path) in std::mem::take(&mut self.fills) {
            match self.rest_of_file(id, &path) {
                Ok(edits) => self.edits.extend(edits),
                Err(message) => self
                    .results
                    .iter_mut()
                    .filter(|result| result.id == id)
                    .for_each(|result| result.outcome = Outcome::Fail(format!("a part of the new file: {message}"))),
            }
        }
    }

    /// The edits that add each top-level element of the new file `path` that no other
    /// statement puts there.
    fn rest_of_file(&mut self, id: usize, path: &str) -> Result<Vec<Edit>, String> {
        let place = self.file_place(path).ok_or_else(|| format!("no source file \"{path}\""))?;
        let new = self.new_src(&place).ok_or_else(|| format!("the new tree has no file \"{path}\""))?;
        let taken = self.taken_in(path);
        let open: Vec<Added> = new
            .elems(&new.root)
            .iter()
            .filter(|elem| !taken.iter().any(|(lo, hi)| *lo < elem.hi && elem.lo < *hi))
            .map(|elem| Added {
                place: 0,
                lo: elem.lo,
                hi: elem.hi,
            })
            .collect();
        let ctx = [place];
        open.iter()
            .map(|added| self.add_found(id, added, None, &ctx).map(|(edits, _)| edits))
            .collect::<Result<Vec<Vec<Edit>>, String>>()
            .map(|parts| parts.concat())
    }

    /// The token ranges of the new file `path` that other statements fill: the new place of
    /// each node that moves into the file, the node of each `add` and `copy`, and the place
    /// in the new tree that orders each other insertion.
    fn taken_in(&self, path: &str) -> Vec<(usize, usize)> {
        let made = (self.made.iter())
            .filter(|place| place.new_file == path)
            .filter_map(|place| place.new.map(|scope| (scope.lo, scope.hi)));
        let edits = self.edits.iter().filter(|edit| edit.file == path && edit.start == edit.end);
        let origins = edits.clone().filter_map(|edit| edit.origin.as_ref().map(|origin| (origin.lo, origin.hi)));
        // A node order is odd (`Edit::node_order`): it names the first token of the node.
        let orders = edits
            .filter_map(|edit| edit.order)
            .filter(|order| order % 2 == 1)
            .map(|order| (order / 2, order / 2 + 1));
        made.chain(origins).chain(orders).collect()
    }
}
