//! The better form of a statement that writes code that stays (see "The better forms of the
//! notes" in `README.md`).
//!
//! - The local diff of a site pairs the old and the new tokens that are equal. A kept pair in
//!   the middle of the site, outside a hole, is code that the statement writes again on its two
//!   sides.
//! - Each run of kept pairs whose old tokens follow each other holds whole nodes of the old
//!   tree. A whole node of at least [`KEPT_NODE`] tokens whose new tokens are a whole node too
//!   is code that stays: the form keeps it with the named hole `$keepN` on the two sides.
//! - The hole goes at the place of the code in the text of the statement: the tokens of the
//!   node occur exactly one time in OLD and one time in NEW. Else the node gets no hole.
//! - A named hole stands for whole nodes. Two holes with no written token between them are one
//!   hole when their two parts together are one whole node of the two trees. Else the statement
//!   gets no form: a reader cannot see that one node of two holes stays.
//! - `refine` PROVES each form with a trial (see [`Checker::proved_forms`]): the file with the
//!   form is accepted, and the form states each token that the statement changes. The check
//!   makes no trial: it is a fixed function of the two trees and the intent file.

use std::collections::BTreeSet;

use crate::coarse::Checker;
use crate::convert::{Form, Proof};
use crate::holes::Local;
use crate::intent::{Entry, Op, Stmt};
use crate::lex::Class;
use crate::mapcount::Sides;
use crate::notes::{Note, NoteRule, Notes};
use crate::refine::Refine;
use crate::refineround::Spend;
use crate::source::Source;
use crate::stmttokens::{At, StmtTokens};

/// The least count of tokens of a whole node of kept code that gets a named hole.
const KEPT_NODE: usize = 5;

/// The line of a note of the check whose statement has a form that `refine` tries.
pub(crate) const REFINE_LINE: &str = "run `refine` to try the form";

/// The default bound of one run of `refine`: a count of the applies of the intent file in all
/// its rounds, so the result is the same on each run (see "The bound of a refine run" in
/// `README.md`).
pub const NOTE_TRIALS: usize = 40;

/// The better form of a statement that writes code that stays.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub(crate) stmt: usize,
    /// The count of the kept tokens that the form puts in holes.
    pub(crate) tokens: usize,
    /// The first node that the form keeps in a hole, as a short text.
    pub(crate) shown: String,
    /// The form at the byte range of its statement.
    pub(crate) form: Form,
}

/// A whole node of kept code: its token texts, a short text of it, and the file and the first
/// token of it in the old tree.
struct Node {
    texts: Vec<String>,
    shown: String,
    at: (String, usize),
}

/// The place of a named hole: the first token of its node in OLD and in NEW of the text of the
/// statement, and the node.
type Place = (usize, usize, Node);

/// One side of the text of a statement: its tokens in the order of the text.
struct Written<'s> {
    src: &'s Source,
    range: (usize, usize),
}

impl Written<'_> {
    /// The token index of the one place of `texts` in the side, when it occurs exactly one
    /// time there.
    fn once(&self, texts: &[String]) -> Option<usize> {
        let (lo, hi) = self.range;
        let toks = &self.src.tokens.toks;
        let mut found = (lo..hi.saturating_sub(texts.len() - 1)).filter(|at| (0..texts.len()).all(|k| toks[at + k].text == texts[k]));
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// True when a hole of the text (`$x`, `$..x`, `…`) is directly before or after the `len`
    /// tokens from `at`, with no written token between them.
    fn by_hole(&self, at: usize, len: usize) -> bool {
        let toks = &self.src.tokens.toks;
        let text = |i: Option<usize>| i.and_then(|i| toks.get(i)).map_or("", |tok| tok.text.as_str());
        let name = at.checked_sub(1).and_then(|i| toks.get(i)).is_some_and(|tok| tok.class == Class::Ident);
        let dollar = text(at.checked_sub(2)) == "$" || (text(at.checked_sub(2)) == ".." && text(at.checked_sub(3)) == "$");
        let before = text(at.checked_sub(1)) == "…" || (name && dollar);
        before || matches!(text(Some(at + len)), "$" | "…")
    }
}

