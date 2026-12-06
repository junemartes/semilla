//! One old element and one new element where one holds the other whole: the finer form of a
//! coarse unit writes such a pair as a `wrap` (or a `replace` with a hole), not as a removed
//! and an added element.

use crate::coarse::Finer;
use crate::pairs::{At, Pairs};
use crate::trace::Prov;
use semilla_syntax::rs::SyntaxNode;

/// An old element and a new element of one unit where one holds the other whole.
#[derive(Clone, Debug)]
pub(crate) struct Inside {
    pub(crate) old: At,
    pub(crate) new: At,
    /// True when the new element holds the old element (a wrap); false for the reverse.
    pub(crate) wraps: bool,
    /// The token range of the smaller element inside the larger element.
    pub(crate) range: (usize, usize),
}

impl Pairs {
    /// The pairs of one element with one element in a unit whose sides have unequal counts:
    /// each element is in at most one pair, in the order of the two sides.
    pub(crate) fn insides(&self, old: &[At], new: &[At]) -> Vec<Inside> {
        self.insides_of((old, new), false)
    }

    /// The pairs of `insides`; with `held` true a hole can keep the node (see `nested`).
    fn insides_of(&self, (old, new): (&[At], &[At]), held: bool) -> Vec<Inside> {
        if old.len() == new.len() {
            return Vec::new();
        }
        new.iter().fold(Vec::new(), |mut found: Vec<Inside>, n| {
            let after = found
                .last()
                .map_or(0, |last| old.iter().position(|o| *o == last.old).map_or(0, |at| at + 1));
            if let Some(hit) = old[after..].iter().find_map(|o| self.nested(o, n, held)) {
                found.push(hit);
            }
            found
        })
    }

    /// The pair of `o` and `n` when one holds the other whole as a smaller node: with `held`
    /// false, the statement writes the new tokens of that node and no hole keeps them; with
    /// `held` true, a hole of the statement can keep them too.
    fn nested(&self, o: &At, n: &At, held: bool) -> Option<Inside> {
        let (a, b) = (&self.old_els[&o.0].list[o.1], &self.new_els[&n.0].list[n.1]);
        // The two elements are in lists of one kind: a parameter and a statement of one fn are
        // children of one element, but no parameter becomes a statement.
        let list = |el: &crate::elems::El| el.node.as_ref().and_then(SyntaxNode::parent).map(|list| list.kind());
        if list(a).is_none() || list(a) != list(b) {
            return None;
        }
        let (ta, tb) = (&self.map.old[&o.0], &self.map.new[&n.0]);
        let provs = &self.map.toks[&n.0].0;
        let made = |lo: usize, hi: usize| provs[lo..hi].iter().all(|prov| matches!(prov, Prov::Made(_)));
        let size = |lo: usize, hi: usize| hi - lo;
        let wraps = size(a.lo, a.hi) < size(b.lo, b.hi);
        let (big, big_src, small, small_src) = if wraps { (b, tb, a, ta) } else { (a, ta, b, tb) };
        let want = small.hi - small.lo;
        let equal = |at: usize| (0..want).all(|k| big_src.tokens.toks[at + k].text == small_src.tokens.toks[small.lo + k].text);
        let at = (big.lo..big.hi).find(|at| {
            *at + want <= big.hi
                && (*at, *at + want) != (big.lo, big.hi)
                && big_src.nodes_at(*at).iter().any(|(end, _)| *end == *at + want)
                && equal(*at)
        })?;
        let range = (at, at + want);
        let written = if wraps { made(at, at + want) } else { made(b.lo, b.hi) };
        let stated = held || (written && !self.carries(o, n));
        stated.then(|| Inside {
            old: o.clone(),
            new: n.clone(),
            wraps,
            range,
        })
    }
}

impl Finer<'_> {
    /// The statements of a run of old elements and a run of new elements with the pairs `ins`:
    /// a `wrap` (or a `replace`) for each pair, an `add` for each other new element with the
    /// old element of the nearest pair as its anchor, a `remove` for each other old element.
    pub(crate) fn split_run(&self, (old, new): (&[At], &[At]), ins: &[Inside]) -> String {
        let at_new = |n: &At| new.iter().position(|x| x == n);
        let one = |at: &At| std::slice::from_ref(at).to_vec();
        let news = new.iter().map(|n| match ins.iter().find(|inside| inside.new == *n) {
            Some(inside) if inside.wraps => format!("wrap {{ {} }} => {{ {} }}\n", self.pattern(&one(&inside.old), true), self.around(inside)),
            Some(inside) => format!("replace {{ {} }} => {{ $e }}\n", self.kept_hole(inside)),
            None => {
                let k = at_new(n).unwrap_or(0);
                let before = ins.iter().rev().find(|inside| at_new(&inside.new).is_some_and(|j| j < k));
                let (word, anchor) = before.map_or_else(|| ("before", ins.first()), |inside| ("after", Some(inside)));
                let anchor = anchor.map_or_else(String::new, |inside| format!(" {word} {{ {} }}", self.pattern(&one(&inside.old), true)));
                format!("add {{ {} }}{anchor}\n", self.pattern(&one(n), false))
            }
        });
        let olds = old
            .iter()
            .filter(|o| !ins.iter().any(|inside| inside.old == **o))
            .map(|o| format!("remove {{ {} }}\n", self.pattern(&one(o), true)));
        news.chain(olds).collect()
    }

    /// The old element of a pair whose new element is a node of it, with the hole `$e` in
    /// place of that node: the finer form keeps the node, it never writes it again.
    fn kept_hole(&self, inside: &Inside) -> String {
        let (file, o) = &inside.old;
        let el = &self.pairs.old_els[file].list[*o];
        let tokens = &self.pairs.map.old[file].tokens;
        let head = Finer::show(tokens, (el.lo, inside.range.0));
        let tail = Finer::show(tokens, (inside.range.1, el.hi));
        // A space goes next to the hole where the old text of the element has one.
        let gap = |at: usize| {
            if at > el.lo && at < el.hi && tokens.toks[at - 1].end < tokens.toks[at].start {
                " "
            } else {
                ""
            }
        };
        format!("{head}{}$e{}{tail}", gap(inside.range.0), gap(inside.range.1))
    }

    /// The new element of a wrap with `…` in place of the old element inside it.
    fn around(&self, inside: &Inside) -> String {
        let (file, n) = &inside.new;
        let el = &self.pairs.new_els[file].list[*n];
        let tokens = &self.pairs.map.new[file].tokens;
        let head = Finer::show(tokens, (el.lo, inside.range.0));
        let tail = Finer::show(tokens, (inside.range.1, el.hi));
        format!("{head} … {tail}").trim().to_string()
    }
}
