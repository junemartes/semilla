//! The local diff of each site of a statement and the class of each hole (see "A hole is
//! context" in `README.md`).
//!
//! - A SITE of a statement is one edit of it in the old tree, with the new code between the
//!   images of the kept old tokens next to the edit. O is the list of the old tokens that the
//!   statement removes at the site; N is the list of the new tokens that it makes there. A
//!   token that the map keeps (also through a named hole) is in neither.
//! - The LOCAL DIFF of a site is one longest common run of the texts of O and N. A run of the
//!   changed tokens of one side that can move between equal places takes the first place (the
//!   place of the run, then one token back, one token on, two back, ...) where it is a whole
//!   node of the tree, with or without a `,` at one end; with no such place, the run stays. The
//!   local diff gives the counts of the `map:` line and the changed tokens of the proof of a
//!   form; it does not decide the class of a hole.
//! - The CONTEXT of a site is the kept tokens of the local diff from its first position on and
//!   back from its last position. A kept pair outside a hole between them is written again in
//!   the MIDDLE.
//! - The CLASS of a hole of a statement with two sides (`replace`, `rewrite`, `wrap`, an
//!   extract, `move { … } => { … } to let`) comes from the ranges of its match (`SiteHoles`):
//!   the k-th run `…` of OLD and the k-th run `…` of NEW at a site are one hole. Its code is the
//!   code in its range that the statement removes (OLD) or makes (NEW); a token that a different
//!   statement changes is a token of that statement, so the test is on the composition. A hole
//!   is context when its code is equal on the two sides, else it is a HOLE OVER A CHANGE. A run
//!   with no partner, and a named hole of OLD that NEW does not use, hold code that changes. A
//!   named hole that NEW uses carries its code: it is context.
//! - The code under a hole is a list of UNITS: its tokens (a doc comment is a token) and its
//!   comment units, in their order. A comment line under a hole counts as a token does.
//! - A NEW that the check reads from the new tree takes the docs, the attributes, and the
//!   comments above the new site in place of those above the old site: that code (the LEAD)
//!   is one more hole, with no comment that the text of the statement writes.
//! - A `replace` or a `rewrite` with an empty side names one whole removed (or added) thing: a
//!   hole in it abbreviates the thing and is no hole over a change.

use std::collections::{BTreeMap, BTreeSet};

use crate::elems::Els;
use crate::intent::{Entry, Op, Parser, Stmt};
use crate::mapcount::Sides;
use crate::stmttokens::{Align, At, StmtTokens};

/// The counts of the local diffs of one statement.
#[derive(Clone, Debug, Default)]
pub(crate) struct Local {
    pub(crate) stmt: usize,
    /// The kept pairs with both tokens under a hole.
    pub(crate) in_holes: usize,
    /// The kept pairs of the context.
    pub(crate) context: usize,
    /// The kept pairs in the middle, outside a hole.
    pub(crate) middle: usize,
    /// The old and the new token of each kept pair in the middle, outside a hole: code that
    /// the statement writes again on its two sides.
    pub(crate) kept: Vec<(At, At)>,
    /// The holes over a change of a statement with two sides.
    pub(crate) over: Vec<HoleOverChange>,
    /// The tokens of each site that the local diff does not pair: true for an old token.
    pub(crate) changed: Vec<(bool, At)>,
    /// The tokens of each site that the local diff pairs: the CONTEXT of the statement, which
    /// it writes on its two sides with equal text at its place. True for an old token.
    pub(crate) paired: Vec<(bool, At)>,
    /// The old and the new token of each place of a site where the local diff changes exactly
    /// one token to one token.
    pub(crate) swaps: Vec<(At, At)>,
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
    /// The count of the units under the hole: the tokens and the comment units.
    pub tokens: usize,
    /// The count of the units under the hole that the local diff does not pair.
    pub changed: usize,
    /// True when only the comment lines and the doc lines under the hole differ on the two
    /// sides: the other tokens are equal.
    pub comments: bool,
    /// The file and the line (from 1) of the first token under the hole.
    pub at: (String, usize),
    /// The first and the last line (from 1) of the code under the hole.
    pub lines: (usize, usize),
    /// The texts of the tokens under the hole, joined by a space.
    pub text: String,
}

