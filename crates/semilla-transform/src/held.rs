//! Old code that a statement puts into new code of its own.
//!
//! The definition: a new element whose tokens are all old tokens of one old syntax node, in
//! order, that no statement carries (the `…` of the NEW of a `wrap`, a hole `$x` of a
//! `replace`), is that old node at a new place. When the old node is no list element (an
//! expression inside a `let`, an argument of a call), the pair still has an old side: the old
//! node is an element of the old side for this pair only, and the pair is `moved` by the
//! statement of the smallest edit whose hole holds the old node. Its tokens are equal, so it
//! is never `changed`. The code that the statement writes around it, and a written copy of the
//! old code, are new code.
//!
//! The same holds with the two sides swapped: an old element whose tokens all have images, in
//! order, in one new syntax node that no statement carries (a hole `$m` that keeps a name of a
//! `use` group in a path), is not removed. When the new node is no list element, it is an
//! element of the new side for this pair only, and the pair is `moved` by the statement of the
//! smallest edit whose hole holds the old element.

use semilla_syntax::rs::{NodeOrToken, SyntaxNode};

use crate::elems::{El, Els};
use crate::pairs::{At, Kind, Pairs};
use crate::trace::{Carry, Prov};

/// The old file and the token range of held old code.
type Held = (String, (usize, usize));

impl Pairs {
    /// Each added unit whose new element is held old code becomes a moved pair with its old
    /// node.
    pub(crate) fn held_nodes(&mut self) {
        let found: Vec<(usize, Held)> = (self.records.iter().enumerate())
            .filter(|(_, record)| record.kind == Kind::Added && record.old.is_empty() && record.new.len() == 1)
            .filter_map(|(i, record)| Some((i, self.held_range(&record.new[0])?)))
            .collect();
        for (i, (file, range)) in found {
            let Some(o) = self.held_element(&file, range, true) else {
                continue;
            };
            let at = (file, o);
            let stmt = self.hole_stmt(&at);
            let record = &mut self.records[i];
            record.kind = Kind::Moved;
            record.old = vec![at];
            if let Some(stmt) = stmt {
                record.stmts = [stmt].into();
            }
        }
    }

    /// Each removed unit whose old element is held in new code becomes a moved pair with its
    /// new node.
    pub(crate) fn held_images(&mut self) {
        let found: Vec<(usize, Held)> = (self.records.iter().enumerate())
            .filter(|(_, record)| record.kind == Kind::Removed && record.new.is_empty() && record.old.len() == 1)
            .filter_map(|(i, record)| Some((i, self.image_range(&record.old[0])?)))
            .collect();
        for (i, (file, range)) in found {
            let Some(n) = self.held_element(&file, range, false) else {
                continue;
            };
            let at = (file, n);
            let paired = self.records.iter().any(|record| record.new.contains(&at));
            let stmt = self.hole_stmt(&self.records[i].old[0]);
            if paired || stmt.is_none() {
                continue;
            }
            let record = &mut self.records[i];
            record.kind = Kind::Moved;
            record.new = vec![at];
            record.stmts = stmt.into_iter().collect();
        }
    }

    /// The new file and token range of the images of an old element: each token has an image
    /// (a `,` at its end does not count), in order and with no gap, that no statement carries.
    fn image_range(&self, (file, o): &At) -> Option<Held> {
        let el = &self.old_els[file].list[*o];
        let toks = &self.map.old[file].tokens.toks;
        let hi = if el.hi > el.lo + 1 && toks[el.hi - 1].text == "," {
            el.hi - 1
        } else {
            el.hi
        };
        let images: Vec<&(String, usize)> = self.map.images[file].0[el.lo..hi].iter().map(Option::as_ref).collect::<Option<_>>()?;
        let (nfile, lo) = images.first()?;
        let free = |index: usize| matches!(self.map.toks[nfile].0[index], Prov::Old { carry: Carry::None, .. });
        let in_order = images
            .iter()
            .enumerate()
            .all(|(k, (f, index))| f == nfile && *index == lo + k && free(*index));
        in_order.then(|| (nfile.clone(), (*lo, lo + images.len())))
    }

    /// The old file and token range of a new element whose tokens are all old tokens of one
    /// file, in order and with no gap, that no statement carries.
    fn held_range(&self, (file, n): &At) -> Option<Held> {
        let el = &self.new_els[file].list[*n];
        let olds: Vec<(&String, usize)> = self.map.toks[file].0[el.lo..el.hi]
            .iter()
            .filter(|prov| !matches!(prov, Prov::Free))
            .map(|prov| match prov {
                Prov::Old {
                    file,
                    index,
                    carry: Carry::None,
                } => Some((file, *index)),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let (ofile, lo) = *olds.first()?;
        let in_order = olds.iter().enumerate().all(|(k, (f, index))| *f == ofile && *index == lo + k);
        in_order.then(|| (ofile.clone(), (lo, lo + olds.len())))
    }

    /// The index of an element for the node with token range `range` of the old side (`old`)
    /// or of the new side: a new element of that side when the node is no element. None when
    /// no node has the range exactly.
    fn held_element(&mut self, file: &str, (lo, hi): (usize, usize), old: bool) -> Option<usize> {
        let els = if old { self.old_els.get(file)? } else { self.new_els.get(file)? };
        if let Some(found) = els.list.iter().position(|el| el.lo == lo && el.hi == hi) {
            return Some(found);
        }
        let src = if old { &self.map.old[file] } else { &self.map.new[file] };
        let node: SyntaxNode = match src.covering(lo, hi) {
            NodeOrToken::Node(node) => node,
            NodeOrToken::Token(tok) => tok.parent()?,
        };
        let node = std::iter::successors(Some(node), SyntaxNode::parent).find(|up| src.tok_range(&NodeOrToken::Node(up.clone())) == (lo, hi))?;
        let element = NodeOrToken::Node(node.clone());
        let el = El {
            lo,
            hi,
            start: src.tokens.toks[lo].start,
            end: src.tokens.toks[hi - 1].end,
            parent: els.at_tok(lo),
            kind: node.kind(),
            label: Els::label(src, &element, (lo, hi)),
            list: node.parent().map_or(0, |up| usize::from(up.text_range().start())),
            node: Some(node),
        };
        let list = if old {
            &mut self.old_els.get_mut(file)?.list
        } else {
            &mut self.new_els.get_mut(file)?.list
        };
        list.push(el);
        Some(list.len() - 1)
    }
}
