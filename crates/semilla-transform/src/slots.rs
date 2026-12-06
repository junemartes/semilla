//! The trials of the finer forms of the coarse units: the forms of each coarse statement are
//! tried on the files of its sites, and the first form that the check accepts is the finer
//! form of its answer.

use std::collections::{BTreeMap, BTreeSet};

use crate::coarse::{Checker, Finer, Spans};
use crate::files::Files;
use crate::intent::{Entry, Op};
use crate::pairs::Pairs;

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
/// statement, the files of its sites, the scopes
/// around each statement, and the new path of each old file that the intent file renames.
pub(crate) struct Tried<'a> {
    pub(crate) sites: &'a BTreeMap<usize, usize>,
    pub(crate) site_files: &'a BTreeMap<usize, BTreeSet<String>>,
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
                let all = Finer::equal_forms(pairs, list, (text, around));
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
}

impl Finer<'_> {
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
}
