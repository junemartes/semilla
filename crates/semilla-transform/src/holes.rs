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
//! - A KEPT RUN is a run of the pairs of the local diff that are next to each other in O and
//!   next to each other in N, each one under a hole or each one written, on each side. A WORD
//!   is a name, a keyword, a literal, or a lifetime. A kept token is KEPT CODE only in a kept
//!   run with two words or more; the map calls each other kept token removed and added.
//! - A HOLE is a run of the tokens of one side that the text of the statement does not write.
//!   It is MIXED when it holds kept code and a token that the local diff changes.
//! - The CONTEXT of a site is the kept tokens from its first position on and back from its last
//!   position. A kept pair outside a hole between them is kept code in the MIDDLE.

use std::collections::BTreeSet;

use semilla_syntax::rs::{AstNode, SyntaxKind, ast};

use crate::exact::{Align, At, Census};
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::mapcount::Sides;

/// A hole that holds code that stays and a change.
#[derive(Clone, Debug)]
pub struct MixedHole {
    /// True for a hole of the old side.
    pub old: bool,
    /// The words that the local diff keeps under the hole.
    pub kept: Vec<String>,
    /// The count of the tokens under the hole that the local diff changes.
    pub changed: usize,
    /// The count of the tokens under the hole.
    pub tokens: usize,
    /// The file, the first line, and the last line (from 1) of the hole.
    pub lines: (String, usize, usize),
    /// The kind and the line of each smallest element that holds a changed token.
    pub elements: Vec<(String, usize)>,
}

/// A statement with a mixed hole.
#[derive(Clone, Debug)]
pub struct Mixed {
    pub stmt: usize,
    pub holes: Vec<MixedHole>,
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
    /// The largest elements in the middle whose tokens are all kept pairs.
    pub(crate) elements: Vec<(String, usize)>,
    /// The count of the holes with a change and no kept code that hold a token that the local
    /// diff pairs outside the kept code (a lone equal word or mark).
    pub(crate) whole_parts: usize,
}

/// The texts of the elements that a report names.
const SHOWN: usize = 3;

/// The count of the tokens that the search of the smallest element of a token reads back.
const BACK: usize = 400;

impl Census<'_> {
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
    pub(crate) fn of(locals: Vec<Local>) -> Vec<Mixed> {
        locals
            .into_iter()
            .filter(|local| !local.mixed.is_empty())
            .map(|local| Mixed {
                stmt: local.stmt,
                holes: local.mixed,
            })
            .collect()
    }
}