impl StmtTokens<'_> {
    /// The runs of tokens of one side of a statement that follow each other in one file.
    fn runs(all: &[At]) -> Vec<Vec<&At>> {
        all.iter().fold(Vec::new(), |mut runs: Vec<Vec<&At>>, at| {
            match runs.last_mut() {
                Some(run) if run.last().is_some_and(|last| last.0 == at.0 && last.1 + 1 == at.1) => run.push(at),
                _ => runs.push(vec![at]),
            }
            runs
        })
    }

    /// The whole nodes of code that stays: in each run of old tokens that the statement
    /// removes, from its start, the largest whole node of at least [`KEPT_NODE`] tokens that is
    /// no whole run, whose texts occur in a run of the new tokens that it makes as one whole
    /// node.
    fn kept_nodes(&self, (removed, made): (&[At], &[At])) -> Vec<Node> {
        let made = StmtTokens::runs(made);
        StmtTokens::runs(removed).iter().flat_map(|run| self.run_nodes(run, &made)).collect()
    }

    fn run_nodes(&self, run: &[&At], made: &[Vec<&At>]) -> Vec<Node> {
        let (file, lo) = run[0].clone();
        let hi = lo + run.len();
        let Some(old) = self.source(true, &file) else {
            return Vec::new();
        };
        let texts = |at: usize, end: usize| -> Vec<String> { (at..end).map(|i| old.tokens.toks[i].text.clone()).collect() };
        let largest = |at: usize| {
            let ends = old.nodes_at(at).iter().map(|(end, _)| *end);
            let fits = |end: &usize| *end <= hi && end - at >= KEPT_NODE && end - at < run.len() && self.made_node(made, &texts(at, *end));
            ends.filter(fits).max()
        };
        let starts = std::iter::successors(Some(lo), |at| Some(largest(*at).unwrap_or(at + 1)));
        let found = starts.take_while(|at| *at < hi).filter_map(|at| Some((at, largest(at)?)));
        found
            .map(|(at, end)| Node {
                texts: texts(at, end),
                shown: old.tokens.short(at, end, 12),
                at: (file.clone(), at),
            })
            .collect()
    }

    /// True when the texts occur one time in the made runs, as one whole node of the new tree.
    fn made_node(&self, made: &[Vec<&At>], texts: &[String]) -> bool {
        let places = made.iter().flat_map(|run| {
            let src = self.source(false, &run[0].0);
            let first = run[0].1;
            (first..(first + run.len() + 1).saturating_sub(texts.len())).filter_map(move |at| {
                let src = src?;
                let equal = (0..texts.len()).all(|k| src.tokens.toks[at + k].text == texts[k]);
                equal.then(|| src.nodes_at(at).iter().any(|(end, _)| *end == at + texts.len()))
            })
        });
        let places: Vec<bool> = places.collect();
        places == [true]
    }

    /// The form of a `replace` or a `rewrite` with the named hole `$keepN` for each whole node
    /// of its kept code that occurs one time in OLD and one time in NEW, and the count of its
    /// kept tokens; `None` when no node gets a hole.
    fn kept_form(&self, stmt: &Stmt, sides: (&[At], &[At])) -> Option<(Form, usize, String)> {
        if !matches!(stmt.op, Op::Replace { .. } | Op::Rewrite { .. }) {
            return None;
        }
        let text = self.text.get(stmt.span.0..stmt.span.1)?;
        let src = crate::regions::Intent::of(text, stmt.lang).src;
        let toks = &src.tokens.toks;
        let open = toks.iter().position(|tok| tok.text == "{")?;
        let arrow = src.tokens.tree_end[open];
        // The lexer of a text with no tree around it gives `=>` as `=` and `>`.
        let brace = match (toks.get(arrow)?.text.as_str(), toks.get(arrow + 1)?.text.as_str()) {
            ("=>", _) => arrow + 1,
            ("=", ">") => arrow + 2,
            _ => return None,
        };
        let close = (toks.get(brace)?.text == "{").then(|| src.tokens.tree_end[brace])?;
        let written = (
            Written {
                src: &src,
                range: (open + 1, arrow - 1),
            },
            Written {
                src: &src,
                range: (brace + 1, close - 1),
            },
        );
        let mut used: BTreeSet<usize> = BTreeSet::new();
        let places: Vec<Place> = self
            .kept_nodes(sides)
            .into_iter()
            .filter_map(|node| Some((written.0.once(&node.texts)?, written.1.once(&node.texts)?, node)))
            .filter(|(a, b, node)| {
                let len = node.texts.len();
                let free = (*a..a + len).chain(*b..b + len).all(|i| !used.contains(&i));
                if free {
                    used.extend((*a..a + len).chain(*b..b + len));
                }
                free
            })
            .collect();
        let places = self.whole_holes(places, (&written, &StmtTokens::runs(sides.1)))?;
        let shown = places.first()?.2.shown.clone();
        let names = (1..).map(|k| format!("$keep{k}")).filter(|name| !text.contains(name.as_str()));
        let mut cuts: Vec<(usize, usize, String)> = places
            .iter()
            .zip(names)
            .flat_map(|((a, b, node), name)| {
                let len = node.texts.len();
                [
                    (toks[*a].start, toks[a + len - 1].end, name.clone()),
                    (toks[*b].start, toks[b + len - 1].end, name),
                ]
            })
            .collect();
        cuts.sort_by_key(|(lo, _, _)| std::cmp::Reverse(*lo));
        let form = cuts
            .iter()
            .fold(text.to_string(), |form, (lo, hi, name)| format!("{}{name}{}", &form[..*lo], &form[*hi..]));
        let tokens = places.iter().map(|(_, _, node)| node.texts.len()).sum();
        Some(((stmt.span, self.refine_layout(stmt.span.0, &form)), tokens, shown))
    }

    /// The places of the named holes of a form, in the order of OLD, with each two holes that
    /// have no written token between them in OLD joined into one hole. `None` when a join is no
    /// whole node (see [`StmtTokens::join`]), when two holes have no written token between
    /// them in NEW only, or when a hole has no written token between it and a hole of the text:
    /// a named hole stands for whole nodes, so the form is not written.
    fn whole_holes(&self, places: Vec<Place>, (written, made): (&(Written, Written), &[Vec<&At>])) -> Option<Vec<Place>> {
        let mut places = places;
        places.sort_by_key(|(a, _, _)| *a);
        let joined = places.into_iter().try_fold(Vec::new(), |mut out: Vec<Place>, place| {
            match out.pop() {
                Some(last) if last.0 + last.2.texts.len() == place.0 => out.push(self.join(last, place, made)?),
                Some(last) => out.extend([last, place]),
                None => out.push(place),
            }
            Some(out)
        })?;
        let mut news: Vec<(usize, usize)> = joined.iter().map(|(_, b, node)| (*b, node.texts.len())).collect();
        news.sort_unstable();
        let apart = news.windows(2).all(|pair| pair[0].0 + pair[0].1 != pair[1].0);
        let alone = (joined.iter()).all(|(a, b, node)| !written.0.by_hole(*a, node.texts.len()) && !written.1.by_hole(*b, node.texts.len()));
        (apart && alone).then_some(joined)
    }

    /// One hole for two holes that follow each other in OLD of the text of the statement: the
    /// two follow each other in NEW too, the two nodes follow each other in the old tree and
    /// make one whole node there, and their texts are one whole node of the made tokens.
    fn join(&self, (a, b, first): Place, (_, next_b, next): Place, made: &[Vec<&At>]) -> Option<Place> {
        let old = self.source(true, &first.at.0)?;
        let (lo, len) = (first.at.1, first.texts.len());
        let end = lo + len + next.texts.len();
        let texts: Vec<String> = first.texts.iter().chain(&next.texts).cloned().collect();
        let follows = next.at.0 == first.at.0 && next.at.1 == lo + len && next_b == b + len;
        let whole = follows && old.nodes_at(lo).iter().any(|(hi, _)| *hi == end) && self.made_node(made, &texts);
        whole.then(|| {
            let node = Node {
                texts,
                shown: old.tokens.short(lo, end, 12),
                at: first.at,
            };
            (a, b, node)
        })
    }

    /// The text of a statement at byte `at` of the intent file in the layout that
    /// [`Refine::apply`] reads: on each line after the first, the indent of the statement goes,
    /// and each step of the indent of the file becomes 8 spaces. So `refine` writes the lines
    /// at their place in the file. The step of the file is never empty.
    pub(crate) fn refine_layout(&self, at: usize, form: &str) -> String {
        let refine = Refine {
            text: self.text,
            lang: self.lang(),
        };
        let (indent, step) = (refine.indent(at), refine.step().len());
        let line = |line: &str| {
            let rest = line.strip_prefix(indent).unwrap_or(line);
            let body = rest.trim_start_matches(' ');
            format!("{}{body}", " ".repeat(8 * ((rest.len() - body.len()) / step)))
        };
        let mut lines = form.lines();
        let first = lines.next().unwrap_or_default().to_string();
        std::iter::once(first).chain(lines.map(line)).collect::<Vec<String>>().join("\n")
    }
}

