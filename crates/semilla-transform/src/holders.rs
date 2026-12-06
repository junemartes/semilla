//! The element that holds a token, for the kind of a change.
//!
//! - A SEPARATOR goes and comes with its list element. A `,` of a list that goes (an old `,` with no image, or with an image that a move carries) or comes (a new
//!   `,` that a statement makes, that a move or a copy carries, or a trailing `,` that the result
//!   does not have) is a part of the element next to it that also goes or comes and whose
//!   lines hold no token of a different element: the element before it, else the element after
//!   it. A `,` next to an element on a line with code that stays (`f(a: u8, b: u8)`) stays a
//!   token of the list: the line is a changed line, not a new or a removed line.
//! - Each other token is a part of the innermost element that holds it (`Els::at_tok`).
//!
//! Each reader that decides the kind of a change asks this rule: the own change of a pair, the
//! statements of a unit of the view, the lines that a unit holds whole, and the kind of the
//! unit of a changed line in the measure. So a statement that removes (adds, moves) whole list
//! elements and their separators removes (adds, moves) whole nodes, and their parent pair has
//! no change of its own in the view. The pairs that a statement changes (the judgment, the check
//! answers) are a different answer: a pair that holds a list that gets or loses an element is
//! changed (see `stated.rs`).

use crate::pairs::Pairs;
use crate::trace::{Carry, Prov};

impl Pairs {
    /// The element that holds token `tok` of one side (true for old) for the kind of a change.
    pub(crate) fn holder(&self, old: bool, file: &str, tok: usize) -> Option<usize> {
        let (els, src) = if old {
            (&self.old_els[file], &self.map.old[file])
        } else {
            (&self.new_els[file], &self.map.new[file])
        };
        let parent = els.at_tok(tok);
        if src.tokens.toks[tok].text != "," || !self.travels(old, file, tok) {
            return parent;
        }
        let toks = &src.tokens;
        // The lines of the element hold no token of a different element: only its tokens and
        // separators start there.
        let whole = |(lo, hi): (usize, usize)| {
            let (first, last) = (toks.line(toks.toks[lo].start), toks.line(toks.toks[hi - 1].start));
            (toks.line_toks(first).start..toks.line_toks(last).end).all(|k| (lo..hi).contains(&k) || toks.toks[k].text == ",")
        };
        let goes = |child: &usize| {
            let el = &els.list[*child];
            self.travels(old, file, el.lo) && whole((el.lo, el.hi))
        };
        let before = tok
            .checked_sub(1)
            .and_then(|k| els.child_at(k, parent))
            .filter(|child| els.list[*child].hi == tok);
        let after = els.child_at(tok + 1, parent).filter(|child| els.list[*child].lo == tok + 1);
        before.filter(goes).or_else(|| after.filter(goes)).or(parent)
    }

    /// True when a token goes (old: no image, or an image that a move carries) or comes (new:
    /// a statement makes it, a move or a copy carries it, or it is a trailing `,` that the
    /// result does not have).
    fn travels(&self, old: bool, file: &str, tok: usize) -> bool {
        if !old {
            return !matches!(self.source(file, tok), Prov::Old { carry: Carry::None, .. });
        }
        self.map.images[file].0[tok]
            .as_ref()
            .is_none_or(|(nfile, n)| matches!(self.source(nfile, *n), Prov::Old { carry: Carry::Move(_), .. }))
    }

    /// The source of a new token: for a trailing `,` that the compare does not count, the
    /// source of the trailing `,` of the result at its place (see `Free::kept`).
    fn source(&self, file: &str, tok: usize) -> Prov {
        match &self.map.toks[file].0[tok] {
            Prov::Free => (self.map.free.get(file).and_then(|free| free.kept.get(&tok)).cloned()).unwrap_or(Prov::Free),
            prov => prov.clone(),
        }
    }
}
