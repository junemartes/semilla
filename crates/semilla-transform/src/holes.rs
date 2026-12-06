//! The local diff of each site of a statement and the rule of the mixed holes (see "The full
//! map" and "The mixed holes" in `README.md`).
//!
//! - A SITE of a statement is one edit of it in the old tree, with the new code between the
//!   images of the kept old tokens next to the edit. O is the list of the old tokens that the
//!   statement removes at the site; N is the list of the new tokens that it makes there. A
//!   token that the map keeps (also through a named hole) is in neither.
//! - The LOCAL DIFF of a site is one longest common run of the texts of O and N. A run of the
//!   changed tokens of one side that can move between equal places takes the first place (the
//!   place of the run, then one token back, one token on, two back, ...) where it is a whole
//!   node of the tree, with or without a `,` at one end; with no such place, the run stays.
//! - A HOLE is a run of the tokens of one side that the text of the statement does not write.
//! - A list element (`elems.rs`) is UNDER THE HOLES of a site when each of its tokens is under a
//!   hole. The TOP LISTS of a side are the lists of the elements under the holes whose parent
//!   element is not under the holes; the top lists of the two sides pair by one longest common
//!   run of the kinds of their list nodes.
//! - In two paired lists, one longest common run of the texts of the elements gives the KEPT
//!   elements. One old and one new element of the same kind between two kept neighbors (or at
//!   one end) are a PAIR: their child lists pair as the top lists do.
//! - A site is MIXED when a paired list holds a kept element and an element that is not kept,
//!   or when a pair holds a kept element. A token never counts alone: an element is the unit.
//! - The CONTEXT of a site is the kept tokens of the local diff from its first position on and
//!   back from its last position. A kept pair outside a hole between them is written again in
//!   the MIDDLE.
//! - A HOLE OVER A CHANGE of a statement with two sides (`replace`, `rewrite`, `wrap`, an
//!   extract, `move { … } => { … } to let`) is a run of the tokens of one side under a hole that
//!   holds a token that the local diff does not pair: code that goes or comes under the hole.
//!   Each other hole is context: its code is equal on the two sides. A token that a different
//!   statement makes or removes is a token of that statement, so the test is on the composition.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::rs::SyntaxKind;

use crate::elems::Els;
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::mapcount::Sides;
use crate::stmttokens::{Align, At, StmtTokens};

/// The holes of one side of a site that hold a list element that stays and one that changes.
#[derive(Clone, Debug)]
pub(crate) struct MixedHole {
    /// True for the holes of the old side.
    pub(crate) old: bool,
    /// The count of the list elements under the holes that change at the deepest paired level.
    pub(crate) changed: usize,
    /// The count of the tokens under the holes.
    pub(crate) tokens: usize,
    /// The file, the first line, and the last line (from 1) of each list element that stays.
    pub(crate) kept: Vec<(String, usize, usize)>,
    /// The kind and the line of each list element that changes.
    pub(crate) elements: Vec<(String, usize)>,
}

/// A statement with a mixed hole.
#[derive(Clone, Debug)]
pub(crate) struct Mixed {
    pub(crate) stmt: usize,
    pub(crate) holes: Vec<MixedHole>,
}

/// The counts of the local diffs of one statement.
#[derive(Clone, Debug, Default)]
pub(crate) struct Local {
    pub(crate) stmt: usize,
    pub(crate) mixed: Vec<MixedHole>,
    /// The kept pairs with both tokens under a hole.
    pub(crate) in_holes: usize,
    /// The kept pairs of the context.
    pub(crate) context: usize,
    /// The kept pairs in the middle, outside a hole.
    pub(crate) middle: usize,
    /// The holes over a change of a statement with two sides.
    pub(crate) over: Vec<HoleOverChange>,
    /// The tokens of each site that the local diff does not pair: true for an old token.
    pub(crate) changed: Vec<(bool, At)>,
}

/// A hole of one side of a site of a statement with two sides that holds code that goes or
/// comes (see "A hole is context" in `README.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoleOverChange {
    /// The number of the statement.
    pub stmt: usize,
    /// The kind of the statement: `replace`, `rewrite`, `wrap`, `extract`, or `extract let`.
    pub kind: String,
    /// True for a hole of the old side.
    pub old: bool,
    /// The count of the tokens under the hole.
    pub tokens: usize,
    /// The count of the tokens under the hole that the local diff does not pair.
    pub changed: usize,
    /// The file and the line (from 1) of the first token under the hole.
    pub at: (String, usize),
    /// The texts of the tokens under the hole, joined by a space.
    pub text: String,
}

