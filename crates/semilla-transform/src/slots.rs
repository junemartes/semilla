//! A changed element that writes an equal child again.
//!
//! The rule: in an element that statement S changes (a pair of one old element and one new
//! element), the walk pairs the child nodes of an old node and of a new node by equal tokens
//! (the longest common run). Between two equal pairs, a gap of one old child and one new child
//! of one kind is walked in the same way, unless the child holds an element (the pairs of the
//! element say its parts). A gap where the count of the children that S edits differs on the
//! two sides (S adds a child or removes a child) makes S change the shape of the node. Then each
//! equal child of the node that S writes again (each of its tokens is a token of S) is COARSE
//! when it is in a slot: the pattern of a `let`, the pattern of an arm, a different pattern, a
//! type, an operand, or a condition. A statement on the child that is added or removed says the
//! edit, and the equal child stays.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, ast};

use crate::coarse::{Budget, Checker, Finer, Spans};
use crate::intent::Entry;
use crate::pairs::{At, Pairs};
use crate::trace::Prov;

/// A token range.
type Span = (usize, usize);

/// An equal child that a statement writes again in a node whose shape the statement changes.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    /// The name of the slot of the equal child.
    pub(crate) name: &'static str,
    /// The token ranges of each equal child that the statement writes again in the node, on
    /// the old side and on the new side; the first one is in the slot.
    pub(crate) kept: Vec<((usize, usize), (usize, usize))>,
    /// The token ranges of the gap that the statement edits, on the two sides.
    pub(crate) gap: ((usize, usize), (usize, usize)),
    /// The token ranges of the equal child before and after the gap, on the old side.
    pub(crate) around: (Option<Span>, Option<Span>),
    /// True when the old side of the gap is one node that a hole carries into the new side:
    /// then the gap is that old node and the new node around it.
    pub(crate) wraps: bool,
    /// The token ranges of the old node and of the new node of the walk.
    pub(crate) nodes: ((usize, usize), (usize, usize)),
}

/// One child node of a walk: its token range and its node.
struct Child {
    lo: usize,
    hi: usize,
    node: SyntaxNode,
}

/// The walk of one changed element.
struct Walk<'a> {
    pairs: &'a Pairs,
    old: &'a At,
    new: &'a At,
    stmt: usize,
    found: Vec<Slot>,
}

impl Pairs {
    /// The slots of each changed pair of one element with one element, for each statement that
    /// writes a token of the new element.
    pub(crate) fn slots(&mut self) {
        let changed: Vec<(At, At)> = self
            .records
            .iter()
            .filter(|r| r.kind == crate::pairs::Kind::Changed && r.own && r.old.len() == 1 && r.new.len() == 1)
            .map(|r| (r.old[0].clone(), r.new[0].clone()))
            .collect();
        let found: Vec<crate::pairs::Coarse> = changed
            .iter()
            .flat_map(|(o, n)| self.own_writers(n).into_iter().map(move |stmt| (o, n, stmt)))
            .filter_map(|(o, n, stmt)| {
                let mut walk = Walk {
                    pairs: self,
                    old: o,
                    new: n,
                    stmt,
                    found: Vec::new(),
                };
                let (a, b) = (self.old_els[&o.0].list[o.1].node.clone()?, self.new_els[&n.0].list[n.1].node.clone()?);
                if a.kind() != b.kind() {
                    return None;
                }
                walk.node(&a, &b);
                let slot = walk.found.into_iter().next()?;
                Some(crate::pairs::Coarse {
                    stmt,
                    old: vec![o.clone()],
                    new: vec![n.clone()],
                    equal: Vec::new(),
                    unique: false,
                    inside: Vec::new(),
                    slot: Some(slot),
                })
            })
            .collect();
        self.coarse.extend(found);
    }