/// The CONTEXT of the statements of an accepted file: the one source of the tokens that a
/// statement writes on its two sides with equal text at its place (see "The places of the view
/// lines" in `README.md`). The changed tokens of a statement are the tokens that it removes or
/// makes minus its context. The view, the properties of the view lines, and the `map:` line
/// read it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    /// The tokens that the local diff of their statement pairs: true for an old token.
    pub(crate) tokens: BTreeSet<(bool, At)>,
    /// The old and the new token of each place where the local diff of a statement changes
    /// exactly one token to one token.
    pub(crate) swaps: Vec<(At, At)>,
}

impl StmtTokens<'_> {
    /// The context of each statement, from the local diffs.
    pub(crate) fn context(&self) -> Context {
        let locals = self.locals(&self.sides());
        let tokens = locals.iter().flat_map(|local| local.paired.iter().cloned()).collect();
        let swaps = locals.into_iter().flat_map(|local| local.swaps).collect();
        Context { tokens, swaps }
    }

    /// The local diffs of each statement, in the order of the intent file.
    pub(crate) fn locals(&self, sides: &Sides) -> Vec<Local> {
        let entries = Parser::parse(self.text, self.lang());
        let mut stmts = Vec::new();
        Entry::stmts(&entries, &mut stmts);
        let (made, removed, counts) = (&sides.made, &sides.removed, self.edit_counts());
        let copies = Copied::of(&stmts);
        let none = Vec::new();
        stmts
            .iter()
            .filter(|stmt| made.contains_key(&stmt.id) || removed.contains_key(&stmt.id))
            .map(|stmt| {
                let many = counts.get(&stmt.id).is_some_and(|count| *count > 1);
                let copy = copies.get(&stmt.id).map(|copy| self.copied(*copy));
                let sides: (&[At], &[At]) = (made.get(&stmt.id).unwrap_or(&none), removed.get(&stmt.id).unwrap_or(&none));
                self.local(stmt, sides, (many, copy.as_ref()))
            })
            .collect()
    }

    /// The old tokens and the old comment units that a `copy` carries into the new tree.
    fn copied(&self, copy: usize) -> Copied {
        let of_copy = |prov: &crate::trace::Prov| match prov {
            crate::trace::Prov::Old {
                file,
                index,
                carry: crate::trace::Carry::Copy(by),
            } if *by == copy => Some((file.clone(), *index)),
            _ => None,
        };
        let carried = |provs: &[crate::trace::Prov]| -> Vec<At> { provs.iter().filter_map(of_copy).collect() };
        // The separators at the end of a list that the copy keeps, which do not count in the compare.
        let free = self.pairs.map.free.values().flat_map(|free| free.kept.values().filter_map(of_copy));
        let (toks, comments) = self
            .pairs
            .map
            .toks
            .values()
            .map(|(toks, comments)| (carried(toks), carried(comments)))
            .unzip::<_, _, Vec<_>, Vec<_>>();
        Copied {
            copy,
            toks: toks.into_iter().flatten().chain(free).collect(),
            comments: comments.into_iter().flatten().collect(),
        }
    }

    /// The old tokens that a statement inside a `copy` takes away from the copied code: the
    /// tokens of its edits that the copy does not carry and that no edit of a different
    /// statement inside them holds.
    fn removed_in_copy(&self, stmt: usize, copied: &Copied) -> Vec<At> {
        let map = &self.pairs.map;
        let edits = self.edit_ranges(stmt);
        let others: Vec<(&String, usize, usize)> = (map.edits.iter())
            .filter_map(|(file, edits)| Some((file, edits, map.old.get(file)?)))
            .flat_map(|(file, edits, src)| {
                let others = edits.iter().filter(move |edit| edit.2 != stmt && edit.2 != copied.copy);
                others.map(move |edit| {
                    let (lo, hi) = src.tokens.range_of(edit.0, edit.1);
                    (file, lo, hi)
                })
            })
            .collect();
        let inner = |file: &String, i: usize| {
            others.iter().any(|(to, lo, hi)| {
                *to == file && *lo <= i && i < *hi && edits.iter().any(|(at, a, b)| at == to && a <= lo && hi <= b && (a, b) != (lo, hi))
            })
        };
        let tokens = edits.iter().flat_map(|(file, lo, hi)| (*lo..*hi).map(move |i| ((*file).clone(), i)));
        tokens
            .filter(|at| !copied.toks.contains(at) && !inner(&at.0, at.1))
            .collect::<BTreeSet<At>>()
            .into_iter()
            .collect()
    }
}