/// The texts of the elements that a report names.
const SHOWN: usize = 3;

impl StmtTokens<'_> {
    /// The local diffs of each statement, in the order of the intent file.
    pub(crate) fn locals(&self, sides: &Sides) -> Vec<Local> {
        let entries = Parser::parse(self.text);
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let (made, removed, counts) = (&sides.made, &sides.removed, self.edit_counts());
        let none = Vec::new();
        stmts
            .iter()
            .filter(|stmt| made.contains_key(&stmt.id) || removed.contains_key(&stmt.id))
            .map(|stmt| {
                let many = counts.get(&stmt.id).is_some_and(|count| *count > 1);
                self.local(stmt, (made.get(&stmt.id).unwrap_or(&none), removed.get(&stmt.id).unwrap_or(&none)), many)
            })
            .collect()
    }
}

impl Mixed {
    /// The statements with a mixed hole of a list of local diffs.
    pub(crate) fn of(locals: &[Local]) -> Vec<Mixed> {
        locals
            .iter()
            .filter(|local| !local.mixed.is_empty())
            .map(|local| Mixed {
                stmt: local.stmt,
                holes: local.mixed.clone(),
            })
            .collect()
    }
}

impl StmtTokens<'_> {
    /// The local diffs of one statement; `many` is true for a statement with more than one edit.
    fn local(&self, stmt: &Stmt, (made, removed): (&[At], &[At]), many: bool) -> Local {
        let doc = matches!(stmt.op, Op::Doc(_) | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. });
        let sided = stmt.op.two_sided();
        let mut local = Local {
            stmt: stmt.id,
            ..Local::default()
        };
        let sites = if many {
            self.sites(stmt.id, (made, removed))
        } else {
            vec![(removed.to_vec(), made.to_vec())]
        };
        for (old, new) in sites {
            let written = (!doc).then(|| self.writes((stmt.id, &stmt.op), (&new, &old), 1)).flatten();
            let written = written.unwrap_or_else(|| (vec![true; new.len()], vec![true; old.len()]));
            let mut site = Site {
                stmt_tokens: self,
                new,
                old,
                written,
                pairs: Vec::new(),
            };
            site.diff();
            local.changed.extend(site.unpaired());
            if let Some(kind) = sided {
                // A later use of one named hole in NEW is a copy of the old code under that
                // hole: the code stays, so the hole is context.
                let repeats = site.new.iter().filter(|at| self.pairs.map.repeats.contains(*at)).cloned();
                let named: BTreeSet<At> = self.named_new(stmt, &site.new).into_iter().chain(repeats).collect();
                local.over.extend(site.over_holes((stmt.id, kind), &named));
            }
            site.add_to(&mut local);
        }
        local
    }

    /// The made tokens of an extract outside its call sites (the new code between the images
    /// of the old tokens next to an edit that removes old code): the new item or the new `let`
    /// that the statement names; they are no hole of its text. Empty for each other statement.
    fn named_new(&self, stmt: &Stmt, new: &[At]) -> BTreeSet<At> {
        if !matches!(stmt.op, Op::Extract { .. } | Op::ExtractLet { .. }) {
            return BTreeSet::new();
        }
        let map = &self.pairs.map;
        let calls: Vec<(String, usize, usize)> = map
            .edits
            .iter()
            .filter_map(|(file, edits)| Some((file, edits, map.old.get(file)?)))
            .flat_map(|(file, edits, src)| {
                let mine = edits.iter().filter(|edit| edit.2 == stmt.id && edit.0 < edit.1);
                mine.map(|edit| src.tokens.range_of(edit.0, edit.1)).map(move |range| (file, range))
            })
            .filter_map(|(file, range)| self.new_bounds(file, range))
            .collect();
        let in_call = |(file, i): &At| calls.iter().any(|(to, a, b)| to == file && a <= i && i < b);
        new.iter().filter(|at| !in_call(at)).cloned().collect()
    }

    /// The sites of a statement: the removed tokens of each edit and the made tokens between
    /// the images of the kept tokens next to it. A statement with one edit or none has one
    /// site; the tokens of no edit form one more site.
    fn sites(&self, id: usize, (made, removed): (&[At], &[At])) -> Vec<(Vec<At>, Vec<At>)> {
        let map = &self.pairs.map;
        let edits: Vec<(&String, usize, usize)> = map
            .edits
            .iter()
            .filter_map(|(file, edits)| Some((file, edits, map.old.get(file)?)))
            .flat_map(|(file, edits, src)| {
                let mine = edits.iter().filter(move |edit| edit.2 == id);
                mine.map(move |edit| {
                    let (lo, hi) = src.tokens.range_of(edit.0, edit.1);
                    (file, lo, hi)
                })
            })
            .collect();
        if edits.len() < 2 {
            return vec![(removed.to_vec(), made.to_vec())];
        }
        let mut left: (BTreeSet<&At>, BTreeSet<&At>) = (removed.iter().collect(), made.iter().collect());
        let mut sites: Vec<(Vec<At>, Vec<At>)> = edits
            .into_iter()
            .map(|(file, lo, hi)| {
                let in_edit = |at: &&At| &at.0 == file && lo <= at.1 && at.1 < hi;
                let old: Vec<At> = removed.iter().filter(in_edit).filter(|at| left.0.remove(at)).cloned().collect();
                let bounds = self.new_bounds(file, (lo, hi));
                let in_site = |at: &&At| bounds.as_ref().is_some_and(|(to, a, b)| &at.0 == to && *a <= at.1 && at.1 < *b);
                let new: Vec<At> = made.iter().filter(in_site).filter(|at| left.1.remove(at)).cloned().collect();
                (old, new)
            })
            .collect();
        let rest = (
            removed.iter().filter(|at| left.0.contains(at)).cloned().collect::<Vec<At>>(),
            made.iter().filter(|at| left.1.contains(at)).cloned().collect::<Vec<At>>(),
        );
        if !rest.0.is_empty() || !rest.1.is_empty() {
            sites.push(rest);
        }
        sites
    }

    /// The new file and the token range between the images of the kept old tokens before and
    /// after an old token range.
    pub(crate) fn new_bounds(&self, file: &str, (lo, hi): (usize, usize)) -> Option<(String, usize, usize)> {
        let images = &self.pairs.map.images.get(file)?.0;
        let before = images.get(..lo)?.iter().rev().find_map(Clone::clone);
        let after = images.get(hi..).and_then(|rest| rest.iter().find_map(Clone::clone));
        match (before, after) {
            (Some((to, a)), Some((back, b))) if to == back => Some((to, a + 1, b)),
            (Some((to, a)), _) => Some((to, a + 1, usize::MAX)),
            (None, Some((to, b))) => Some((to, 0, b)),
            (None, None) => None,
        }
    }
}