    /// The statements that write a token of new element `n` outside its child elements.
    fn own_writers(&self, (file, n): &At) -> std::collections::BTreeSet<usize> {
        let (els, el) = (&self.new_els[file], &self.new_els[file].list[*n]);
        (el.lo..el.hi)
            .filter(|i| els.at_tok(*i) == Some(*n))
            .filter_map(|i| match self.map.toks[file].0[i] {
                Prov::Made(stmt) if stmt != 0 => Some(stmt),
                _ => None,
            })
            .collect()
    }
}

impl Walk<'_> {
    /// The child nodes of a node with at least one token.
    fn children(&self, node: &SyntaxNode, old: bool) -> Vec<Child> {
        let file = if old { &self.old.0 } else { &self.new.0 };
        let src = if old { &self.pairs.map.old[file] } else { &self.pairs.map.new[file] };
        node.children()
            .filter_map(|child| {
                let range = child.text_range();
                let (lo, hi) = src.tokens.range_of(range.start().into(), range.end().into());
                (hi > lo).then_some(Child { lo, hi, node: child })
            })
            .collect()
    }

    /// True if two children, each on its side (`true`: old), are of one kind and have equal
    /// tokens.
    fn alike(&self, (a, a_old): (&Child, bool), (b, b_old): (&Child, bool)) -> bool {
        let toks = |old: bool| {
            if old {
                &self.pairs.map.old[&self.old.0].tokens.toks
            } else {
                &self.pairs.map.new[&self.new.0].tokens.toks
            }
        };
        let (ta, tb) = (toks(a_old), toks(b_old));
        a.node.kind() == b.node.kind() && a.hi - a.lo == b.hi - b.lo && (a.lo..a.hi).zip(b.lo..b.hi).all(|(i, j)| ta[i].text == tb[j].text)
    }

    /// True if two children are of one kind and have equal tokens.
    fn equal(&self, a: &Child, b: &Child) -> bool {
        if a.node.kind() != b.node.kind() {
            return false;
        }
        let (ta, tb) = (&self.pairs.map.old[&self.old.0].tokens.toks, &self.pairs.map.new[&self.new.0].tokens.toks);
        a.hi - a.lo == b.hi - b.lo && (a.lo..a.hi).zip(b.lo..b.hi).all(|(i, j)| ta[i].text == tb[j].text)
    }

    /// True if a child holds a token of a different element: the pairs of that element say it.
    fn holds_element(&self, child: &Child, old: bool) -> bool {
        let (els, at) = if old {
            (&self.pairs.old_els[&self.old.0], self.old.1)
        } else {
            (&self.pairs.new_els[&self.new.0], self.new.1)
        };
        (child.lo..child.hi).any(|i| els.at_tok(i) != Some(at))
    }

    /// True if the statement edits a child: it removes an old token or writes a new token of it.
    fn edits(&self, child: &Child, old: bool) -> bool {
        if old {
            let gone = &self.pairs.map.deleters[&self.old.0].0;
            (child.lo..child.hi).any(|i| gone[i] == Some(self.stmt))
        } else {
            let provs = &self.pairs.map.toks[&self.new.0].0;
            (child.lo..child.hi).any(|i| matches!(provs[i], Prov::Made(stmt) if stmt == self.stmt))
        }
    }

    /// True if the statement writes each token of a new child.
    fn writes(&self, child: &Child) -> bool {
        let provs = &self.pairs.map.toks[&self.new.0].0;
        (child.lo..child.hi).all(|i| matches!(provs[i], Prov::Made(stmt) if stmt == self.stmt))
    }

    /// True if an old child goes whole into a new child by a hole: each of its tokens has its
    /// image inside the new child.
    fn carried(&self, a: &Child, b: &Child) -> bool {
        let images = &self.pairs.map.images[&self.old.0].0;
        (a.lo..a.hi).all(|i| {
            images[i]
                .as_ref()
                .is_some_and(|(file, tok)| *file == self.new.0 && b.lo <= *tok && *tok < b.hi)
        })
    }

    /// The walk of one old node and one new node.
    fn node(&mut self, a: &SyntaxNode, b: &SyntaxNode) {
        let (olds, news) = (self.children(a, true), self.children(b, false));
        let equal = crate::pairs::Lcs {
            k: olds.len(),
            m: news.len(),
        }
        .run(|i, j| self.equal(&olds[i], &news[j]));
        let marks = std::iter::once(None).chain(equal.iter().copied().map(Some)).chain(std::iter::once(None));
        let marks: Vec<Option<(usize, usize)>> = marks.collect();
        let shape = marks.windows(2).find_map(|pair| {
            let (i0, j0) = pair[0].map_or((0, 0), |(i, j)| (i + 1, j + 1));
            let (i1, j1) = pair[1].unwrap_or((olds.len(), news.len()));
            let (os, ns) = (&olds[i0..i1], &news[j0..j1]);
            if let ([o], [n]) = (os, ns)
                && o.node.kind() == n.node.kind()
                && !self.holds_element(o, true)
                && !self.holds_element(n, false)
            {
                self.node(&o.node.clone(), &n.node.clone());
                return None;
            }
            // A child that the node has as many times on the two sides moves inside the node:
            // it is no part that S adds or removes.
            let more = |child: &Child, old: bool| {
                let count = |list: &[Child], side: bool| list.iter().filter(|c| self.alike((c, side), (child, old))).count();
                let (mine, other) = if old { (&olds, &news) } else { (&news, &olds) };
                count(mine, old) > count(other, !old)
            };
            let count_o = os.iter().filter(|o| self.edits(o, true) && more(o, true)).count();
            let count_n = ns.iter().filter(|n| self.edits(n, false) && more(n, false)).count();
            (count_o != count_n).then(|| (pair[0], pair[1], os, ns))
        });
        let Some((before, after, os, ns)) = shape else {
            return;
        };
        let side = |run: &[Child], all: &[Child], (before, after): (Option<usize>, Option<usize>)| {
            let start = before.map(|i| all[i].hi).or(run.first().map(|c| c.lo)).or(after.map(|i| all[i].lo));
            let end = after.map(|i| all[i].lo).or(run.last().map(|c| c.hi)).or(before.map(|i| all[i].hi));
            start.zip(end).unwrap_or((0, 0))
        };
        let gap_old = side(os, &olds, (before.map(|(i, _)| i), after.map(|(i, _)| i)));
        let gap_new = side(ns, &news, (before.map(|(_, j)| j), after.map(|(_, j)| j)));
        let wraps = matches!((os, ns), ([o], [n]) if self.carried(o, n));
        let (gap_old, gap_new) = match (os, ns) {
            ([o], [n]) if wraps => ((o.lo, o.hi), (n.lo, n.hi)),
            _ => (gap_old, gap_new),
        };
        let range = |node: &SyntaxNode, old: bool| {
            let src = if old {
                &self.pairs.map.old[&self.old.0]
            } else {
                &self.pairs.map.new[&self.new.0]
            };
            let range = node.text_range();
            src.tokens.range_of(range.start().into(), range.end().into())
        };
        let nodes = (range(a, true), range(b, false));
        // Each equal child that the statement writes again; the first one in a slot names
        // the unit.
        let written: Vec<(usize, usize)> = equal.iter().copied().filter(|(_, j)| self.writes(&news[*j])).collect();
        let Some((first, slot)) = written.iter().enumerate().find_map(|(k, (_, j))| Some((k, Walk::slot(&news[*j].node)?))) else {
            return;
        };
        let mut kept: Vec<((usize, usize), (usize, usize))> = written
            .iter()
            .map(|(i, j)| ((olds[*i].lo, olds[*i].hi), (news[*j].lo, news[*j].hi)))
            .collect();
        kept.swap(0, first);
        self.found.push(Slot {
            name: slot,
            kept,
            gap: (gap_old, gap_new),
            around: (
                before.map(|(i, _)| (olds[i].lo, olds[i].hi)),
                after.map(|(i, _)| (olds[i].lo, olds[i].hi)),
            ),
            wraps,
            nodes,
        });
    }

    /// The slot of a child node: the pattern of a `let`, of an arm, a different pattern, a
    /// type, an operand, a condition; `None` for each other node.
    fn slot(node: &SyntaxNode) -> Option<&'static str> {
        let parent = node.parent()?.kind();
        let kind = node.kind();
        let first_expr = || node.parent().and_then(|p| p.children().find(|child| ast::Expr::can_cast(child.kind())));
        let condition = matches!(parent, SyntaxKind::IF_EXPR | SyntaxKind::WHILE_EXPR) && first_expr().as_ref() == Some(node);
        if ast::Pat::can_cast(kind) {
            return Some(match parent {
                SyntaxKind::LET_STMT => "the pattern of a `let`",
                SyntaxKind::MATCH_ARM => "the pattern of an arm",
                _ => "a pattern",
            });
        }
        if ast::Type::can_cast(kind) {
            return Some("a type");
        }
        if ast::Expr::can_cast(kind) && matches!(parent, SyntaxKind::BIN_EXPR | SyntaxKind::PREFIX_EXPR) {
            return Some("an operand");
        }
        condition.then_some("a condition")
    }
}