/// The old tokens and the old comment units that one `copy` carries into the new tree. A
/// statement inside the copy takes away from the copied code each old token of its edits that
/// the copy does not carry: that is the old side of its holes.
pub(crate) struct Copied {
    copy: usize,
    toks: BTreeSet<At>,
    comments: BTreeSet<At>,
}

impl Copied {
    /// The `copy` around each statement inside a `copy`, by the statement.
    fn of(stmts: &[&Stmt]) -> BTreeMap<usize, usize> {
        let copies = stmts.iter().filter(|stmt| matches!(stmt.op, Op::Copy { .. }));
        copies
            .flat_map(|copy| {
                let mut inner = Vec::new();
                Entry::stmts(copy.op.inner(), &mut inner);
                inner.into_iter().map(|stmt| (stmt.id, copy.id)).collect::<Vec<_>>()
            })
            .collect()
    }
}

impl StmtTokens<'_> {
    /// The local diffs of one statement; `many` is true for a statement with more than one edit,
    /// and `copy` is the code that the `copy` around the statement carries.
    fn local(&self, stmt: &Stmt, (made, removed): (&[At], &[At]), (many, copy): (bool, Option<&Copied>)) -> Local {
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
            local.paired.extend(site.paired());
            local.swaps.extend(site.swaps());
            site.add_to(&mut local);
        }
        if let Some(kind) = sided {
            local.over = self.over_holes((stmt, kind), (made, removed), copy);
        }
        local
    }

    /// The holes over a change of a statement with two sides, from the ranges of its match: at
    /// each site, the k-th run `…` of OLD and the k-th run `…` of NEW are one hole. The code
    /// under a hole is the code in its range that the statement removes (OLD) or makes (NEW): a
    /// token that a different statement changes is a token of that statement. A hole is context
    /// when its code is equal on the two sides. A run with no partner on the other side and a
    /// named hole of OLD whose code goes (NEW does not use it) hold code that changes.
    /// A site of the statement inside a different site of it (`rewrite { f($a) } => { g($a) }`
    /// over `f(f(1))`) changes its own tokens: they are no code under a hole of the outer site.
    /// A statement inside a `copy` changes the copied code: the old side of its holes is the old
    /// code that the copy does not carry (see [`Copied`]).
    fn over_holes(&self, (statement, kind): (&Stmt, &str), (made, removed): (&[At], &[At]), copy: Option<&Copied>) -> Vec<HoleOverChange> {
        if statement.op.one_side() {
            return Vec::new();
        }
        let stmt = statement.id;
        let in_copy = copy.map_or_else(Vec::new, |copied| self.removed_in_copy(stmt, copied));
        let edits = self.edit_ranges(stmt);
        let nested = edits.iter().filter(|(file, lo, hi)| {
            let outer = |(to, a, b): &&(&String, usize, usize)| to == file && a <= lo && hi <= b && (a, b) != (lo, hi);
            edits.iter().any(|other| outer(&other))
        });
        let nested: Vec<Nested> = nested
            .map(|(file, lo, hi)| ((*file).clone(), *lo, *hi, self.new_bounds(file, (*lo, *hi))))
            .collect();
        // A later place of a name that occurs again in OLD is a test of equal code: the code
        // there and each site in it are no code under a hole.
        let records: Vec<&crate::trace::SiteHoles> = self.pairs.map.holes.iter().filter(|holes| holes.stmt == stmt).collect();
        let again: Vec<(&String, usize, usize)> = (records.iter())
            .flat_map(|holes| {
                let first = |range: &&(usize, usize)| holes.old_runs.contains(range) || holes.old_named.contains(range);
                holes
                    .old
                    .1
                    .iter()
                    .filter(move |range| !first(range))
                    .map(|(lo, hi)| (&holes.old.0, *lo, *hi))
            })
            .collect();
        let in_again = |(file, i): &&At| again.iter().any(|(to, lo, hi)| *to == file && lo <= i && i < hi);
        let inner_old = |at: &&At| in_again(at) || nested.iter().any(|(to, lo, hi, _)| to == &at.0 && *lo <= at.1 && at.1 < *hi);
        let inner_new = |(file, i): &&At| (nested.iter().filter_map(|(.., new)| new.as_ref())).any(|(to, lo, hi)| to == file && lo <= i && i < hi);
        let mine: (BTreeSet<&At>, BTreeSet<&At>) = (
            removed.iter().chain(&in_copy).filter(|at| !inner_old(at)).collect(),
            made.iter().filter(|at| !inner_new(at)).collect(),
        );
        let under = Under {
            stmt_tokens: self,
            stmt,
            mine,
            written: Under::written(&statement.op),
            copied: copy.map(|copied| &copied.comments),
        };
        let holes = records.iter().flat_map(|holes| under.pairs(holes));
        holes.flat_map(|pair| self.hole_over_change((stmt, kind), &pair)).collect()
    }

    /// The sides of one hole that hold code that changes: none when the code under the hole is
    /// equal on the two sides. The count `changed` of a side is its units with no partner in one
    /// longest common run of the two sides.
    fn hole_over_change(&self, (stmt, kind): (usize, &str), (old, new): &(Vec<Unit>, Vec<Unit>)) -> Vec<HoleOverChange> {
        let texts = |is_old: bool, side: &[Unit]| -> Vec<String> { side.iter().map(|unit| self.unit_text(is_old, unit)).collect() };
        let (old_texts, new_texts) = (texts(true, old), texts(false, new));
        if old_texts == new_texts {
            return Vec::new();
        }
        let code = |is_old: bool, side: &[Unit]| -> Vec<String> {
            let code = side.iter().filter(|unit| !self.is_comment(is_old, unit));
            code.map(|unit| self.unit_text(is_old, unit)).collect()
        };
        let comments = code(true, old) == code(false, new);
        let (old_refs, new_refs): (Vec<&str>, Vec<&str>) = (
            old_texts.iter().map(String::as_str).collect(),
            new_texts.iter().map(String::as_str).collect(),
        );
        let pairs = Align::pairs(&new_refs, &old_refs);
        let side = |is_old: bool, all: &[Unit], texts: &[&str]| {
            let changed = all.len() - pairs.len();
            (changed > 0).then(|| HoleOverChange {
                stmt,
                kind: kind.to_string(),
                old: is_old,
                tokens: all.len(),
                changed,
                comments,
                at: self.unit_line(is_old, &all[0]),
                lines: (self.unit_line(is_old, &all[0]).1, self.unit_line(is_old, &all[all.len() - 1]).1),
                text: texts.join(" "),
            })
        };
        [side(true, old, &old_refs), side(false, new, &new_refs)].into_iter().flatten().collect()
    }

    /// The text of a unit: the text of a token, or the text of a comment unit with its spaces
    /// cut to one.
    fn unit_text(&self, old: bool, (comment, at): &Unit) -> String {
        if !*comment {
            return self.text_of(old, at).to_string();
        }
        let range = self.source(old, &at.0).and_then(|src| src.tokens.comment_units().get(at.1).copied());
        let text = |(lo, hi): (usize, usize)| self.source(old, &at.0).map_or("", |src| &src.tokens.text[lo..hi]);
        crate::pattern::Pattern::normal(range.map_or("", text))
    }

    /// True for a comment unit and for a doc comment token.
    fn is_comment(&self, old: bool, (comment, at): &Unit) -> bool {
        let doc = |src: &crate::source::Source| src.tokens.toks[at.1].class == crate::lex::Class::Doc;
        *comment || self.source(old, &at.0).is_some_and(doc)
    }

    /// The file and the line (from 1) of a unit.
    fn unit_line(&self, old: bool, (comment, at): &Unit) -> (String, usize) {
        if !*comment {
            return self.line_of(old, at);
        }
        let line = |src: &crate::source::Source| src.tokens.comment_units().get(at.1).map_or(0, |(lo, _)| src.tokens.line(*lo));
        (at.0.clone(), self.source(old, &at.0).map_or(0, line))
    }

    /// The sites of a statement: the removed tokens of each edit and the made tokens between
    /// the images of the kept tokens next to it. A statement with one edit or none has one
    /// site; the tokens of no edit form one more site.
    fn sites(&self, id: usize, (made, removed): (&[At], &[At])) -> Vec<(Vec<At>, Vec<At>)> {
        let edits = self.edit_ranges(id);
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

    /// The old file and the token range of each edit of a statement.
    fn edit_ranges(&self, id: usize) -> Vec<(&String, usize, usize)> {
        let map = &self.pairs.map;
        map.edits
            .iter()
            .filter_map(|(file, edits)| Some((file, edits, map.old.get(file)?)))
            .flat_map(|(file, edits, src)| {
                let mine = edits.iter().filter(move |edit| edit.2 == id);
                mine.map(move |edit| {
                    let (lo, hi) = src.tokens.range_of(edit.0, edit.1);
                    (file, lo, hi)
                })
            })
            .collect()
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
    /// True for a `replace` or a `rewrite` with an empty side: the statement names one whole
    /// removed (or added) thing, as a `remove` (or an `add`) does, and a hole in it abbreviates
    /// that thing.
    fn one_side(&self) -> bool {
        match self {
            Op::Replace { old, new, .. } | Op::Rewrite { old, new, .. } => old.text.trim().is_empty() || new.text.trim().is_empty(),
            _ => false,
        }
    }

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

    /// The local diff: the alignment of the trees (see `treealign.rs`) when each side is in one
    /// file, else one longest common run of the token texts; then each one-side run at its
    /// place.
    fn diff(&mut self) {
        if self.new.is_empty() || self.old.is_empty() {
            return;
        }
        let common = Align::pairs(&self.texts(false), &self.texts(true));
        self.pairs = self.tree_pairs(&common).unwrap_or(common);
        (0..=self.pairs.len()).for_each(|k| self.slide(k));
    }

    /// The pairs of the alignment of the trees, when the tokens of each side are in one file
    /// and the trees pair as many tokens as one longest common run `common` of the texts.
    fn tree_pairs(&self, common: &[(usize, usize)]) -> Option<Vec<(usize, usize)>> {
        let file = |side: &[At]| side.iter().all(|at| at.0 == side[0].0).then(|| side[0].0.clone());
        let (old_file, new_file) = (file(&self.old)?, file(&self.new)?);
        let sources = (self.stmt_tokens.source(true, &old_file)?, self.stmt_tokens.source(false, &new_file)?);
        let toks = |side: &[At]| -> Vec<usize> { side.iter().map(|at| at.1).collect() };
        let pairs = crate::treealign::TreeAlign::pairs(sources, (&toks(&self.old), &toks(&self.new)))?;
        (pairs.len() >= common.len()).then_some(pairs)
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

    /// The tokens of the two sides that the local diff pairs: true for an old token.
    fn paired(&self) -> Vec<(bool, At)> {
        let old = self.pairs.iter().map(|(_, o)| (true, self.old[*o].clone()));
        old.chain(self.pairs.iter().map(|(n, _)| (false, self.new[*n].clone()))).collect()
    }

    /// The old and the new token of each run between two kept pairs (or an end) that holds
    /// exactly one token of each side.
    fn swaps(&self) -> Vec<(At, At)> {
        let bound = |k: usize| self.pairs.get(k).copied().unwrap_or((self.new.len(), self.old.len()));
        let start = |k: usize| k.checked_sub(1).map_or((0, 0), |p| (self.pairs[p].0 + 1, self.pairs[p].1 + 1));
        (0..=self.pairs.len())
            .map(|k| (start(k), bound(k)))
            .filter(|((new, old), (new_end, old_end))| *new_end == new + 1 && *old_end == old + 1)
            .map(|((new, old), _)| (self.old[old].clone(), self.new[new].clone()))
            .collect()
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

    /// Adds the counts of the site to the statement.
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
                local.kept.push((self.old[*b].clone(), self.new[*a].clone()));
            }
        });
    }
}