impl Op {
    /// The kind of a statement with an old side and a new side that its text writes; `None`
    /// for each other statement.
    pub(crate) fn two_sided(&self) -> Option<&'static str> {
        match self {
            Op::Replace { .. } => Some("replace"),
            Op::Rewrite { .. } => Some("rewrite"),
            Op::Wrap { .. } => Some("wrap"),
            Op::Extract { .. } => Some("extract"),
            Op::ExtractLet { .. } => Some("extract let"),
            _ => None,
        }
    }
}

/// One site of a statement and its local diff.
struct Site<'c, 'a> {
    stmt_tokens: &'c StmtTokens<'a>,
    new: Vec<At>,
    old: Vec<At>,
    /// For each token of N and of O: true when the text of the statement writes it.
    written: (Vec<bool>, Vec<bool>),
    /// The pairs of the local diff: (index in N, index in O), in order.
    pairs: Vec<(usize, usize)>,
}

impl Site<'_, '_> {
    fn texts(&self, old: bool) -> Vec<&str> {
        let side = if old { &self.old } else { &self.new };
        side.iter().map(|at| self.stmt_tokens.text_of(old, at)).collect()
    }

    /// The local diff: one longest common run, with each one-side run at its place.
    fn diff(&mut self) {
        if self.new.is_empty() || self.old.is_empty() {
            return;
        }
        self.pairs = Align::pairs(&self.texts(false), &self.texts(true));
        (0..=self.pairs.len()).for_each(|k| self.slide(k));
    }