/// The finer form of each statement with slot units, after the trials: the form and true when
/// the check accepts it, false when no trial was left to check it.
pub(crate) type SlotVerdicts = BTreeMap<usize, (String, bool)>;

impl Checker<'_> {
    /// The finer forms of the statements with slot units: each trial puts the current form of
    /// each such statement in its place and checks the file one time; a statement whose form
    /// is false or coarse in a trial takes its next form; when a trial does not say which
    /// form fails, each takes its next form. Each trial takes one try of the budget.
    pub(crate) fn slot_verdicts(&self, pairs: &Pairs, spans: &Spans, (sites, budget): (&BTreeMap<usize, usize>, &Budget)) -> SlotVerdicts {
        let mut units: BTreeMap<usize, Vec<&crate::pairs::Coarse>> = BTreeMap::new();
        pairs
            .coarse
            .iter()
            .filter(|coarse| coarse.slot.is_some() && sites.contains_key(&coarse.stmt))
            .for_each(|coarse| units.entry(coarse.stmt).or_default().push(coarse));
        let files: BTreeMap<usize, BTreeSet<String>> = units
            .iter()
            .map(|(stmt, list)| (*stmt, list.iter().map(|coarse| coarse.new[0].0.clone()).collect()))
            .collect();
        let mut forms: BTreeMap<usize, (Vec<String>, usize)> = units
            .iter()
            .filter_map(|(stmt, list)| {
                let span = spans.get(stmt)?;
                let others = sites.get(stmt).is_some_and(|count| *count > list.len());
                let all = Finer::statement_forms(pairs, list, (&self.text[span.0..span.1], others));
                (!all.is_empty()).then_some((*stmt, (all, 0)))
            })
            .collect();
        let mut verdicts = SlotVerdicts::new();
        while !forms.is_empty() && budget.take() {
            let edits: Vec<((usize, usize), String)> = forms.iter().map(|(stmt, (all, k))| (spans[stmt], all[*k].clone())).collect();
            let places: Vec<&BTreeSet<String>> = forms.keys().map(|stmt| &files[stmt]).collect();
            let bad = self.trial(&edits, &places);
            let Some(bad) = bad else {
                verdicts.extend(forms.iter().map(|(stmt, (all, k))| (*stmt, (all[*k].clone(), true))));
                return verdicts;
            };
            let stmts: Vec<usize> = forms.keys().copied().collect();
            let failed: Vec<usize> = if bad.is_empty() {
                stmts
            } else {
                bad.iter().map(|k| stmts[*k]).collect()
            };
            for stmt in &failed {
                if let Some((all, k)) = forms.get_mut(stmt) {
                    *k += 1;
                    if *k == all.len() {
                        forms.remove(stmt);
                    }
                }
            }
        }
        verdicts.extend(forms.iter().map(|(stmt, (all, k))| (*stmt, (all[*k].clone(), false))));
        verdicts
    }

    /// The trial of the intent file with each text of `edits` in place of its bytes: `None`
    /// when the check accepts it and no statement of an edit is coarse; else the indices of
    /// the edits with a false or a coarse statement, or whose file (`files`, by edit) differs
    /// (empty when the answer names none).
    fn trial(&self, edits: &[((usize, usize), String)], files: &[&BTreeSet<String>]) -> Option<BTreeSet<usize>> {
        let mut order: Vec<usize> = (0..edits.len()).collect();
        order.sort_by_key(|k| edits[*k].0.0);
        // The byte range of the text of each edit in the new intent text, by the index of the
        // edit.
        let mut shift = 0isize;
        let mut placed = vec![(0, 0); edits.len()];
        for k in &order {
            let ((lo, hi), with) = &edits[*k];
            let start = lo.saturating_add_signed(shift);
            shift += isize::try_from(with.len()).unwrap_or(0) - isize::try_from(hi - lo).unwrap_or(0);
            placed[*k] = (start, start + with.len());
        }
        let text = order.iter().rev().fold(self.text.to_string(), |text, k| {
            let ((lo, hi), with) = &edits[*k];
            format!("{}{with}{}", &text[..*lo], &text[*hi..])
        });
        let run = Checker {
            old: self.old,
            new: self.new,
            text: &text,
        };
        let (checked, outcome) = run.plain();
        let coarse: BTreeSet<usize> = checked.pairs.iter().flat_map(|pairs| pairs.coarse.iter().map(|c| c.stmt)).collect();
        let false_ids: BTreeSet<usize> = outcome
            .stmts
            .iter()
            .filter(|stmt| !matches!(stmt.outcome, crate::eval::Outcome::Sites(_)))
            .map(|stmt| stmt.id)
            .collect();
        let mut all = Vec::new();
        Entry::stmts(&checked.entries, &mut all);
        let differ = (0..edits.len()).filter(|k| files[*k].iter().any(|file| checked.left_out.contains(file)));
        let bad: BTreeSet<usize> = all
            .iter()
            .filter(|stmt| coarse.contains(&stmt.id) || false_ids.contains(&stmt.id))
            .filter_map(|stmt| placed.iter().position(|(start, end)| stmt.span.0 >= *start && stmt.span.0 < *end))
            .chain(differ)
            .collect();
        (checked.pairs.is_none() || !bad.is_empty()).then_some(bad)
    }

    /// The message of an equal child that a statement writes again: the child, the gap, and a
    /// finer form when the check accepts it in place of the statement.
    pub(crate) fn slot_message(finer: &Finer, slot: &Slot, verdict: Option<&(String, bool)>) -> String {
        let (o, n) = (&finer.coarse.old[0], &finer.coarse.new[0]);
        let (ta, tb) = (&finer.pairs.map.old[&o.0].tokens, &finer.pairs.map.new[&n.0].tokens);
        let line = |tokens: &crate::lex::Tokens, lo: usize| tokens.line(tokens.toks[lo].start);
        let ((klo, khi), (nlo, _)) = slot.kept[0];
        let gap = |tokens: &crate::lex::Tokens, (lo, hi): (usize, usize)| {
            if hi > lo {
                format!("`{}`", tokens.short(lo, hi, 10))
            } else {
                "nothing".to_string()
            }
        };
        let mut text = format!(
            "it writes again {} `{}` (old line {} = new line {}), which is equal on the two sides, in a node where it adds or removes a part ({} becomes {}): a statement on that part says the edit",
            slot.name,
            ta.short(klo, khi, 10),
            line(ta, klo),
            line(tb, nlo),
            gap(ta, slot.gap.0),
            gap(tb, slot.gap.1)
        );
        let _ = match verdict {
            Some((form, true)) => write!(
                text,
                "\n      a finer form (the check accepts it in place of this statement):\n{}",
                Finer::indent(form)
            ),
            Some((form, false)) => write!(
                text,
                "\n      a finer form to try (not checked: the check tries the forms of these statements at most {} times in one run):\n{}",
                crate::coarse::FORM_TRIES,
                Finer::indent(form)
            ),
            None => write!(
                text,
                "\n      no finer form that the check accepts in place of this statement; say the part that it adds or removes with a statement of its own (`remove`, `add … before`, `wrap`) in a scope that names the place (`in let NAME`, `in arm {{ PAT }}`, `in stmt {{ HEAD … }}`), or keep the equal part with a hole (`$x` on the two sides)"
            ),
        };
        text
    }
}