/// A unit of code under a hole: a token, or a comment unit (`true`: a plain comment or a run of
/// `//` lines on lines that follow each other). A doc comment is a token.
pub(crate) type Unit = (bool, At);

/// The units that a statement removes (OLD) and makes (NEW), as the holes of its sites hold
/// them (see "A hole is context" in `README.md`).
struct Under<'c, 'a> {
    stmt_tokens: &'c StmtTokens<'a>,
    stmt: usize,
    /// The removed and the made tokens of the statement, with no token of a nested site.
    mine: (BTreeSet<&'c At>, BTreeSet<&'c At>),
    /// The plain comments that OLD and NEW write, with their spaces cut to one.
    written: (BTreeSet<String>, BTreeSet<String>),
    /// For a statement inside a `copy`: the old comment units that the copy carries. Each other
    /// old comment unit of a hole is taken away from the copied code.
    copied: Option<&'c BTreeSet<At>>,
}

impl Under<'_, '_> {
    /// The plain comments that the two sides of a `replace` or a `rewrite` write.
    fn written(op: &Op) -> (BTreeSet<String>, BTreeSet<String>) {
        let comments = |block: &crate::intent::Block| -> BTreeSet<String> {
            let src = crate::source::Source::part(&block.text, block.lang);
            src.tokens
                .comments
                .iter()
                .map(|comment| crate::pattern::Pattern::normal(&comment.text))
                .collect()
        };
        match op {
            Op::Replace { old, new, .. } | Op::Rewrite { old, new, .. } => (comments(old), comments(new)),
            _ => (BTreeSet::new(), BTreeSet::new()),
        }
    }