    /// Moves the run of changed tokens of one side in front of the kept pair `k` to its place.
    fn slide(&mut self, k: usize) {
        let start = k.checked_sub(1).map_or((0, 0), |p| (self.pairs[p].0 + 1, self.pairs[p].1 + 1));
        let end = self.pairs.get(k).copied().unwrap_or((self.new.len(), self.old.len()));
        let old = match (end.0 > start.0, end.1 > start.1) {
            (true, false) => false,
            (false, true) => true,
            _ => return,
        };
        let pick = |pair: (usize, usize)| if old { pair.1 } else { pair.0 };
        let (a, b) = (pick(start), pick(end));
        let texts = self.texts(old);
        let adjacent = |p: usize, q: usize| self.pairs[q].0 == self.pairs[p].0 + 1 && self.pairs[q].1 == self.pairs[p].1 + 1;
        // The count of the places back: each kept pair before moves behind the run.
        let back = (1..=k.min(a))
            .take_while(|j| texts[a - j] == texts[b - j] && (*j == 1 || adjacent(k - j, k - j + 1)))
            .count();
        let on = (0..self.pairs.len() - k)
            .take_while(|j| b + j < texts.len() && texts[a + j] == texts[b + j] && (*j == 0 || adjacent(k + j - 1, k + j)))
            .count();
        // The places in their order: (true, s) is s tokens back, (false, s) is s tokens on.
        let places = std::iter::once((false, 0)).chain((1..=back.max(on)).flat_map(|s| [(true, s), (false, s)]));
        let place = places
            .filter(|(left, s)| if *left { *s <= back } else { *s <= on })
            .find(|(left, s)| self.whole(old, if *left { (a - s, b - s) } else { (a + s, b + s) }));
        let len = b - a;
        match place {
            Some((true, s)) => (1..=s).for_each(|j| Site::set(&mut self.pairs[k - j], old, a - j + len)),
            Some((false, s)) => (0..s).for_each(|j| Site::set(&mut self.pairs[k + j], old, a + j)),
            None => {}
        }
    }

    /// The tokens of the two sides that the local diff does not pair: true for an old token.
    fn unpaired(&self) -> Vec<(bool, At)> {
        let (new, old): (BTreeSet<usize>, BTreeSet<usize>) = self.pairs.iter().copied().unzip();
        let side = |is_old: bool, all: &[At], paired: &BTreeSet<usize>| -> Vec<(bool, At)> {
            let lone = all.iter().enumerate().filter(|(k, _)| !paired.contains(k));
            lone.map(|(_, at)| (is_old, at.clone())).collect()
        };
        [side(true, &self.old, &old), side(false, &self.new, &new)].concat()
    }

    fn set(pair: &mut (usize, usize), old: bool, at: usize) {
        if old {
            pair.1 = at;
        } else {
            pair.0 = at;
        }
    }

    /// True when the tokens `lo..hi` of a side are one node of the tree, with or without a `,`
    /// at one end.
    fn whole(&self, old: bool, (lo, hi): (usize, usize)) -> bool {
        let side = if old { &self.old } else { &self.new };
        let Some(run) = side.get(lo..hi).filter(|run| !run.is_empty()) else {
            return false;
        };
        let (file, first) = &run[0];
        let joined = run.iter().enumerate().all(|(j, at)| &at.0 == file && at.1 == first + j);
        let Some(src) = self.stmt_tokens.source(old, file).filter(|_| joined) else {
            return false;
        };
        let last = first + run.len() - 1;
        let comma = |i: usize| src.tokens.toks[i].text == ",";
        let node = |lo: usize, end: usize| lo < end && src.nodes_at(lo).iter().any(|(hi, _)| *hi == end);
        node(*first, last + 1) || (comma(last) && node(*first, last)) || (comma(*first) && node(first + 1, last + 1))
    }

    /// The holes over a change of the site: each run of the tokens of one side under a hole
    /// that holds a token that the local diff does not pair.
    /// The tokens of `named` are no hole over a change: the statement names the thing that
    /// holds them, or they are a later use of a named hole.
    fn over_holes(&self, stmt: (usize, &str), named: &BTreeSet<At>) -> Vec<HoleOverChange> {
        [true, false].into_iter().flat_map(|old| self.over_side(stmt, old, named)).collect()
    }

