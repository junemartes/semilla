//! The rest of a new file that `add file "P"` adds when other statements also put code into
//! P: a `move` or a `copy` into P, an `add` at a place in P, a statement in `file "P" { … }`.
//!
//! The other statements run first. Then `add file "P"` adds each top-level element of the new
//! file that no other statement puts there, as an `add` with no anchor of that element would:
//! the element goes after the partner of its neighbor in the new tree. A moved item keeps its
//! inner edits, so a moved item with a false edit makes the file differ. The comments between two
//! elements, which belong to no element, go in at their place too. The same rule holds
//! for `remove file "P"`: the other statements move code out of P, and the file goes with the
//! rest.

use std::collections::BTreeSet;

use crate::edits::{Edit, Part};
use crate::eval::{Eval, Outcome};
use crate::neighbors::Elem;
use crate::pattern::Pattern;
use crate::place::Added;
use crate::scope::Place;
use crate::source::Source;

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
        let is_open = |(lo, hi): (usize, usize)| !taken.iter().any(|(a, b)| *a < hi && lo < *b);
        let (docs, elems): (Vec<Elem>, Vec<Elem>) = new.elems(&new.root).into_iter().partition(|elem| new.attrs_only(elem.lo, elem.hi));
        let docs = docs.iter().filter(|doc| is_open((doc.lo, doc.hi)));
        let comments = new.tokens.comments.iter().map(|comment| (comment.start, comment.end));
        let mut texts: Vec<(usize, usize)> = docs.map(|doc| new.tokens.bytes(doc.lo, doc.hi)).chain(comments).collect();
        let written: Vec<(usize, usize)> = taken
            .iter()
            .filter(|(lo, hi)| lo < hi)
            .map(|(lo, hi)| new.tokens.bytes(*lo, *hi))
            .collect();
        let moved = self.texts_of_moves(path);
        texts.retain(|(start, end)| {
            let text = Pattern::normal(&new.tokens.text[*start..*end]);
            !written.iter().any(|(a, b)| a <= start && end <= b) && !moved.iter().any(|other| other.contains(&text))
        });
        texts.sort_unstable();
        let between = self.between(id, (&place, new), (&elems, &texts));
        let ctx = [place];
        let parts: Vec<Vec<Edit>> = elems
            .iter()
            .filter(|elem| is_open((elem.lo, elem.hi)))
            .map(|elem| Added {
                place: 0,
                lo: elem.lo,
                hi: elem.hi,
            })
            .map(|added| self.add_found(id, &added, None, &ctx).map(|(edits, _)| edits))
            .collect::<Result<_, String>>()?;
        Ok(parts.into_iter().flatten().chain(between).collect())
    }

    /// The edits that add the comments and docs `texts` between the elements `elems` of a new
    /// file: an empty line parts such a text from the element below it, so it belongs to no
    /// element. A place where an other statement puts a comment gets none.
    fn between(&self, id: usize, (place, new): (&Place, &Source), (elems, texts): (&[Elem], &[(usize, usize)])) -> Vec<Edit> {
        let ends = std::iter::once(0).chain(elems.iter().map(|elem| new.trail(elem.hi, false)));
        let starts = elems.iter().map(|elem| (elem.lo, new.own_lead(elem.lo, elem.hi)));
        let starts = starts.chain(std::iter::once((new.tokens.toks.len(), new.tokens.text.len())));
        let is_put = |order: usize| self.edits.iter().any(|edit| edit.file == place.file && edit.order == Some(order));
        ends.zip(starts)
            .filter(|(_, (tok, _))| !is_put(Edit::comment_order(*tok)))
            .filter_map(|(lo, (tok, hi))| {
                let mut gap = texts.iter().filter(|(start, end)| lo <= *start && *end <= hi);
                let (start, first_end) = gap.next()?;
                let end = gap.next_back().map_or(*first_end, |(_, end)| *end);
                let text = format!("\n{}\n\n", &new.tokens.text[*start..end]);
                Some(Eval::insert(place, 0, (vec![Part::Text(text)], Some(Edit::comment_order(tok)), None), id))
            })
            .collect()
    }

    /// The texts that statements write into the code that a `move` or a `copy` takes to the new file
    /// `path`, each run of spaces as one space.
    fn texts_of_moves(&self, path: &str) -> Vec<String> {
        let arrivals = self.edits.iter().filter(|edit| edit.file == path).flat_map(|edit| &edit.parts);
        let taken: BTreeSet<usize> = arrivals
            .filter_map(|part| if let Part::Import(stmt) = part { Some(*stmt) } else { None })
            .collect();
        let sources = self.edits.iter().filter(|edit| taken.contains(&edit.stmt)).flat_map(|edit| {
            edit.parts.iter().filter_map(move |part| match part {
                Part::Export(start, end) | Part::Copy(start, end) => Some((edit, *start, *end)),
                _ => None,
            })
        });
        let inner = sources.flat_map(|(source, start, end)| {
            let place = self.file_place(&source.file);
            let first = place.map_or(start, |place| Eval::gap_start(self.old_src(&place), start));
            (self.edits.iter()).filter(move |edit| edit.stmt != source.stmt && edit.file == source.file && first <= edit.start && edit.end <= end)
        });
        let parts = inner.flat_map(|edit| &edit.parts);
        parts
            .filter_map(|part| {
                if let Part::Text(text) = part {
                    Some(Pattern::normal(text))
                } else {
                    None
                }
            })
            .collect()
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
