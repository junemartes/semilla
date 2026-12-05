//! A changed element that writes an equal child again.
//!
//! The rule: in an element that statement S changes (a pair of one old element and one new
//! element), the walk pairs the child nodes of an old node and of a new node by equal tokens
//! (the longest common run). Between two equal pairs, a gap of one old child and one new child
//! of one kind is walked in the same way, unless the child holds an element (the pairs of the
//! element say its parts). A gap where the count of the children that S edits differs on the
//! two sides (S adds a child or removes a child) makes S change the shape of the node. Then each
//! equal child of the node that S writes again (each of its tokens is a token of S) is a unit
//! when it is in a slot: the pattern of a `let`, the pattern of an arm, a different pattern, a
//! type, an operand, or a condition. A statement on the child that is added or removed says the
//! edit, and the equal child stays. The unit makes S coarse when the check accepts such a finer
//! form in place of S, else it is a note.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_syntax::rs::{AstNode as _, SyntaxKind, SyntaxNode, ast};

use crate::coarse::{Checker, Finer, Spans};
use crate::files::Files;
use crate::intent::{Entry, Op};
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

    /// The gap with no child at its ends that a different statement says: a pair of an old
    /// child and a new child at one end of the gap that S does not edit (a `move` of a value
    /// next to a type that S removes) is no part of the gap.
    fn own_gap(&self, (os, ns): (&[Child], &[Child]), (mut old, mut new): ((usize, usize), (usize, usize))) -> ((usize, usize), (usize, usize)) {
        let other = |o: &Child, n: &Child| !self.edits(o, true) && !self.edits(n, false);
        let tail = os.iter().rev().zip(ns.iter().rev()).take_while(|(o, n)| other(o, n)).last();
        if let Some((o, n)) = tail {
            (old.1, new.1) = (o.lo, n.lo);
        }
        let head = os.iter().zip(ns).take_while(|(o, n)| other(o, n)).last();
        if let Some((o, n)) = head.filter(|(o, n)| o.hi <= old.1 && n.hi <= new.1) {
            (old.0, new.0) = (o.hi, n.hi);
        }
        (old, new)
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
            _ => self.own_gap((os, ns), (gap_old, gap_new)),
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

/// The accepted finer form of each statement whose units need one, and the count of the
/// applies of the trials.
#[derive(Default)]
pub(crate) struct Found {
    pub(crate) forms: BTreeMap<usize, String>,
    pub(crate) trials: usize,
}

/// The forms of each statement and the index of its current form.
type Forms = BTreeMap<usize, (Vec<String>, usize)>;

/// The answer of one trial: accepted, the edits with a false or coarse statement, and the
/// edits whose file differs.
struct Trial {
    accepted: bool,
    bad: BTreeSet<usize>,
    differ: BTreeSet<usize>,
}

/// The state of the trials: the forms of each statement and the index of its current form,
/// the statements whose current form the check accepts, and the statements that the next
/// trials hold back (their text stays as it is).
struct Trials {
    forms: BTreeMap<usize, (Vec<String>, usize)>,
    fixed: BTreeSet<usize>,
    held: BTreeSet<usize>,
    /// The second evaluation of each trial (see `Outcome::apply_as`).
    again: Option<bool>,
}

impl Trials {
    /// The statements whose form the next trial checks.
    fn active(&self) -> Vec<usize> {
        self.forms
            .keys()
            .copied()
            .filter(|stmt| !self.fixed.contains(stmt) && !self.held.contains(stmt))
            .collect()
    }

    /// The current form of a statement.
    fn form(&self, stmt: usize) -> String {
        let (all, k) = &self.forms[&stmt];
        all[*k].clone()
    }

    /// The next form of a statement; with no next form, the statement leaves the trials.
    fn next(&mut self, stmt: usize) {
        self.fixed.remove(&stmt);
        let Some((all, k)) = self.forms.get_mut(&stmt) else {
            return;
        };
        *k += 1;
        if *k == all.len() {
            self.forms.remove(&stmt);
        }
    }

    /// The state after a trial of the `active` statements (`files`: the files of each
    /// statement): an active statement that is not false or coarse, in files that are equal,
    /// keeps its form. A statement that is false or coarse, or whose file differs, is in
    /// doubt when an other active statement shares a file with it (the form of the other
    /// one can be the cause); else it takes its next form. A statement that kept its form in
    /// an earlier trial and is false or coarse now keeps it, and puts each active statement
    /// of its files in doubt; with no such statement it takes its next form. Of the
    /// statements in doubt, one alone takes its next form, and of more than one the second
    /// half waits for a later trial.
    fn after(
        &mut self,
        (active, files): (&[usize], &BTreeMap<usize, BTreeSet<String>>),
        (accepted, bad, differ): (bool, &BTreeSet<usize>, &BTreeSet<usize>),
    ) {
        if accepted {
            self.fixed.extend(active);
            return;
        }
        let near = |stmt: usize| -> Vec<usize> {
            active
                .iter()
                .copied()
                .filter(|other| *other != stmt && !files[other].is_disjoint(&files[&stmt]))
                .collect()
        };
        let failed: Vec<usize> = bad.iter().copied().filter(|stmt| near(*stmt).is_empty()).collect();
        let blamed: BTreeSet<usize> = bad.iter().filter(|stmt| !active.contains(stmt)).flat_map(|stmt| near(*stmt)).collect();
        self.fixed.extend(
            active
                .iter()
                .filter(|stmt| !bad.contains(*stmt) && !differ.contains(*stmt) && !blamed.contains(*stmt)),
        );
        for stmt in &failed {
            self.next(*stmt);
        }
        let doubt: Vec<usize> = active
            .iter()
            .copied()
            .filter(|stmt| (bad.contains(stmt) || differ.contains(stmt) || blamed.contains(stmt)) && !failed.contains(stmt))
            .collect();
        match doubt.as_slice() {
            [] if failed.is_empty() => active.iter().for_each(|stmt| self.next(*stmt)),
            [] => {}
            [one] => self.next(*one),
            _ => self.held.extend(&doubt[doubt.len() / 2..]),
        }
    }
}

/// The statements that a check tries finer forms for: the count of the sites of each true
/// statement, the files of its sites, the statements with a unit of equal elements, the scopes
/// around each statement, and the new path of each old file that the intent file renames.
pub(crate) struct Tried<'a> {
    pub(crate) sites: &'a BTreeMap<usize, usize>,
    pub(crate) site_files: &'a BTreeMap<usize, BTreeSet<String>>,
    pub(crate) strict: &'a BTreeSet<usize>,
    pub(crate) held: &'a BTreeMap<usize, Vec<String>>,
    pub(crate) renames: &'a BTreeMap<String, String>,
    /// True when the check ran the second evaluation (see `Outcome::apply_as`).
    pub(crate) again: bool,
}