impl StmtTokens<'_> {
    /// The trial form of each `replace` or `rewrite` with no hole over a change that writes at
    /// least [`KEPT_NODE`] kept tokens in its middle (see the module doc). No trial runs here.
    pub(crate) fn kept_forms(&self, (locals, all): (&[Local], &[&Stmt]), sides: &Sides) -> Vec<Kept> {
        let found = (locals.iter()).filter(|local| local.over.is_empty() && local.kept.len() >= KEPT_NODE);
        found
            .filter_map(|local| {
                // A statement with a confirmation `unlike` keeps its text: the form can take away
                // the warning that the confirmation names.
                let stmt = all.iter().find(|stmt| stmt.id == local.stmt && stmt.unlike.is_empty())?;
                let removed = sides.removed.get(&local.stmt).map_or(&[][..], Vec::as_slice);
                let made = sides.made.get(&local.stmt).map_or(&[][..], Vec::as_slice);
                let (form, tokens, shown) = self.kept_form(stmt, (removed, made))?;
                Some(Kept {
                    stmt: local.stmt,
                    tokens,
                    shown,
                    form,
                })
            })
            .collect()
    }
}

impl Checker<'_> {
    /// The notes of an accepted file with their better forms: the form of each statement of
    /// `kept` (see the module doc), and the trial forms of each note, when the check accepts
    /// them. The forms that remove the most written tokens go first: the forms of `kept` as one
    /// group, then the trial forms of each note. No trial starts after the bound of `spend`.
    pub(crate) fn better_notes(&self, notes: &Notes, kept: &[Kept], (stmt_tokens, entries): (&StmtTokens, &[Entry]), spend: &Spend) -> Vec<Note> {
        let sides = stmt_tokens.sides();
        let locals: Vec<Local> = stmt_tokens.locals(&sides);
        let mut all = Vec::new();
        Entry::stmts(entries, &mut all);
        // One apply stays for the check of the proved forms with their warnings.
        let proof = Proof {
            limit: Some(spend.bound.saturating_sub(1)),
            ..Proof::of(&locals, &all, self.text)
        };
        let refine = Refine {
            text: self.text,
            lang: self.lang(),
        };
        let mut forms: Vec<Form> = kept.iter().map(|found| found.form.clone()).collect();
        forms.sort_by_key(|form| std::cmp::Reverse(refine.removed(std::slice::from_ref(form))));
        let (accepted, refused) = self.proved_forms((&forms, &[]), &proof, &spend.used);
        spend.skip_refused(&refused);
        let proved: Vec<Kept> = (kept.iter())
            .filter(|found| accepted.iter().any(|(form, _)| form.0 == found.form.0))
            .cloned()
            .collect();
        let mut with_kept = notes.with_kept(notes.all(stmt_tokens.trees), (&proved, true));
        with_kept.sort_by_key(|note| std::cmp::Reverse(refine.removed(&note.trial)));
        with_kept.into_iter().map(|note| self.tried(note, &proof, spend)).collect()
    }

    /// The note with its trial forms as its forms when the check accepts them all, and the
    /// text that says so. A note whose trial does not start counts as not tried.
    fn tried(&self, note: Note, proof: &Proof, spend: &Spend) -> Note {
        if note.trial.is_empty() {
            return note;
        }
        let (accepted, refused) = self.proved_forms((&note.trial, &[]), proof, &spend.used);
        if accepted.len() < note.trial.len() {
            spend.skip(usize::from(refused.iter().any(|(_, why)| why == crate::convert::NOT_COUNTED)));
            return note;
        }
        let shown = note
            .trial
            .iter()
            .map(|(_, form)| form.as_str())
            .find(|form| !form.is_empty())
            .unwrap_or_default();
        // The proved form takes the place of the line that says that `refine` tries it.
        let text = note
            .text
            .strip_suffix(REFINE_LINE)
            .map_or(note.text.as_str(), |text| text.trim_end_matches("; "));
        Note {
            text: format!(
                "{text}; the form (the check accepts it; `refine` writes it, and removes the other statements of the group):\n{}",
                crate::coarse::Finer::indent(shown)
            ),
            forms: note.trial.clone(),
            ..note
        }
    }
}

