//! One old element that becomes two or more new elements, or the reverse.
//!
//! The rule: in a unit of one statement whose two sides have unequal counts of elements, an
//! old element and a new element are one element when the tokens of one of them are a whole
//! syntax node inside the other, both are in lists of one kind, and the statement writes those
//! new tokens again. The other elements of the larger side are new code (or removed code):
//! each has its own statement, so the unit is coarse.

use std::fmt::Write as _;

use crate::coarse::{Budget, Checker, Finer, Spans};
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

impl Pairs {
    /// The rule for a part that stays in a hole: a changed pair of one element with one
    /// element, with the elements that its statement S writes or removes next to it in the
    /// same list, is a unit of S. When one old element and one new element of that unit are
    /// one element (one is a whole node inside the other; a hole of S can keep that node), the
    /// unit is coarse, as a unit of one statement is (`insides`): `rewrite { $x.normalized() }
    /// => { $x.data.sort(); $x }` keeps `v` of `v.normalized()` and writes a new statement.
    pub(crate) fn held_insides(&mut self) {
        let changed: Vec<(At, At, std::collections::BTreeSet<usize>)> = self
            .records
            .iter()
            .filter(|r| r.kind == crate::pairs::Kind::Changed && r.old.len() == 1 && r.new.len() == 1)
            .map(|r| (r.old[0].clone(), r.new[0].clone(), r.stmts.clone()))
            .collect();
        let found: Vec<crate::pairs::Coarse> = changed
            .into_iter()
            .filter_map(|(o, n, stmts)| {
                let sibling = |(file, i): &At, at: &At, old: bool| {
                    let els = if old { &self.old_els[file] } else { &self.new_els[file] };
                    *file == at.0 && i != &at.1 && {
                        let (el, other) = (&els.list[*i], &els.list[at.1]);
                        el.parent == other.parent && el.list == other.list
                    }
                };
                let of = |kind: crate::pairs::Kind, old: bool| -> Vec<(usize, At)> {
                    self.records
                        .iter()
                        .filter(|r| r.kind == kind)
                        .flat_map(|r| {
                            let side = if old { &r.old } else { &r.new };
                            r.stmts
                                .iter()
                                .filter(|s| stmts.contains(s))
                                .flat_map(move |s| side.iter().map(move |at| (*s, at.clone())))
                        })
                        .filter(|(_, at)| sibling(at, if old { &o } else { &n }, old))
                        .collect()
                };
                let (added, removed) = (of(crate::pairs::Kind::Added, false), of(crate::pairs::Kind::Removed, true));
                let stmt = added.first().or(removed.first())?.0;
                let mut new: Vec<At> = added
                    .iter()
                    .filter(|(s, _)| *s == stmt)
                    .map(|(_, at)| at.clone())
                    .chain([n.clone()])
                    .collect();
                let mut old: Vec<At> = removed
                    .iter()
                    .filter(|(s, _)| *s == stmt)
                    .map(|(_, at)| at.clone())
                    .chain([o.clone()])
                    .collect();
                new.sort_by_key(|at| at.1);
                old.sort_by_key(|at| at.1);
                let inside = self.insides_of((&old, &new), true);
                (!inside.is_empty()).then(|| crate::pairs::Coarse {
                    stmt,
                    old,
                    new,
                    equal: Vec::new(),
                    unique: false,
                    inside,
                    slot: None,
                })
            })
            .collect();
        self.coarse.extend(found);
    }
}

impl Checker<'_> {
    /// The message of a coarse unit whose old element and new element are one element, one
    /// inside the other: the pairs, and the finer form when the check accepts it.
    pub(crate) fn inside_message(&self, finer: &Finer, (spans, budget): (&Spans, &Budget)) -> String {
        let (pairs, coarse) = (finer.pairs, finer.coarse);
        let mut text = format!(
            "it pairs {} old element(s) ({}) with {} new element(s) ({}), and {} of them are one element on the two sides, one inside the other:",
            coarse.old.len(),
            pairs.side(&coarse.old, true),
            coarse.new.len(),
            pairs.side(&coarse.new, false),
            coarse.inside.len()
        );
        coarse.inside.iter().for_each(|inside| {
            let _ = write!(text, "\n        one element: {}", finer.one(inside));
        });
        let span = spans.get(&coarse.stmt).copied();
        let form = span
            .map(|span| (span, finer.split()))
            .filter(|(span, form)| budget.take() && self.accepts_edits(&[(*span, form.clone())]).is_none());
        match form {
            Some((_, form)) => {
                let _ = write!(
                    text,
                    "\n      a finer form (the check accepts it in place of this statement):\n{}",
                    Finer::indent(&form)
                );
            }
            None => text.push_str(
                "\n      no finer form that the check accepts in place of this statement; say the element that stays with `wrap { OLD } => { NEW … }` (when the old element leaves a larger one: a hole for the part that stays), each other new element with `add { … } after { … }`, and each other old element with `remove`",
            ),
        }
        text
    }
}

impl Finer<'_> {
    /// The old line, the new line, and the tokens of the two elements of one pair.
    fn one(&self, inside: &Inside) -> String {
        let ((ofile, o), (nfile, n)) = (&inside.old, &inside.new);
        let (a, b) = (&self.pairs.old_els[ofile].list[*o], &self.pairs.new_els[nfile].list[*n]);
        let (ta, tb) = (&self.pairs.map.old[ofile].tokens, &self.pairs.map.new[nfile].tokens);
        let line = |tokens: &crate::lex::Tokens, lo: usize| tokens.line(tokens.toks[lo].start);
        let (old, new) = (format!("`{}`", ta.short(a.lo, a.hi, 10)), format!("`{}`", tb.short(b.lo, b.hi, 10)));
        let (inner, outer) = if inside.wraps { ("old", "new") } else { ("new", "old") };
        format!(
            "old line {} {old} and new line {} {new}: the {inner} element is a node of the {outer} element",
            line(ta, a.lo),
            line(tb, b.lo)
        )
    }

    /// The finer form of the unit, in the scope of the item of the old run.
    fn split(&self) -> String {
        let body = self.split_run((&self.coarse.old, &self.coarse.new), &self.coarse.inside);
        match self.scope() {
            Some(scope) => format!("{scope} {{\n{}}}\n", Finer::indent(&body)),
            None => body,
        }
    }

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
        let head = Finer::show(tokens, (el.lo, inside.range.0), true);
        let tail = Finer::show(tokens, (inside.range.1, el.hi), true);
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
        let head = Finer::show(tokens, (el.lo, inside.range.0), false);
        let tail = Finer::show(tokens, (inside.range.1, el.hi), false);
        format!("{head} … {tail}").trim().to_string()
    }
}