impl Checker<'_> {
    /// The finer form of each statement whose units need one (an equal child that it writes
    /// again, one element inside the other) and that has no unit of equal elements. The
    /// trials (see `Trials::after`) run on the files of these statements, of each statement
    /// with a site in them, and their paths on the other side: no other file changes the
    /// result of these files. The count of the trials is bounded by the count of the forms.
    pub(crate) fn finer_verdicts(&self, pairs: &Pairs, spans: &Spans, tried: &Tried) -> Found {
        let (forms, files) = self.forms_of(pairs, spans, tried);
        if forms.is_empty() {
            return Found::default();
        }
        // The files of the statements, of their sites, and their paths on the other side.
        let mut keep: BTreeSet<String> = forms
            .keys()
            .flat_map(|stmt| files[stmt].iter().chain(tried.site_files.get(stmt).into_iter().flatten()))
            .cloned()
            .collect();
        // A statement with a site in one of these files can carry code from or into a
        // different file: its other files stay too.
        let near: Vec<String> = tried
            .site_files
            .values()
            .filter(|list| !list.is_disjoint(&keep))
            .flatten()
            .cloned()
            .collect();
        keep.extend(near);
        let renamed: Vec<String> = tried
            .renames
            .iter()
            .filter(|(from, to)| keep.contains(*from) || keep.contains(*to))
            .flat_map(|(from, to)| [from.clone(), to.clone()])
            .collect();
        keep.extend(renamed);
        let part = |files: &Files| Files {
            texts: files
                .texts
                .iter()
                .filter(|(path, _)| keep.contains(*path))
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect(),
            modes: files
                .modes
                .iter()
                .filter(|(path, _)| keep.contains(*path))
                .map(|(path, mode)| (path.clone(), mode.clone()))
                .collect(),
        };
        let (old, new) = (part(self.old), part(self.new));
        let narrow = Checker {
            old: &old,
            new: &new,
            text: self.text,
        };
        // The part of the trees is the place of the trials when the intent text as it is gives
        // there the files of the statements equal to the new files, with the second
        // evaluation as the check of the whole trees ran it or else the other way. A statement
        // of a file that the part leaves out is false there, and it can change a file of the
        // part (a move out of it); with no such way, the trials run on the whole trees.
        let all: BTreeSet<&String> = files.values().flatten().collect();
        let base = |again: bool| !narrow.plain_as(Some(again)).0.left_out.iter().any(|file| all.contains(file));
        let place = [tried.again, !tried.again].into_iter().find(|again| base(*again));
        let trials = Trials {
            forms,
            fixed: BTreeSet::new(),
            held: BTreeSet::new(),
            again: place.or(Some(tried.again)),
        };
        match place {
            Some(_) => narrow.trials_of(trials, (spans, &files)),
            None => self.trials_of(trials, (spans, &files)),
        }
    }

    /// The forms of each statement with a unit of a coarse rule, and the files of its units. A
    /// statement with a unit of equal elements takes the forms of that rule (`equalforms.rs`);
    /// a different statement takes the forms of the rules that need a finer form.
    fn forms_of(&self, pairs: &Pairs, spans: &Spans, tried: &Tried) -> (Forms, BTreeMap<usize, BTreeSet<String>>) {
        let mut units: BTreeMap<usize, Vec<&crate::pairs::Coarse>> = BTreeMap::new();
        pairs
            .coarse
            .iter()
            .filter(|coarse| tried.sites.contains_key(&coarse.stmt))
            .filter(|coarse| !coarse.equal.is_empty() || !tried.strict.contains(&coarse.stmt))
            .for_each(|coarse| units.entry(coarse.stmt).or_default().push(coarse));
        let files: BTreeMap<usize, BTreeSet<String>> = units
            .iter()
            .map(|(stmt, list)| (*stmt, list.iter().flat_map(|coarse| coarse.new.iter().map(|at| at.0.clone())).collect()))
            .collect();
        let forms = units
            .iter()
            .filter_map(|(stmt, list)| {
                let span = spans.get(stmt)?;
                let text = &self.text[span.0..span.1];
                let around = tried.held.get(stmt).map_or(&[][..], Vec::as_slice);
                let all = if tried.strict.contains(stmt) {
                    Finer::equal_forms(pairs, list, (text, around))
                } else {
                    let others = tried.sites.get(stmt).is_some_and(|count| *count > list.len());
                    Finer::statement_forms(pairs, list, (text, others, around))
                };
                (!all.is_empty()).then_some((*stmt, (all, 0)))
            })
            .collect();
        (forms, files)
    }

    /// The trials of the forms of `trials` on the files of this check.
    fn trials_of(&self, mut trials: Trials, (spans, files): (&Spans, &BTreeMap<usize, BTreeSet<String>>)) -> Found {
        let mut found = Found::default();
        // Each trial fixes a form, takes the next form of a statement, or holds back a part
        // of the statements in doubt; the bound only guards that count.
        let bound = 4 * trials.forms.values().map(|(all, _)| all.len() + 1).sum::<usize>();
        while found.trials < bound && trials.fixed.len() < trials.forms.len() {
            let active: Vec<usize> = trials.active();
            if active.is_empty() {
                trials.held.clear();
                continue;
            }
            found.trials += 1;
            let stmts: Vec<usize> = trials
                .forms
                .keys()
                .copied()
                .filter(|stmt| trials.fixed.contains(stmt) || active.contains(stmt))
                .collect();
            let edits: Vec<((usize, usize), String)> = stmts.iter().map(|stmt| (spans[stmt], trials.form(*stmt))).collect();
            let places: Vec<&BTreeSet<String>> = stmts.iter().map(|stmt| &files[stmt]).collect();
            let tried = self.trial(&edits, &places, trials.again);
            let named = |list: &BTreeSet<usize>| list.iter().map(|k| stmts[*k]).collect::<BTreeSet<usize>>();
            trials.after((&active, files), (tried.accepted, &named(&tried.bad), &named(&tried.differ)));
        }
        found.forms = trials
            .forms
            .iter()
            .filter(|(stmt, _)| trials.fixed.contains(*stmt))
            .map(|(stmt, (all, k))| (*stmt, all[*k].clone()))
            .collect();
        found
    }

    /// The trial of the intent file with each text of `edits` in place of its bytes: accepted
    /// when no statement of an edit is false or coarse and the file of each edit is equal;
    /// the indices of the edits with a false or a coarse statement; the indices of the edits
    /// whose file (`files`, by edit) differs.
    fn trial(&self, edits: &[((usize, usize), String)], files: &[&BTreeSet<String>], again: Option<bool>) -> Trial {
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
        let (checked, outcome) = run.plain_as(again);
        let coarse: BTreeSet<usize> = (checked.pairs.iter().chain(&checked.part))
            .flat_map(|pairs| pairs.coarse.iter().map(|c| c.stmt))
            .collect();
        let false_ids: BTreeSet<usize> = outcome
            .stmts
            .iter()
            .filter(|stmt| !matches!(stmt.outcome, crate::eval::Outcome::Sites(_)))
            .map(|stmt| stmt.id)
            .collect();
        let mut all = Vec::new();
        Entry::stmts(&checked.entries, &mut all);
        let bad: BTreeSet<usize> = all
            .iter()
            .filter(|stmt| coarse.contains(&stmt.id) || false_ids.contains(&stmt.id))
            .filter_map(|stmt| placed.iter().position(|(start, end)| stmt.span.0 >= *start && stmt.span.0 < *end))
            .collect();
        let differ: BTreeSet<usize> = (0..edits.len())
            .filter(|k| files[*k].iter().any(|file| checked.left_out.contains(file)))
            .collect();
        let accepted = bad.is_empty() && differ.is_empty();
        Trial { accepted, bad, differ }
    }

    /// The reason of a slot unit: the equal child that a statement writes again, and the part
    /// that it adds or removes.
    pub(crate) fn slot_reason(finer: &Finer, slot: &Slot) -> String {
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
        format!(
            "it writes again {} `{}` (old line {} = new line {}), which is equal on the two sides, in a node where it adds or removes a part ({} becomes {}): a statement on that part says the edit",
            slot.name,
            ta.short(klo, khi, 10),
            line(ta, klo),
            line(tb, nlo),
            gap(ta, slot.gap.0),
            gap(tb, slot.gap.1)
        )
    }
}