    fn over_side(&self, (stmt, kind): (usize, &str), old: bool, named: &BTreeSet<At>) -> Vec<HoleOverChange> {
        let (side, written) = if old {
            (&self.old, &self.written.1)
        } else {
            (&self.new, &self.written.0)
        };
        let paired: BTreeSet<usize> = self.pairs.iter().map(|pair| if old { pair.1 } else { pair.0 }).collect();
        let runs =
            (0..side.len())
                .filter(|k| !written[*k] && (old || !named.contains(&side[*k])))
                .fold(Vec::new(), |mut runs: Vec<(usize, usize)>, k| {
                    match runs.last_mut() {
                        Some(run) if run.1 == k => run.1 = k + 1,
                        _ => runs.push((k, k + 1)),
                    }
                    runs
                });
        let stmt_tokens = self.stmt_tokens;
        runs.into_iter()
            .map(|(lo, hi)| (lo, hi, (lo..hi).filter(|k| !paired.contains(k)).count()))
            .filter(|(_, _, changed)| *changed > 0)
            .map(|(lo, hi, changed)| {
                let texts: Vec<&str> = side[lo..hi].iter().map(|at| stmt_tokens.text_of(old, at)).collect();
                HoleOverChange {
                    stmt,
                    kind: kind.to_string(),
                    old,
                    tokens: hi - lo,
                    changed,
                    at: stmt_tokens.line_of(old, &side[lo]),
                    text: texts.join(" "),
                }
            })
            .collect()
    }

    /// Adds the counts and the mixed holes of the site to the statement.
    fn add_to(&self, local: &mut Local) {
        let prefix = self.pairs.iter().enumerate().take_while(|(k, pair)| **pair == (*k, *k)).count();
        let (n, o) = (self.new.len(), self.old.len());
        let suffix = self
            .pairs
            .iter()
            .rev()
            .enumerate()
            .take_while(|(k, pair)| *k < n.min(o) && **pair == (n - 1 - k, o - 1 - k))
            .count()
            .min(self.pairs.len() - prefix);
        self.pairs.iter().enumerate().for_each(|(k, (a, b))| {
            if !self.written.0[*a] && !self.written.1[*b] {
                local.in_holes += 1;
            } else if k < prefix || k >= self.pairs.len() - suffix {
                local.context += 1;
            } else {
                local.middle += 1;
            }
        });
        let stmt_tokens = self.stmt_tokens;
        let under = |old: bool| stmt_tokens.lists(old, &stmt_tokens.covered(old, &self.hole_tokens(old)));
        let mut lists = Lists::default();
        self.pair_lists((under(true), under(false)), &mut lists);
        if lists.mixed {
            local
                .mixed
                .extend([true, false].into_iter().filter_map(|old| self.mixed_hole(old, &lists)));
        }
    }

    /// The tokens of one side under a hole: the tokens that the text of the statement does not
    /// write.
    fn under(&self, old: bool) -> Vec<At> {
        let (side, written) = if old {
            (&self.old, &self.written.1)
        } else {
            (&self.new, &self.written.0)
        };
        side.iter()
            .zip(written)
            .filter(|(_, written)| !**written)
            .map(|(at, _)| at.clone())
            .collect()
    }

