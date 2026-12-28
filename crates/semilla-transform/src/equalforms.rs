//! The finer forms of a statement with units of equal elements (the rule of `coarse.rs`): the
//! trials of `slots.rs` check them on the trees, and the answer prints the accepted one.
//!
//! The definition: an equal element of a unit is code that the statement writes again. A form
//! that the check can accept in place of the statement keeps each equal element with a hole
//! (`$keepN` on the two sides), or says only the parts between the equal elements (a
//! statement for each run). A hole goes at the place of the equal element in the text of the
//! statement: the text of the element occurs in the site of the statement on each side, and
//! the element is the k-th occurrence there; when the side of the statement holds the text as
//! many times as the site, the hole takes its k-th occurrence. A form is finer only when it
//! writes fewer old tokens again than the statement (see `Finer::rewritten`).

use semilla_syntax::lang::Lang;

use std::collections::BTreeSet;

use crate::coarse::Finer;
use crate::pairs::{At, Coarse, Pairs};
use crate::trace::Prov;

/// An old token range and a new token range.
type Ranges = ((usize, usize), (usize, usize));

/// The place of an equal element in the site of its statement: its text, and on each side
/// its index among the occurrences of that text in the site and the count of them.
struct Occurrence {
    text: String,
    old: (usize, usize),
    new: (usize, usize),
}