impl Notes<'_> {
    /// The notes `all` with the trial form of each statement of `kept`. With `proved` (the
    /// check accepts each form), a note "pasted code" of the statement gets the form, and a
    /// statement with no such note gets one with the form. Else the note of the statement says
    /// that `refine` tries the form, with no form: a statement with no such note gets one that
    /// names the code that stays.
    pub(crate) fn with_kept(&self, all: Vec<Note>, (kept, proved): (&[Kept], bool)) -> Vec<Note> {
        let mut all = all;
        for found in kept {
            let line = if proved { Kept::text(found) } else { REFINE_LINE.to_string() };
            let forms = if proved { vec![found.form.clone()] } else { Vec::new() };
            let pasted = all
                .iter_mut()
                .find(|note| note.rule == NoteRule::Pasted && note.statement == Some(found.stmt));
            if let Some(note) = pasted {
                note.text = format!("{}; {line}", note.text);
                note.forms = forms;
            } else {
                let text = format!(
                    "the statement writes {} tokens of code that stays on its two sides (`{}`): keep it with a named hole (`$keep1`); {line}",
                    found.tokens, found.shown
                );
                let mut note = self.note(NoteRule::Pasted, found.stmt, text);
                note.forms = forms;
                all.push(note);
            }
        }
        all.sort_by_key(|note| (note.line, note.rule, note.statement));
        all
    }
}

impl Kept {
    /// The part of a note that gives the form.
    fn text(&self) -> String {
        format!(
            "the form with a named hole for the code that stays (the check accepts it; `refine` writes it):\n{}",
            crate::coarse::Finer::indent(&self.form.1)
        )
    }
}