    /// The tokens of one side under a hole, with each `,` between them or right after the last
    /// one that is no token of the site (a trailing `,` that does not count): a `,` follows its
    /// list element.
    fn hole_tokens(&self, old: bool) -> Vec<At> {
        let under = self.under(old);
        let side: BTreeSet<&At> = if old { self.old.iter().collect() } else { self.new.iter().collect() };
        let spans = under.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, (usize, usize)>, (file, i)| {
            let span = map.entry(file.as_str()).or_insert((*i, *i));
            *span = (span.0.min(*i), span.1.max(*i));
            map
        });
        let stmt_tokens = self.stmt_tokens;
        let comma = |(file, i): &At| {
            stmt_tokens
                .source(old, file)
                .and_then(|src| src.tokens.toks.get(*i))
                .is_some_and(|tok| tok.text == ",")
        };
        let commas = spans
            .into_iter()
            .flat_map(|(file, (lo, hi))| (lo..=hi + 1).map(move |i| (file.to_string(), i)));
        let free: Vec<At> = commas.filter(|at| !side.contains(at) && comma(at)).collect();
        [under, free].concat()
    }

    /// Pairs the lists of the two sides by one longest common run of the kinds of their list
    /// nodes; a list with no partner holds elements that change. True when a paired list holds
    /// a kept element at a depth.
    fn pair_lists(&self, (old, new): (Vec<Vec<Ref>>, Vec<Vec<Ref>>), lists: &mut Lists) -> bool {
        let stmt_tokens = self.stmt_tokens;
        let kinds = |side: bool, all: &[Vec<Ref>]| -> Vec<String> { all.iter().map(|list| stmt_tokens.list_kind(side, &list[0])).collect() };
        let (old_kinds, new_kinds) = (kinds(true, &old), kinds(false, &new));
        let pairs = Align::pairs(&StmtTokens::strs(&new_kinds), &StmtTokens::strs(&old_kinds));
        let (paired_new, paired_old): (BTreeSet<usize>, BTreeSet<usize>) = pairs.iter().copied().unzip();
        let alone = |side: bool, all: &[Vec<Ref>], paired: &BTreeSet<usize>| -> Vec<(bool, Ref)> {
            let lone = all.iter().enumerate().filter(|(k, _)| !paired.contains(k));
            lone.flat_map(|(_, list)| list.iter().map(move |el| (side, el.clone()))).collect()
        };
        lists.changed.extend(alone(true, &old, &paired_old));
        lists.changed.extend(alone(false, &new, &paired_new));
        pairs
            .iter()
            .map(|(a, b)| self.pair_elements((&old[*b], &new[*a]), lists))
            .fold(false, |any, kept| any | kept)
    }

    /// Pairs the elements of two lists: one longest common run of their texts gives the kept
    /// elements; one old and one new element of the same kind between two kept neighbors (or
    /// at one end) are a pair, and their child lists pair in turn. The list is mixed when it
    /// holds a kept element and an element that is not kept, or when a pair holds a kept
    /// element. True when the list holds a kept element at a depth.
    fn pair_elements(&self, (old, new): (&[Ref], &[Ref]), lists: &mut Lists) -> bool {
        let stmt_tokens = self.stmt_tokens;
        let texts = |side: bool, all: &[Ref]| -> Vec<String> { all.iter().map(|el| stmt_tokens.el_text(side, el)).collect() };
        let (old_texts, new_texts) = (texts(true, old), texts(false, new));
        let kept = Align::pairs(&StmtTokens::strs(&new_texts), &StmtTokens::strs(&old_texts));
        lists
            .kept
            .extend(kept.iter().flat_map(|(a, b)| [(true, old[*b].clone()), (false, new[*a].clone())]));
        let starts = std::iter::once((0, 0)).chain(kept.iter().map(|(a, b)| (a + 1, b + 1)));
        let ends = kept.iter().copied().chain(std::iter::once((new.len(), old.len())));
        let inner = starts
            .zip(ends)
            .map(|((a0, b0), (a1, b1))| self.gap((&old[b0..b1], &new[a0..a1]), lists))
            .fold(false, |any, kept| any | kept);
        let changed = old.len() + new.len() > 2 * kept.len();
        lists.mixed |= inner || (!kept.is_empty() && changed);
        inner || !kept.is_empty()
    }

    /// The elements between two kept neighbors: each one changes; one old and one new element
    /// of the same kind are a pair. A pair changes as a whole only when no element of its child
    /// lists changes (then its own tokens change). True when the pair holds a kept element.
    fn gap(&self, (old, new): (&[Ref], &[Ref]), lists: &mut Lists) -> bool {
        let stmt_tokens = self.stmt_tokens;
        let before = lists.changed.len();
        let kept = match (old, new) {
            ([a], [b]) if stmt_tokens.el_kind(true, a) == stmt_tokens.el_kind(false, b) => {
                self.pair_lists((stmt_tokens.child_lists(true, a), stmt_tokens.child_lists(false, b)), lists)
            }
            _ => false,
        };
        if lists.changed.len() == before {
            lists.changed.extend(old.iter().map(|el| (true, el.clone())));
            lists.changed.extend(new.iter().map(|el| (false, el.clone())));
        }
        kept
    }

    /// The mixed hole of one side of a mixed site: its tokens under a hole, the elements that
    /// stay, and the elements that change.
    fn mixed_hole(&self, old: bool, lists: &Lists) -> Option<MixedHole> {
        let under = self.under(old);
        under.first()?;
        let stmt_tokens = self.stmt_tokens;
        let el = |(file, i): &Ref| stmt_tokens.els(old, file).map(|els| &els.list[*i]);
        let side = |all: &[(bool, Ref)]| -> Vec<Ref> { all.iter().filter(|(side, _)| *side == old).map(|(_, el)| el.clone()).collect() };
        let changed = side(&lists.changed);
        let elements = changed
            .iter()
            .filter_map(|at| {
                Some((
                    StmtTokens::kind_word(el(at)?.kind),
                    stmt_tokens.line_of(old, &(at.0.clone(), el(at)?.lo)).1,
                ))
            })
            .collect();
        let kept = side(&lists.kept)
            .iter()
            .filter_map(|at| {
                let (lo, hi) = (el(at)?.lo, el(at)?.hi);
                let (file, first) = stmt_tokens.line_of(old, &(at.0.clone(), lo));
                Some((file, first, stmt_tokens.line_of(old, &(at.0.clone(), hi - 1)).1))
            })
            .collect();
        Some(MixedHole {
            old,
            changed: changed.len(),
            tokens: under.len(),
            kept,
            elements,
        })
    }
}