    /// The holes of the site as the units under them on the two sides: the k-th run `…` of OLD
    /// with the k-th run `…` of NEW, each run with no partner, the first binding of each named
    /// hole of OLD, and the LEAD: the code above the site that a NEW from the new tree takes in
    /// place of the code above the old site. A unit is under a hole only when the statement
    /// removes it (OLD) or makes it (NEW); a comment of the lead that the text writes is no
    /// unit of it.
    fn pairs(&self, holes: &crate::trace::SiteHoles) -> Vec<(Vec<Unit>, Vec<Unit>)> {
        let (old_file, new_file) = (holes.old.0.as_str(), holes.new.as_ref().map_or("", |(file, _)| file.as_str()));
        let new_site = holes.lead_new.map_or((0, 0), |(_, site)| site);
        let count = holes.old_runs.len().max(holes.new_runs.len());
        let runs = (0..count).map(|k| {
            (
                self.in_range((true, old_file), holes.old_runs.get(k), holes.site),
                self.in_range((false, new_file), holes.new_runs.get(k), new_site),
            )
        });
        let named = (holes.old_named.iter()).map(|range| (self.in_range((true, old_file), Some(range), holes.site), Vec::new()));
        let src = |old: bool, file: &str| self.stmt_tokens.source(old, file);
        let old_lead = holes
            .lead
            .zip(src(true, old_file))
            .map(|((lo, _), src)| (lo, src.tokens.toks[holes.site.0].start));
        let new_lead = holes
            .lead_new
            .zip(src(false, new_file))
            .map(|((lo, site), src)| (lo, src.tokens.toks[site.0].start));
        let lead = (old_lead.is_some() || new_lead.is_some()).then(|| {
            (
                self.in_bytes((true, old_file), old_lead.unwrap_or_default()),
                self.in_bytes((false, new_file), new_lead.unwrap_or_default()),
            )
        });
        runs.chain(named).chain(lead).collect()
    }