impl Finer<'_> {
    /// The finer forms of one statement with slot units, in order: for each unit its form on
    /// the gap, the statement with a hole for each equal child, a `wrap` that keeps the old
    /// node, then a `replace` of the node with holes. A form of several units joins the form
    /// of each unit.
    /// When the statement has sites with no slot unit (`others`), a `rewrite` keeps them with
    /// `except` for the items of the units.
    fn statement_forms(pairs: &Pairs, units: &[&crate::pairs::Coarse], (text, others): (&str, bool)) -> Vec<String> {
        let per_unit: Vec<Vec<String>> = units
            .iter()
            .filter_map(|coarse| {
                let finer = Finer { pairs, coarse };
                let slot = coarse.slot.as_ref()?;
                let forms: Vec<String> = [finer.gap_form(slot), finer.wrap_form(slot), finer.node_hole(slot)]
                    .into_iter()
                    .flatten()
                    .map(|form| finer.scoped(form))
                    .collect();
                Some(forms)
            })
            .collect();
        let joined = |k: usize| -> Option<String> {
            let mut parts: Vec<String> = per_unit
                .iter()
                .map(|forms| forms.get(k).or(forms.last()).cloned())
                .collect::<Option<Vec<String>>>()?;
            parts.dedup();
            Some(parts.concat())
        };
        let kept = units.iter().filter_map(|coarse| {
            let slot = coarse.slot.as_ref()?;
            let file = &coarse.old[0].0;
            Some(
                slot.kept
                    .iter()
                    .map(|(old, _)| Finer::show(&pairs.map.old[file].tokens, *old, true))
                    .collect::<Vec<String>>(),
            )
        });
        let mut texts: Vec<String> = kept.flatten().collect();
        texts.sort();
        texts.dedup();
        let holes = Finer::holes_of(text, texts.into_iter());
        let mut items: Vec<String> = units.iter().filter_map(|coarse| Finer { pairs, coarse }.scope()).collect();
        items.sort();
        items.dedup();
        let except = (others && text.trim_start().starts_with("rewrite") && !text.contains(" except ") && !items.is_empty())
            .then(|| format!("{} except {}\n", text.trim_end(), items.join(", ")));
        let keep = |form: Option<String>| except.as_ref().map_or(form.clone(), |except| form.map(|form| format!("{except}{form}")));
        let mut all: Vec<String> = [keep(joined(0)), holes, keep(joined(1)), keep(joined(2))].into_iter().flatten().collect();
        let mut seen = BTreeSet::new();
        all.retain(|form| seen.insert(form.clone()));
        all
    }

    /// A form in the scope of its item and of the nearest `let`, arm, or statement around
    /// the old element.
    fn scoped(&self, body: String) -> String {
        let body = match self.local_scope() {
            Some(local) => format!("{local} {{\n{}}}\n", Finer::indent(&body)),
            None => body,
        };
        match self.scope() {
            Some(scope) => format!("{scope} {{\n{}}}\n", Finer::indent(&body)),
            None => body,
        }
    }

    /// The statement on the gap of a slot: a `wrap` when a hole carries the old part into the
    /// new part, a `remove` when the new side is empty, an `add` next to the equal child when
    /// the old side is empty, else a `replace`.
    fn gap_form(&self, slot: &Slot) -> Option<String> {
        let (o, n) = (&self.coarse.old[0], &self.coarse.new[0]);
        let (ta, tb) = (&self.pairs.map.old[&o.0].tokens, &self.pairs.map.new[&n.0].tokens);
        let ((mut alo, mut ahi), (mut blo, mut bhi)) = slot.gap;
        if slot.wraps {
            let images = &self.pairs.map.images[&o.0].0;
            let first = images[alo].as_ref()?.1;
            let last = images[ahi - 1].as_ref()?.1 + 1;
            return Some(Finer::wrap_text(
                &Finer::cut(ta, (alo, ahi), true, None),
                &Finer::show(tb, (blo, first), false),
                &Finer::show(tb, (last, bhi), false),
            ));
        }
        // The tokens that are equal at the two ends of the gap stay.
        while alo < ahi && blo < bhi && ta.toks[alo].text == tb.toks[blo].text {
            alo += 1;
            blo += 1;
        }
        while alo < ahi && blo < bhi && ta.toks[ahi - 1].text == tb.toks[bhi - 1].text {
            ahi -= 1;
            bhi -= 1;
        }
        // A list element goes with no `,`: the check writes the separator.
        let comma = |tokens: &crate::lex::Tokens, (lo, hi): &mut (usize, usize)| {
            if *hi > *lo && tokens.toks[*lo].text == "," {
                *lo += 1;
            } else if *hi > *lo && tokens.toks[*hi - 1].text == "," {
                *hi -= 1;
            }
        };
        let (mut a, mut b) = ((alo, ahi), (blo, bhi));
        if ahi == alo {
            comma(tb, &mut b);
        } else if bhi == blo {
            comma(ta, &mut a);
        }
        let ((alo, ahi), (blo, bhi)) = (a, b);
        let old = Finer::cut(ta, (alo, ahi), true, None);
        let new = Finer::show(tb, (blo, bhi), false);
        let anchor = |range: (usize, usize)| Finer::cut(ta, range, true, None);
        Some(match (ahi > alo, bhi > blo) {
            (true, false) => format!("remove {{ {old} }}\n"),
            (false, true) => match slot.around {
                (_, Some(next)) => format!("add {{ {new} }} before {{ {} }}\n", anchor(next)),
                (Some(prev), None) => format!("add {{ {new} }} after {{ {} }}\n", anchor(prev)),
                (None, None) => return None,
            },
            (true, true) => format!("replace {{ {old} }} => {{ {new} }}\n"),
            (false, false) => return None,
        })
    }

    /// `wrap { OLD } => { HEAD … TAIL }`, with no space at an empty end.
    fn wrap_text(old: &str, head: &str, tail: &str) -> String {
        let new = [head, "…", tail]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<&str>>()
            .join(" ");
        format!("wrap {{ {old} }} => {{ {new} }}\n")
    }

    /// A `wrap` of the old node of the walk when the new node has each of its tokens as one
    /// run at its start or at its end: the new node keeps the old node and adds a part.
    fn wrap_form(&self, slot: &Slot) -> Option<String> {
        let (o, n) = (&self.coarse.old[0], &self.coarse.new[0]);
        let (ta, tb) = (&self.pairs.map.old[&o.0].tokens, &self.pairs.map.new[&n.0].tokens);
        let ((alo, ahi), (blo, bhi)) = slot.nodes;
        let size = ahi - alo;
        if size == 0 || size >= bhi - blo {
            return None;
        }
        let equal_at = |at: usize| (0..size).all(|k| ta.toks[alo + k].text == tb.toks[at + k].text);
        let old = Finer::cut(ta, (alo, ahi), true, None);
        if equal_at(blo) {
            return Some(Finer::wrap_text(&old, "", &Finer::show(tb, (blo + size, bhi), false)));
        }
        equal_at(bhi - size).then(|| Finer::wrap_text(&old, &Finer::show(tb, (blo, bhi - size), false), ""))
    }

    /// A `replace` of the node of the walk with a hole for each equal child that the
    /// statement writes again, when the node is short enough to show whole.
    fn node_hole(&self, slot: &Slot) -> Option<String> {
        let (o, n) = (&self.coarse.old[0], &self.coarse.new[0]);
        let (ta, tb) = (&self.pairs.map.old[&o.0].tokens, &self.pairs.map.new[&n.0].tokens);
        let ((alo, ahi), (blo, bhi)) = slot.nodes;
        // A node that is one equal child and no more gives a form with no old code.
        let only = slot.kept.iter().any(|(old, _)| *old == (alo, ahi));
        if only || ahi - alo > 30 || bhi - blo > 30 {
            return None;
        }
        let mut kept = slot.kept.clone();
        kept.sort_unstable();
        // A space goes next to a hole where the text has one.
        let side = |tokens: &crate::lex::Tokens, (lo, hi): (usize, usize), holes: Vec<(usize, usize)>, old: bool| {
            let space = |a: usize, b: usize| if tokens.toks[a].end < tokens.toks[b].start { " " } else { "" };
            let (mut out, mut at) = (String::new(), lo);
            holes.iter().enumerate().for_each(|(k, (klo, khi))| {
                let before = if *klo > at { space(klo - 1, *klo) } else { "" };
                let after = if *khi < hi { space(khi - 1, *khi) } else { "" };
                let _ = write!(out, "{}{before}$keep{}{after}", Finer::show(tokens, (at, *klo), old), k + 1);
                at = *khi;
            });
            out + &Finer::show(tokens, (at, hi), old)
        };
        Some(format!(
            "replace {{ {} }} => {{ {} }}\n",
            side(ta, (alo, ahi), kept.iter().map(|(a, _)| *a).collect(), true),
            side(tb, (blo, bhi), kept.iter().map(|(_, b)| *b).collect(), false)
        ))
    }

    /// The local scope of the nearest `let`, arm, or statement at or around the old element:
    /// `in let { PAT }`, `in arm { PAT }`, or `in stmt { HEAD … }`.
    fn local_scope(&self) -> Option<String> {
        let (file, o) = &self.coarse.old[0];
        let els = &self.pairs.old_els[file];
        let tokens = &self.pairs.map.old[file].tokens;
        let range = |node: &SyntaxNode| {
            let range = node.text_range();
            tokens.range_of(range.start().into(), range.end().into())
        };
        let named = |k: usize| {
            let (kind, _) = els.list[k].label.split_once(' ')?;
            crate::intent::KINDS.contains(&kind).then_some(())
        };
        let local = std::iter::successors(Some(*o), |k| els.list[*k].parent)
            .take_while(|k| named(*k).is_none())
            .find(|k| {
                els.list[*k]
                    .node
                    .as_ref()
                    .is_some_and(|node| ast::Stmt::can_cast(node.kind()) || node.kind() == SyntaxKind::MATCH_ARM)
            })?;
        let el = &els.list[local];
        let node = el.node.as_ref()?;
        if let Some(pat) = ast::LetStmt::cast(node.clone()).and_then(|stmt| stmt.pat()) {
            return Some(format!("in let {{ {} }}", Finer::show(tokens, range(pat.syntax()), true)));
        }
        if let Some(pat) = ast::MatchArm::cast(node.clone()).and_then(|arm| arm.pat()) {
            return Some(format!("in arm {{ {} }}", Finer::show(tokens, range(pat.syntax()), true)));
        }
        // The head is whole token trees, at least 4 tokens when the statement has them.
        let head = std::iter::successors(Some(el.lo), |at| {
            Some(tokens.tree_end[*at].max(at + 1)).filter(|next| *next < el.hi && next - el.lo < 4)
        })
        .last()
        .map_or(el.hi, |at| tokens.tree_end[at].max(at + 1).min(el.hi));
        let more = if head < el.hi { " …" } else { "" };
        Some(format!("in stmt {{ {}{more} }}", Finer::show(tokens, (el.lo, head), true)))
    }
}