/// A list element of one side: its file and its index in the elements of the file.
pub(crate) type Ref = (String, usize);

/// The elements that the rule of the mixed holes pairs at one site: true for the old side.
#[derive(Default)]
struct Lists {
    changed: Vec<(bool, Ref)>,
    kept: Vec<(bool, Ref)>,
    /// True when a list holds a kept element and an element that is not kept, or a pair holds a
    /// kept element.
    mixed: bool,
}

impl StmtTokens<'_> {
    /// The list elements of a file of one side.
    pub(crate) fn els(&self, old: bool, file: &str) -> Option<&Els> {
        if old {
            self.pairs.old_els.get(file)
        } else {
            self.pairs.new_els.get(file)
        }
    }

    /// The elements of one side whose tokens are all in `toks`.
    pub(crate) fn covered(&self, old: bool, toks: &[At]) -> BTreeSet<Ref> {
        let by_file = toks.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, Vec<usize>>, (file, i)| {
            map.entry(file.as_str()).or_default().push(*i);
            map
        });
        let found = by_file.into_iter().filter_map(|(file, mut toks)| {
            toks.sort_unstable();
            let els = self.els(old, file)?;
            let around: BTreeSet<usize> = toks
                .iter()
                .flat_map(|tok| std::iter::successors(els.at_tok(*tok), |i| els.list[*i].parent))
                .collect();
            let count = |lo: usize, hi: usize| toks.partition_point(|t| *t < hi) - toks.partition_point(|t| *t < lo);
            let full = around
                .into_iter()
                .filter(|i| count(els.list[*i].lo, els.list[*i].hi) == els.list[*i].hi - els.list[*i].lo);
            Some(full.map(|i| (file.to_string(), i)).collect::<Vec<Ref>>())
        });
        found.flatten().collect()
    }

    /// The elements of a set whose parent element is not in the set.
    pub(crate) fn top(&self, old: bool, set: &BTreeSet<Ref>) -> Vec<Ref> {
        let parent = |(file, i): &Ref| self.els(old, file).and_then(|els| els.list[*i].parent).map(|p| (file.clone(), p));
        set.iter().filter(|el| parent(el).is_none_or(|p| !set.contains(&p))).cloned().collect()
    }

    /// The top elements of a set, by list, in the order of the start of the list.
    fn lists(&self, old: bool, set: &BTreeSet<Ref>) -> Vec<Vec<Ref>> {
        let top = self.top(old, set);
        let lists = top.into_iter().fold(BTreeMap::new(), |mut map: BTreeMap<(String, usize), Vec<Ref>>, el| {
            let list = self.els(old, &el.0).map_or(0, |els| els.list[el.1].list);
            map.entry((el.0.clone(), list)).or_default().push(el);
            map
        });
        lists.into_values().collect()
    }

    /// The child lists of an element, in the order of the start of the list.
    fn child_lists(&self, old: bool, (file, at): &Ref) -> Vec<Vec<Ref>> {
        let Some(els) = self.els(old, file) else {
            return Vec::new();
        };
        let hi = els.list[*at].hi;
        let below = els.list.iter().enumerate().skip(at + 1).take_while(|(_, el)| el.lo < hi);
        let children = below.filter(|(_, el)| el.parent == Some(*at));
        let lists = children.fold(BTreeMap::new(), |mut map: BTreeMap<usize, Vec<Ref>>, (i, el)| {
            map.entry(el.list).or_default().push((file.clone(), i));
            map
        });
        lists.into_values().collect()
    }

    /// The text of an element: its tokens.
    fn el_text(&self, old: bool, (file, at): &Ref) -> String {
        let (Some(els), Some(src)) = (self.els(old, file), self.source(old, file)) else {
            return String::new();
        };
        let el = &els.list[*at];
        let texts: Vec<&str> = src.tokens.toks[el.lo..el.hi].iter().map(|tok| tok.text.as_str()).collect();
        texts.join(" ")
    }

    fn el_kind(&self, old: bool, (file, at): &Ref) -> Option<SyntaxKind> {
        self.els(old, file).map(|els| els.list[*at].kind)
    }

    /// The kind of the list node of an element (the kind of the element for a doc line).
    fn list_kind(&self, old: bool, (file, at): &Ref) -> String {
        let el = self.els(old, file).map(|els| &els.list[*at]);
        let kind = el.map(|el| {
            el.node
                .as_ref()
                .and_then(semilla_syntax::rs::SyntaxNode::parent)
                .map_or(el.kind, |list| list.kind())
        });
        format!("{kind:?}")
    }

    fn kind_word(kind: SyntaxKind) -> String {
        format!("{kind:?}").to_lowercase()
    }

    fn strs(all: &[String]) -> Vec<&str> {
        all.iter().map(String::as_str).collect()
    }
}