    /// The units of a token range of a site that the statement removes or makes: its tokens,
    /// and the comment units in its bytes. The bytes of a range run from the end of the token
    /// before it to the start of the token after it, inside the site.
    fn in_range(&self, (old, file): (bool, &str), range: Option<&(usize, usize)>, (first, end): (usize, usize)) -> Vec<Unit> {
        let (Some(&(lo, hi)), Some(src)) = (range, self.stmt_tokens.source(old, file)) else {
            return Vec::new();
        };
        let toks = &src.tokens.toks;
        let from = if lo > first { toks[lo - 1].end } else { toks[lo].start };
        let to = if hi < end { toks[hi].start } else { toks[hi - 1].end };
        self.units((old, file), (lo, hi), (from, to), false)
    }

    /// The units of a byte range that the statement removes or makes, with no comment that the
    /// text writes.
    fn in_bytes(&self, (old, file): (bool, &str), (from, to): (usize, usize)) -> Vec<Unit> {
        let Some(src) = self.stmt_tokens.source(old, file) else {
            return Vec::new();
        };
        let toks = &src.tokens.toks;
        let (lo, hi) = (toks.partition_point(|tok| tok.start < from), toks.partition_point(|tok| tok.end <= to));
        self.units((old, file), (lo, hi.max(lo)), (from, to), true)
    }

    /// The tokens `lo..hi` and the comment units of the bytes `from..to` that the statement
    /// removes or makes, in their order.
    fn units(&self, (old, file): (bool, &str), (lo, hi): (usize, usize), bytes: (usize, usize), written: bool) -> Vec<Unit> {
        let Some(src) = self.stmt_tokens.source(old, file) else {
            return Vec::new();
        };
        let mine = if old { &self.mine.0 } else { &self.mine.1 };
        let tokens = (lo..hi).map(|i| (file.to_string(), i)).filter(|at| mine.contains(at));
        let mut units: Vec<(usize, Unit)> = tokens.map(|at| (src.tokens.toks[at.1].start, (false, at))).collect();
        units.extend(self.comments((old, file), bytes, written));
        units.sort_by_key(|(start, _)| *start);
        units.into_iter().map(|(_, unit)| unit).collect()
    }