impl Census<'_> {
    /// The local diffs of one statement; `many` is true for a statement with more than one edit.
    fn local(&self, stmt: &Stmt, (made, removed): (&[At], &[At]), many: bool) -> Local {
        let doc = matches!(stmt.op, Op::Doc(_) | Op::Text { .. } | Op::Comment { .. } | Op::MoveComment { .. });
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
            let written = (!doc).then(|| self.writes(&stmt.op, (&new, &old), 1)).flatten();
            let written = written.unwrap_or_else(|| (vec![true; new.len()], vec![true; old.len()]));
            let mut site = Site {
                census: self,
                new,
                old,
                written,
                pairs: Vec::new(),
                lone: (BTreeSet::new(), BTreeSet::new()),
            };
            site.diff();
            site.add_to(&mut local);
        }
        local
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
    fn new_bounds(&self, file: &str, (lo, hi): (usize, usize)) -> Option<(String, usize, usize)> {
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

/// One site of a statement and its local diff.
struct Site<'c, 'a> {
    census: &'c Census<'a>,
    new: Vec<At>,
    old: Vec<At>,
    /// For each token of N and of O: true when the text of the statement writes it.
    written: (Vec<bool>, Vec<bool>),
    /// The pairs of the kept code of the local diff: (index in N, index in O), in order.
    pairs: Vec<(usize, usize)>,
    /// The tokens of O and of N that the local diff pairs outside the kept code.
    lone: (BTreeSet<usize>, BTreeSet<usize>),
}

impl Site<'_, '_> {
    fn texts(&self, old: bool) -> Vec<&str> {
        let side = if old { &self.old } else { &self.new };
        side.iter().map(|at| self.census.text_of(old, at)).collect()
    }

    /// The local diff: one longest common run, with each one-side run at its place.
    fn diff(&mut self) {
        if self.new.is_empty() || self.old.is_empty() {
            return;
        }
        self.pairs = Align::pairs(&self.texts(false), &self.texts(true));
        (0..=self.pairs.len()).for_each(|k| self.slide(k));
        self.keep_code();
    }

    /// Keeps the pairs of the kept runs with two words or more; the other pairs are lone.
    fn keep_code(&mut self) {
        let texts = self.texts(false);
        let (new, old) = &self.written;
        let runs = self
            .pairs
            .chunk_by(|p, q| q.0 == p.0 + 1 && q.1 == p.1 + 1 && new[p.0] == new[q.0] && old[p.1] == old[q.1]);
        let (code, lone): (Vec<_>, Vec<_>) = runs.partition(|run| run.iter().filter(|(a, _)| Align::word(texts[*a])).count() >= 2);
        self.lone = lone.concat().into_iter().map(|(a, b)| (b, a)).unzip();
        self.pairs = code.concat();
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
        let Some(src) = self.census.source(old, file).filter(|_| joined) else {
            return false;
        };
        let last = first + run.len() - 1;
        let comma = |i: usize| src.tokens.toks[i].text == ",";
        let node = |lo: usize, end: usize| lo < end && src.nodes_at(lo).iter().any(|(hi, _)| *hi == end);
        node(*first, last + 1) || (comma(last) && node(*first, last)) || (comma(*first) && node(first + 1, last + 1))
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
        let mut middle = BTreeSet::new();
        self.pairs.iter().enumerate().for_each(|(k, (a, b))| {
            if !self.written.0[*a] && !self.written.1[*b] {
                local.in_holes += 1;
            } else if k < prefix || k >= self.pairs.len() - suffix {
                local.context += 1;
            } else {
                local.middle += 1;
                middle.insert(self.new[*a].clone());
            }
        });
        local.elements.extend(self.middle_elements(&middle));
        let kept: (BTreeSet<usize>, BTreeSet<usize>) = self.pairs.iter().copied().unzip();
        for old in [true, false] {
            let kept = if old { &kept.1 } else { &kept.0 };
            self.holes(old).into_iter().for_each(|hole| self.class(old, &hole, kept, local));
        }
    }

    /// The runs of the tokens of one side that the text does not write.
    fn holes(&self, old: bool) -> Vec<Vec<usize>> {
        let written = if old { &self.written.1 } else { &self.written.0 };
        written.iter().enumerate().fold(Vec::new(), |mut runs: Vec<Vec<usize>>, (k, w)| {
            match runs.last_mut() {
                _ if *w => {}
                Some(run) if run.last() == Some(&(k - 1)) => run.push(k),
                _ => runs.push(vec![k]),
            }
            runs
        })
    }

    /// The class of one hole: a mixed hole goes to the statement; a hole with a change, no kept
    /// code, and a token that the local diff pairs is a whole part.
    fn class(&self, old: bool, hole: &[usize], kept: &BTreeSet<usize>, local: &mut Local) {
        let side = if old { &self.old } else { &self.new };
        let census = self.census;
        let words: Vec<String> = hole
            .iter()
            .filter(|k| kept.contains(k))
            .map(|k| census.text_of(old, &side[*k]))
            .filter(|text| Align::word(text))
            .map(str::to_string)
            .collect();
        let changed: Vec<usize> = hole.iter().copied().filter(|k| !kept.contains(k)).collect();
        if changed.is_empty() {
            return;
        }
        if !hole.iter().any(|k| kept.contains(k)) {
            let lone = if old { &self.lone.0 } else { &self.lone.1 };
            local.whole_parts += usize::from(hole.iter().any(|k| lone.contains(k)));
            return;
        }
        let line = |k: usize| census.line_of(old, &side[k]);
        let (first, last) = (line(hole[0]), line(hole[hole.len() - 1]));
        let mut elements: Vec<(String, usize)> = changed.iter().filter_map(|k| self.element_of(old, &side[*k])).collect();
        elements.dedup();
        local.mixed.push(MixedHole {
            old,
            kept: words,
            changed: changed.len(),
            tokens: hole.len(),
            lines: (first.0, first.1, last.1),
            elements,
        });
    }

    /// The kind and the line of the smallest element that holds a token.
    fn element_of(&self, old: bool, (file, at): &At) -> Option<(String, usize)> {
        let src = self.census.source(old, file)?;
        let (lo, kind) = (at.saturating_sub(BACK)..=*at).rev().find_map(|lo| {
            let around = src.nodes_at(lo).iter().filter(|(hi, kind)| *hi > *at && Site::element_kind(*kind));
            around.min_by_key(|(hi, _)| *hi).map(|(_, kind)| (lo, *kind))
        })?;
        Some((format!("{kind:?}").to_lowercase(), self.census.line_of(old, &(file.clone(), lo)).1))
    }

    /// The largest elements whose new tokens are all kept pairs in the middle of the site.
    fn middle_elements(&self, middle: &BTreeSet<At>) -> Vec<(String, usize)> {
        let census = self.census;
        let found = middle
            .iter()
            .filter_map(|(file, lo)| Some((file, *lo, census.source(false, file)?)))
            .flat_map(|(file, lo, src)| {
                let inside = move |hi: usize| (lo..hi).all(|i| middle.contains(&(file.clone(), i)));
                let nodes = src.nodes_at(lo).iter().filter(move |(hi, kind)| Site::element_kind(*kind) && inside(*hi));
                nodes.map(move |(hi, kind)| ((file.clone(), lo, *hi), *kind))
            });
        let mut found: Vec<((String, usize, usize), SyntaxKind)> = found.collect();
        found.sort_by(|a, b| (&a.0.0, a.0.1, std::cmp::Reverse(a.0.2)).cmp(&(&b.0.0, b.0.1, std::cmp::Reverse(b.0.2))));
        let largest = found
            .into_iter()
            .fold(Vec::new(), |mut kept: Vec<((String, usize, usize), SyntaxKind)>, (span, kind)| {
                let inside = kept.last().is_some_and(|(outer, _)| outer.0 == span.0 && span.2 <= outer.2);
                if !inside {
                    kept.push((span, kind));
                }
                kept
            });
        largest
            .into_iter()
            .map(|((file, lo, _), kind)| (format!("{kind:?}").to_lowercase(), census.line_of(false, &(file, lo)).1))
            .collect()
    }

    /// True for the kind of an element: a statement, an arm, an item, a block, a closure, a
    /// call with its arguments, or an operator expression.
    fn element_kind(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::LET_STMT
                | SyntaxKind::EXPR_STMT
                | SyntaxKind::MATCH_ARM
                | SyntaxKind::BLOCK_EXPR
                | SyntaxKind::CLOSURE_EXPR
                | SyntaxKind::CALL_EXPR
                | SyntaxKind::METHOD_CALL_EXPR
                | SyntaxKind::MACRO_CALL
                | SyntaxKind::BIN_EXPR
                | SyntaxKind::PREFIX_EXPR
                | SyntaxKind::RECORD_FIELD
                | SyntaxKind::RECORD_EXPR_FIELD
                | SyntaxKind::VARIANT
        ) || ast::Item::can_cast(kind)
            || ast::AssocItem::can_cast(kind)
    }
}

impl Mixed {
    /// The count of the tokens that change under the mixed holes.
    #[must_use]
    pub fn changed(&self) -> usize {
        self.holes.iter().map(|hole| hole.changed).sum()
    }

    /// The least count of the kept words of a mixed hole of the statement.
    #[must_use]
    pub fn kept_words(&self) -> usize {
        self.holes.iter().map(|hole| hole.kept.len()).min().unwrap_or_default()
    }

    /// The answer of the check: where the holes are, the count of the changed tokens, and the
    /// elements that change under them.
    #[must_use]
    pub fn reason(&self) -> String {
        let side = |old: bool| {
            let mut lines = self.holes.iter().filter(|hole| hole.old == old).map(|hole| &hole.lines);
            let first = lines.next()?;
            let last = lines.next_back().unwrap_or(first);
            let word = if old { "old" } else { "new" };
            Some(if first.0 == last.0 && first.1 == last.2 {
                format!("{word} \"{}\" line {}", first.0, first.1)
            } else {
                format!("{word} \"{}\" lines {}-{}", first.0, first.1, last.2.max(first.2))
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
            "the hole {} holds code that stays ({}) with {} changed token(s) that no statement states; it changes: {}{more}",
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