impl Mixed {
    /// The count of the elements that change under the mixed holes.
    #[must_use]
    pub(crate) fn changed(&self) -> usize {
        self.holes.iter().map(|hole| hole.changed).sum()
    }

    /// The answer of the check: the elements that stay under the holes, the count of the
    /// elements that change, and the elements that change under them.
    #[must_use]
    pub(crate) fn reason(&self) -> String {
        let side = |old: bool| {
            let kept: Vec<&(String, usize, usize)> = self.holes.iter().filter(|hole| hole.old == old).flat_map(|hole| &hole.kept).collect();
            let word = if old { "old" } else { "new" };
            let (file, first, last) = kept.first()?;
            let one_file = kept.iter().all(|(other, _, _)| other == file);
            let range = |(first, last): (&usize, &usize)| if first == last { first.to_string() } else { format!("{first}-{last}") };
            let ranges: Vec<String> = kept.iter().take(SHOWN).map(|(_, first, last)| range((first, last))).collect();
            let more = kept.len().saturating_sub(SHOWN);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            Some(if one_file && kept.len() == 1 && first == last {
                format!("{word} \"{file}\" line {first}")
            } else if one_file {
                format!("{word} \"{file}\" lines {}{more}", ranges.join(", "))
            } else {
                let at: Vec<String> = kept
                    .iter()
                    .take(SHOWN)
                    .map(|(file, first, last)| format!("\"{file}\" {}", range((first, last))))
                    .collect();
                format!("{word} {}{more}", at.join(", "))
            })
        };
        let at: Vec<String> = [side(true), side(false)].into_iter().flatten().collect();
        let mut elements: Vec<String> = self
            .holes
            .iter()
            .flat_map(|hole| {
                let word = if hole.old { "old" } else { "new" };
                hole.elements.iter().map(move |(kind, line)| format!("{kind} ({word} line {line})"))
            })
            .collect();
        let more = elements.len().saturating_sub(SHOWN);
        elements.truncate(SHOWN);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        format!(
            "the hole {} holds list elements that stay ({}) and {} list element(s) that change with no statement; it changes: {}{more}",
            if self.holes.len() > 1 {
                "of each of its sides"
            } else {
                "of the statement"
            },
            at.join(", "),
            self.changed(),
            elements.join(", ")
        )
    }
}
