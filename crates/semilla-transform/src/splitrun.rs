//! The answer for a moved run that a new node splits in the new tree.

use crate::eval::Eval;
use crate::ops::Side;
use crate::scope::Place;
use crate::source::Source;

impl Eval<'_> {
    /// The text of the answer when the new tree has the first element and the last element of
    /// a moved run of list elements (old tokens `lo..hi`) in one list of the target, with a
    /// different element between them: the new line of the first element that the old run does
    /// not have there.
    pub(crate) fn split_run(&self, target: &Place, (src, (lo, hi)): (&Source, (usize, usize))) -> Option<String> {
        let (new, scope) = self.src(target, Side::New)?;
        let list = src.list_of(lo, hi)?;
        let olds: Vec<(usize, usize)> = src
            .elems(&list)
            .iter()
            .filter(|el| lo <= el.lo && el.hi <= hi)
            .map(|el| (el.lo, el.hi))
            .collect();
        let kind = |(a, b): (usize, usize)| src.nodes_at(a).iter().rfind(|(end, _)| *end == b).map(|(_, kind)| *kind);
        let (head, tail) = (*olds.first()?, *olds.last()?);
        let (a, _) = Eval::twin((src, (head.0, head.1, kind(head)?)), new, &scope)?;
        let (_, b) = Eval::twin((src, (tail.0, tail.1, kind(tail)?)), new, &scope)?;
        let news = new.elems(&new.list_of(a, b)?);
        let texts = |source: &Source, (lo, hi): (usize, usize)| source.tokens.toks[lo..hi].iter().map(|tok| tok.text.clone()).collect::<Vec<_>>();
        let split = news
            .iter()
            .filter(|el| a <= el.lo && el.hi <= b)
            .zip(&olds)
            .find(|(el, old)| texts(new, (el.lo, el.hi)) != texts(src, **old))?
            .0;
        let line = new.tokens.line(new.tokens.toks[split.lo].start);
        Some(format!(
            "the run is split at new line {line} (`{}`): each part needs its own `move`",
            new.tokens.short(split.lo, split.hi, 6)
        ))
    }
}