    /// The comment units inside a byte range that the statement removes (OLD) or makes (NEW),
    /// with their first byte; with `written` true, no unit whose comments the text writes.
    fn comments(&self, (old, file): (bool, &str), (from, to): (usize, usize), written: bool) -> Vec<(usize, Unit)> {
        let map = &self.stmt_tokens.pairs.map;
        let Some(src) = self.stmt_tokens.source(old, file) else {
            return Vec::new();
        };
        let ours = |k: usize| {
            if let (true, Some(copied)) = (old, self.copied) {
                !copied.contains(&(file.to_string(), k))
            } else if old {
                let gone = map.images.get(file).is_some_and(|images| images.1.get(k).is_some_and(Option::is_none));
                gone && map.deleters.get(file).is_some_and(|deleters| deleters.1.get(k) == Some(&Some(self.stmt)))
            } else {
                map.toks
                    .get(file)
                    .is_some_and(|toks| toks.1.get(k) == Some(&crate::trace::Prov::Made(self.stmt)))
            }
        };
        let texts = if old { &self.written.0 } else { &self.written.1 };
        let by_text = |(lo, hi): (usize, usize)| {
            let inside = src.tokens.comments.iter().filter(|comment| lo <= comment.start && comment.end <= hi);
            inside
                .map(|comment| crate::pattern::Pattern::normal(&comment.text))
                .all(|text| texts.contains(&text))
        };
        let units = src.tokens.comment_units().into_iter().enumerate();
        let units = units.filter(|(_, (lo, hi))| from <= *lo && *hi <= to && lo < hi);
        units
            .filter(|(k, range)| ours(*k) && !(written && by_text(*range)))
            .map(|(k, (lo, _))| (lo, (true, (file.to_string(), k))))
            .collect()
    }
}

/// A site of a statement inside a different site of it: its old file and token range, and the
/// new file and token range of its new code.
type Nested = (String, usize, usize, Option<(String, usize, usize)>);

/// A list element of one side: its file and its index in the elements of the file.
pub(crate) type Ref = (String, usize);

impl StmtTokens<'_> {
    /// The list elements of a file of one side.
    pub(crate) fn els(&self, old: bool, file: &str) -> Option<&Els> {
        if old {
            self.pairs.old_els.get(file)
        } else {
            self.pairs.new_els.get(file)
        }
    }

    /// The elements of one side whose tokens are all in `toks`. The separators that only the
    /// layout gives (see [`Source::layout_ends`]) do not count.
    pub(crate) fn covered(&self, old: bool, toks: &[At]) -> BTreeSet<Ref> {
        let by_file = toks.iter().fold(BTreeMap::new(), |mut map: BTreeMap<&str, Vec<usize>>, (file, i)| {
            map.entry(file.as_str()).or_default().push(*i);
            map
        });
        let found = by_file.into_iter().filter_map(|(file, mut toks)| {
            let els = self.els(old, file)?;
            let ends = self.source(old, file)?.layout_ends();
            toks.retain(|tok| !ends.contains(tok));
            toks.sort_unstable();
            let around: BTreeSet<usize> = toks
                .iter()
                .flat_map(|tok| std::iter::successors(els.at_tok(*tok), |i| els.list[*i].parent))
                .collect();
            let count = |lo: usize, hi: usize| toks.partition_point(|t| *t < hi) - toks.partition_point(|t| *t < lo);
            let full = around.into_iter().filter(|i| {
                let (lo, hi) = (els.list[*i].lo, els.list[*i].hi);
                count(lo, hi) == hi - lo - ends.range(lo..hi).count()
            });
            Some(full.map(|i| (file.to_string(), i)).collect::<Vec<Ref>>())
        });
        found.flatten().collect()
    }

    /// The elements of a set whose parent element is not in the set.
    pub(crate) fn top(&self, old: bool, set: &BTreeSet<Ref>) -> Vec<Ref> {
        let parent = |(file, i): &Ref| self.els(old, file).and_then(|els| els.list[*i].parent).map(|p| (file.clone(), p));
        set.iter().filter(|el| parent(el).is_none_or(|p| !set.contains(&p))).cloned().collect()
    }
}