impl Finer<'_> {
    /// The finer forms of one statement with units of the rules that need a finer form, in
    /// order: the form of each unit joined (for a slot unit: its form on the gap, then a
    /// `wrap` that keeps the old node, then a `replace` of the node with holes; for one
    /// element inside the other: the statements of the split, in the scope of the item, then
    /// also in the nearest local scope), and the statement with a hole for each equal child
    /// as the second form. A scope that holds the statement already is no part of a form.
    /// When the statement has sites with no unit (`others`), a `rewrite` keeps them with
    /// `except` for the items of the units.
    pub(crate) fn statement_forms(pairs: &Pairs, units: &[&crate::pairs::Coarse], (text, others, held): (&str, bool, &[String])) -> Vec<String> {
        let per_unit: Vec<Vec<String>> = units
            .iter()
            .map(|coarse| {
                let finer = Finer { pairs, coarse };
                let mut forms: Vec<String> = if let Some(slot) = &coarse.slot {
                    [finer.gap_form(slot), finer.wrap_form(slot), finer.node_hole(slot)]
                        .into_iter()
                        .flatten()
                        .map(|form| finer.scoped(form, (held, finer.local_scope(false))))
                        .collect()
                } else {
                    let body = finer.split_run((&coarse.old, &coarse.new), &coarse.inside);
                    vec![
                        finer.scoped(body.clone(), (held, None)),
                        finer.scoped(body, (held, finer.local_scope(true))),
                    ]
                };
                forms.dedup();
                forms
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
        // A form is finer only when it writes fewer old tokens again than the statement; the
        // trials take the forms in the order of that count.
        // The `rewrite … except` that keeps the other sites writes no token of the unit.
        let kept = except.as_deref().map_or(0, Finer::rewritten);
        let count = |form: &String| Finer::rewritten(form).saturating_sub(kept);
        let own = Finer::rewritten(text);
        all.retain(|form| count(form) < own);
        all.sort_by_key(count);
        all
    }

    /// The count of the old tokens that the statements of an intent text write again: for
    /// each `replace`, `rewrite`, and `wrap`, the tokens of NEW (not a hole, not `…`) that
    /// OLD has too, each old token once. An `add` writes new code, a `remove` writes none.
    pub(crate) fn rewritten(text: &str) -> usize {
        let mut all = Vec::new();
        let entries = crate::intent::Parser::parse(text);
        Entry::stmts(&entries, &mut all);
        all.iter()
            .map(|stmt| match &stmt.op {
                Op::Replace { old, new, .. } | Op::Rewrite { old, new, .. } | Op::Wrap { old, new, .. } => {
                    let mut olds: BTreeMap<String, usize> = BTreeMap::new();
                    for tok in Finer::written_texts(&old.text) {
                        *olds.entry(tok).or_default() += 1;
                    }
                    Finer::written_texts(&new.text)
                        .into_iter()
                        .filter(|tok| {
                            olds.get_mut(tok)
                                .is_some_and(|count| count.checked_sub(1).map(|left| *count = left).is_some())
                        })
                        .count()
                }
                _ => 0,
            })
            .sum()
    }

    /// The texts of the tokens of a pattern that a statement writes: each token but a hole
    /// (`$x`, `$x:kind`, `$..x`, `${x}`) and `…`.
    pub(crate) fn written_texts(text: &str) -> Vec<String> {
        let toks = crate::source::Source::parse(text).tokens.toks;
        let text = |k: usize| toks.get(k).map_or("", |tok| tok.text.as_str());
        // The end of the hole that starts at `$` at `k`.
        let hole_end = |k: usize| {
            let k = k + 1 + 2 * usize::from(text(k + 1) == "." && text(k + 2) == ".");
            let k = if text(k) == "{" {
                k + 3
            } else {
                k + usize::from(text(k).starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            };
            if text(k) == ":" && crate::source::HoleKind::parse(text(k + 1)).is_some() {
                k + 2
            } else {
                k
            }
        };
        let mut out = Vec::new();
        let mut k = 0;
        while k < toks.len() {
            match text(k) {
                "$" => k = hole_end(k),
                "…" => k += 1,
                other => {
                    out.push(other.to_string());
                    k += 1;
                }
            }
        }
        out
    }

    /// A form in the scope of its item and of a local scope, with no scope that holds the
    /// statement already (`held`).
    fn scoped(&self, body: String, (held, local): (&[String], Option<String>)) -> String {
        [self.scope(), local]
            .into_iter()
            .flatten()
            .filter(|scope| !held.contains(scope))
            .rev()
            .fold(body, |body, scope| format!("{scope} {{\n{}}}\n", Finer::indent(&body)))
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

    /// The local scope of the nearest `let`, arm, or statement at or around the old element
    /// (around it only, with `outer` true): `in let { PAT }`, `in arm { PAT }`, or `in stmt {
    /// HEAD … }`.
    fn local_scope(&self, outer: bool) -> Option<String> {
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
        let start = if outer { els.list[*o].parent } else { Some(*o) };
        let local = std::iter::successors(start, |k| els.list[*k].parent)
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