impl Finer<'_> {
    /// The finer forms of one statement with units of equal elements, in the order of the
    /// count of the old tokens that they write again: for a statement with one unit, the
    /// statements of the runs between the equal elements (see `Finer::forms`), and the
    /// statement with a hole for each equal element. A scope in
    /// `held` holds the statement already and is no part of a form.
    pub(crate) fn equal_forms(pairs: &Pairs, units: &[&Coarse], (text, held): (&str, &[String])) -> Vec<String> {
        let places: Vec<Occurrence> = units
            .iter()
            .flat_map(|coarse| {
                let finer = Finer { pairs, coarse };
                coarse.equal.iter().filter_map(move |pair| finer.occurrence(pair)).collect::<Vec<_>>()
            })
            .collect();
        let holes = Finer::holes_at(text, &places);
        let runs = match units {
            [coarse] if Finer { pairs, coarse }.cross().is_none() && Finer { pairs, coarse }.inline().is_none() => {
                Finer { pairs, coarse }.forms(held)
            }
            _ => Vec::new(),
        };
        // On an equal count, a statement of a run (`doc fn x`, `remove { … }`) comes first.
        let mut all: Vec<String> = runs.into_iter().chain(holes).collect();
        let mut seen = BTreeSet::new();
        all.retain(|form| seen.insert(form.clone()));
        // A statement with no pattern (`replace fn f`) writes its whole node again.
        let file = units
            .iter()
            .flat_map(|unit| unit.old.iter().chain(&unit.new))
            .map(|(file, _)| file.as_str())
            .next();
        let lang = file.and_then(Lang::of_path).unwrap_or_default();
        let own = Finer::rewritten(text, lang);
        all.retain(|form| own == 0 || Finer::rewritten(form, lang) < own);
        all.sort_by_key(|form| Finer::rewritten(form, lang));
        all
    }

    /// The place of an equal pair in the site of its statement. The old site is the old range
    /// of the edit of the statement that holds the old element; the new site is the run of new
    /// tokens around the new element that the statement writes or that come from the old site.
    fn occurrence(&self, (o, n): &(At, At)) -> Option<Occurrence> {
        let (eo, en) = (&self.pairs.old_els[&o.0].list[o.1], &self.pairs.new_els[&n.0].list[n.1]);
        let (old_src, new_src) = (&self.pairs.map.old[&o.0], &self.pairs.map.new[&n.0]);
        if eo.hi <= eo.lo || Finer::show(&old_src.tokens, (eo.lo, eo.hi)) != Finer::show(&new_src.tokens, (en.lo, en.hi)) {
            return None;
        }
        let start = old_src.tokens.toks[eo.lo].start;
        let (site_start, site_end, _, _) = self
            .pairs
            .map
            .edits
            .get(&o.0)?
            .iter()
            .find(|edit| edit.2 == self.coarse.stmt && edit.0 <= start && old_src.tokens.toks[eo.hi - 1].end <= edit.1)?;
        let old_lo = old_src.tokens.toks.partition_point(|tok| tok.start < *site_start);
        let old_hi = old_src.tokens.toks.partition_point(|tok| tok.end <= *site_end);
        let ((eo, en), text) = Finer::grown((old_src, new_src), ((eo.lo, eo.hi), (en.lo, en.hi)), (old_lo, old_hi));
        let provs = &self.pairs.map.toks.get(&n.0)?.0;
        let inside = |k: &usize| match provs.get(*k) {
            Some(Prov::Made(stmt)) => *stmt == self.coarse.stmt,
            Some(Prov::Old { file, index, .. }) => *file == o.0 && (old_lo..old_hi).contains(index),
            _ => false,
        };
        let new_lo = (0..en.0).rev().take_while(|k| inside(k)).last().unwrap_or(en.0);
        let new_hi = (en.1..provs.len()).take_while(|k| inside(k)).last().map_or(en.1, |k| k + 1);
        let len = eo.1 - eo.0;
        let place = |src: &crate::source::Source, (lo, hi): (usize, usize), at: usize| {
            let starts: Vec<usize> = (lo..hi.saturating_sub(len - 1))
                .filter(|k| Finer::show(&src.tokens, (*k, k + len)) == text)
                .collect();
            Some((starts.iter().position(|k| *k == at)?, starts.len()))
        };
        Some(Occurrence {
            old: place(old_src, (old_lo, old_hi), eo.0)?,
            new: place(new_src, (new_lo, new_hi), en.0)?,
            text,
        })
    }

    /// The largest pair of nodes around an equal pair of token ranges whose tokens are equal on
    /// the two sides, with the old node inside the old site: a closure that stays whole keeps
    /// its parameter and its body in one hole. A list (of arguments, of parameters) is no such
    /// node: a hole holds an element. The two ranges and their text.
    fn grown((old, new): (&crate::source::Source, &crate::source::Source), (a, b): Ranges, site: (usize, usize)) -> (Ranges, String) {
        let range =
            |src: &crate::source::Source, node: &semilla_syntax::rs::SyntaxNode| src.tok_range(&semilla_syntax::rs::NodeOrToken::Node(node.clone()));
        let outer = |src: &crate::source::Source, (lo, hi): (usize, usize)| {
            let node = match src.covering(lo, hi) {
                semilla_syntax::rs::NodeOrToken::Node(node) => node,
                semilla_syntax::rs::NodeOrToken::Token(tok) => tok.parent()?,
            };
            node.ancestors()
                .filter(|up| !crate::source::Source::is_list(up))
                .map(|up| range(src, &up))
                .find(|up| *up != (lo, hi) && up.1 > up.0)
        };
        let step = |(a, b): ((usize, usize), (usize, usize))| {
            let (x, y) = (outer(old, a)?, outer(new, b)?);
            let equal = Finer::show(&old.tokens, x) == Finer::show(&new.tokens, y);
            (equal && site.0 <= x.0 && x.1 <= site.1).then_some((x, y))
        };
        let top = std::iter::successors(Some((a, b)), |pair| step(*pair)).last().unwrap_or((a, b));
        (top, Finer::show(&old.tokens, top.0))
    }

    /// The statement `text` with a hole for each equal element at its place (see
    /// [`Occurrence`]): the k-th occurrence of its text on each side when the side holds it as
    /// many times as the site, else the first occurrence when the two sides hold it equally
    /// often. `None` when no element gets a hole.
    fn holes_at(text: &str, places: &[Occurrence]) -> Option<String> {
        let (old, new) = Finer::sides(text)?;
        let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let starts = |side: &str, part: &str| -> Vec<usize> {
            side.match_indices(part)
                .map(|(at, _)| at)
                .filter(|at| {
                    // A text that starts or ends with a word character starts or ends a word.
                    let before = side[..*at].chars().next_back().filter(|_| part.starts_with(ident));
                    let after = side[at + part.len()..].chars().next().filter(|_| part.ends_with(ident));
                    !before.is_some_and(ident) && !after.is_some_and(ident)
                })
                .collect()
        };
        let pick = |all: &[usize], (k, count): (usize, usize), other: usize| match all.len() {
            len if len == count => all.get(k).copied(),
            len if len == other => all.first().copied(),
            _ => None,
        };
        let (old, new, count) = places.iter().fold((old.to_string(), new.to_string(), 0), |(old, new, count), place| {
            let (a, b) = (starts(&old, &place.text), starts(&new, &place.text));
            let at = pick(&a, place.old, b.len()).zip(pick(&b, place.new, a.len()));
            match at {
                Some((x, y)) => {
                    let hole = format!("$keep{}", count + 1);
                    let put = |side: &str, at: usize| format!("{}{hole}{}", &side[..at], &side[at + place.text.len()..]);
                    (put(&old, x), put(&new, y), count + 1)
                }
                None => (old, new, count),
            }
        });
        (count > 0).then(|| format!("{old}=>{new}"))
    }
}
