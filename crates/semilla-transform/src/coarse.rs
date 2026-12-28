//! Checks coarse mappings and gathers hole and similarity answers.
//!
//! An equal definition removed by one statement and added by another must be stated as a
//! move. The checker can prove a finer form for such a coarse answer. Equal text written on
//! both sides of a replacement is explicit context; it does not itself make the form coarse.
//! Holes must carry code that stays. The hole converter and the better forms of quality
//! notes and similarity warnings are tried by refinement, not by an ordinary check.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::check::Report;
use crate::files::{Files, Outcome};
use crate::intent::{Entry, Parser};
use crate::pairs::{At, Coarse, Pairs};
use crate::shown::Shown as _;
use crate::trace::Build;

/// The two trees and the text of an intent file.
pub(crate) struct Checker<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) text: &'a str,
}

/// The result of a check: the report text, true when accepted, and the pairs of a file
/// whose result equals the new tree.
pub(crate) struct Checked {
    pub(crate) text: String,
    pub(crate) accepted: bool,
    pub(crate) pairs: Option<Pairs>,
    /// The pairs of the files whose result equals the new file, when a file differs or a
    /// statement is false: the coarse statements show also then.
    pub(crate) part: Option<Pairs>,
    /// The source files whose result differs from the new file: `part` leaves them out.
    pub(crate) left_out: Vec<String>,
    pub(crate) entries: Vec<Entry>,
    /// The count of the full applies of an intent file that the check ran.
    pub(crate) applies: usize,
    /// The byte range of each coarse statement with a finer form that the check accepts, and
    /// that form.
    pub(crate) refined: Vec<((usize, usize), String)>,
    /// The counts of the full map, when the result equals the new tree.
    pub(crate) map: Option<crate::MapCount>,
    /// The answer of the converter for each statement with a hole over a change (only when the
    /// check tries the forms).
    pub(crate) converted: Vec<crate::convert::Converted>,
    /// The warnings of the similarity, when the result equals the new tree.
    pub(crate) warnings: Vec<crate::Warning>,
    /// The trial form of each statement that writes code that stays, with no trial (see
    /// [`crate::keptforms`]).
    pub(crate) kept: Vec<crate::keptforms::Kept>,
}

/// The answers of the granularity rule: the coarse messages and the notes by statement, the
/// accepted finer forms, and the count of the applies of their trials.
pub(crate) struct Answers {
    pub(crate) coarse: BTreeMap<usize, Vec<String>>,
    pub(crate) notes: BTreeMap<usize, Vec<String>>,
    pub(crate) forms: Vec<((usize, usize), String)>,
    pub(crate) trials: usize,
}

/// The count of the finer forms that change more than one statement (a move in place of a
/// different statement, an inline) that one check tries on the trees for the units of equal
/// elements. Each try is a full apply of the intent file. The forms of one statement go to the
/// trials, whose count is bounded by the count of the forms (see `Checker::finer_verdicts`).
pub(crate) const FORM_TRIES: usize = 2;

/// The byte range of each statement in the intent text, by statement number.
pub(crate) type Spans = BTreeMap<usize, (usize, usize)>;

/// The tries of finer forms that are left, and the count of the applies that ran.
pub(crate) struct Budget {
    left: Cell<usize>,
    applies: Cell<usize>,
}

impl Budget {
    /// Takes one try; false when none is left.
    pub(crate) fn take(&self) -> bool {
        let left = self.left.get();
        self.left.set(left.saturating_sub(1));
        self.applies.set(self.applies.get() + usize::from(left > 0));
        left > 0
    }
}

/// The forms that one run of the check tries, and the answers of the switches of the rule "a
/// hole is context".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Forms {
    /// A trial of a form: no form, and the `SIMILAR:` answers only.
    Trial,
    /// The check: the answers of the switches that are on, with the converted forms.
    Check,
    /// The check of [`Forms::Check`] where each open warning refuses the file (as `-D
    /// warnings` of the Rust compiler).
    Deny,
    /// `refine`: the converted forms. No trial of the converter starts after the time, when it
    /// has one, or after the count of applies.
    Refine(Option<std::time::Instant>, usize),
    /// A later round of `refine`: no converted form.
    Rounds,
}

impl Checker<'_> {
    /// The language of the code of the intent file outside its `file` entries.
    pub(crate) fn lang(&self) -> semilla_syntax::lang::Lang {
        self.old.main_lang(self.new)
    }

    /// The check with the granularity rule, the answers of the rule "a hole is context", and
    /// the finer forms of the coarse statements; `refine` runs [`Checker::run_with`] with
    /// [`Forms::Refine`].
    pub(crate) fn run(&self) -> Checked {
        self.run_with(Forms::Check)
    }

    /// The check of [`Checker::run`] with the forms of `forms`.
    pub(crate) fn run_with(&self, forms: Forms) -> Checked {
        let (mut checked, outcome) = self.plain();
        let mut holes = self.hole_answers(&checked, forms);
        checked.map = holes.map;
        checked.converted = std::mem::take(&mut holes.converted);
        checked.kept = std::mem::take(&mut holes.kept);
        let warned = self.warned(&checked, forms);
        holes.refused.extend(warned.wrong);
        checked.warnings = warned.warnings;
        let Some(pairs) = checked.pairs.as_ref().or(checked.part.as_ref()) else {
            return checked;
        };
        // The count of the sites of each true statement.
        let sites: BTreeMap<usize, usize> = outcome
            .stmts
            .iter()
            .filter_map(|stmt| match &stmt.outcome {
                crate::eval::Outcome::Sites(sites) => Some((stmt.id, sites.len())),
                crate::eval::Outcome::Fail(_) => None,
            })
            .collect();
        let true_ids: BTreeSet<usize> = sites.keys().copied().collect();
        let coarse = pairs.coarse.iter().any(|coarse| true_ids.contains(&coarse.stmt));
        if !coarse && holes.refused.is_empty() && holes.similar.is_empty() && checked.warnings.is_empty() {
            checked.applies += holes.trials;
            checked.refined = holes.forms;
            return checked;
        }
        // A file that is not equal gets no tries: no form can make it accepted.
        let budget = Budget {
            left: Cell::new(if checked.pairs.is_some() && coarse { FORM_TRIES } else { 0 }),
            applies: Cell::new(checked.applies),
        };
        let answers = if coarse {
            self.messages((pairs, &checked.entries), (&budget, &sites), &outcome)
        } else {
            Answers {
                coarse: BTreeMap::new(),
                notes: BTreeMap::new(),
                forms: Vec::new(),
                trials: 0,
            }
        };
        let (text, accepted) = Report {
            outcome: &outcome,
            new: self.new,
            coarse: &answers.coarse,
            notes: &answers.notes,
            refused: &holes.refused,
            holes: holes.holes,
            quality: &holes.similar,
            warnings: (&checked.warnings, forms == Forms::Deny),
        }
        .text();
        checked.text = text.block();
        checked.accepted = accepted;
        checked.applies = budget.applies.get() + answers.trials + holes.trials;
        let taken: BTreeSet<(usize, usize)> = answers.forms.iter().map(|(span, _)| *span).collect();
        let more = holes.forms.into_iter().filter(|(span, _)| !taken.contains(span));
        checked.refined = answers.forms.into_iter().chain(more).collect();
        checked
    }

    /// The warnings of the similarity of a file whose result equals the new tree; none for a
    /// trial of a form.
    fn warned(&self, checked: &Checked, forms: Forms) -> crate::warnings::Warned {
        let Some(pairs) = checked.pairs.as_ref().filter(|_| forms != Forms::Trial) else {
            return crate::warnings::Warned::default();
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.old, self.new),
            text: self.text,
        };
        stmt_tokens.warned(&stmt_tokens.sides())
    }

    /// The check with no granularity rule, the pairs when the result equals the new tree, and
    /// the outcome of the apply.
    pub(crate) fn plain(&self) -> (Checked, Outcome) {
        self.plain_as(None)
    }

    /// The check of [`Checker::plain`], with the second evaluation as `again` says (see
    /// `Outcome::apply_as`).
    pub(crate) fn plain_as(&self, again: Option<bool>) -> (Checked, Outcome) {
        let entries = Parser::parse(self.text, self.lang());
        let mut outcome = Outcome::apply_as(self.old, self.new, &entries, again);
        let (text, equal) = Report {
            outcome: &outcome,
            new: self.new,
            coarse: &BTreeMap::new(),
            notes: &BTreeMap::new(),
            refused: &BTreeMap::new(),
            holes: 0,
            quality: &BTreeMap::new(),
            warnings: (&[], false),
        }
        .text();
        let (old, new) = if equal {
            (self.old.clone(), self.new.clone())
        } else {
            self.equal_files(&outcome)
        };
        let left_out = Checker::left_out(&new, &outcome);
        let text = if equal { text } else { Checker::not_run(text, &left_out) };
        let map = Build {
            old: &old,
            new: &new,
            outcome: &outcome,
            entries: &entries,
        }
        .map();
        let pairs = Pairs::build(map, std::mem::take(&mut outcome.data_lines), (&outcome.renames, &outcome.file_moves));
        let (pairs, part) = if equal { (Some(pairs), None) } else { (None, Some(pairs)) };
        let checked = Checked {
            text: text.block(),
            accepted: equal,
            pairs,
            part,
            left_out,
            entries,
            applies: 1,
            refined: Vec::new(),
            map: None,
            converted: Vec::new(),
            warnings: Vec::new(),
            kept: Vec::new(),
        };
        (checked, outcome)
    }

    /// The report with a line for each source file of the new tree that the coarse check
    /// leaves out: the coarse rule reads the token map of a result that equals the new file,
    /// so a file that differs (a false statement gives no edit) gets its coarse answers only
    /// in a run where it is equal.
    fn not_run(text: String, left: &[String]) -> String {
        if left.is_empty() {
            return text;
        }
        let lines = left.iter().fold(String::new(), |mut out, path| {
            let _ = writeln!(
                out,
                "file \"{path}\": the coarse check of this file did not run: it needs a result that equals the new file"
            );
            out
        });
        match text.rfind("\nresult: ") {
            Some(at) => format!("{}\n{}{}", &text[..at], lines, &text[at + 1..]),
            None => text + &lines,
        }
    }

    /// The source files of the result that the files `kept` leave out.
    fn left_out(kept: &Files, outcome: &Outcome) -> Vec<String> {
        outcome
            .files
            .texts
            .keys()
            .filter(|path| outcome.files.lang_of(path).is_some() && !kept.texts.contains_key(*path))
            .cloned()
            .collect()
    }

    /// The old files and the new files with no file whose result differs from the new file.
    fn equal_files(&self, outcome: &Outcome) -> (Files, Files) {
        let result = &outcome.files.texts;
        let differ: std::collections::BTreeSet<&String> = result
            .keys()
            .chain(self.new.texts.keys())
            .filter(|path| crate::check::FileDiff::of(self.new, path, result.get(*path)).is_some())
            .collect();
        let keep = |files: &Files, old: bool| Files {
            data: files.data.clone(),
            non_utf8: files.non_utf8.clone(),
            texts: files
                .texts
                .iter()
                .filter(|(path, _)| {
                    let to = if old { outcome.renames.get(*path).unwrap_or(path) } else { path };
                    !differ.contains(to) && !differ.contains(path)
                })
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect(),
            modes: BTreeMap::new(),
        };
        (keep(self.old, true), keep(self.new, false))
    }

    /// The answers of each true statement with a coarse unit: one message for each unit. A unit
    /// of a rule that needs a finer form (an equal child that a statement writes again, one
    /// element inside the other) makes its statement coarse only when the check accepts a
    /// finer form in its place; else the unit is a note. The units are in files whose result
    /// equals the new file, so the trials run also when a different file differs.
    fn messages(&self, (pairs, entries): (&Pairs, &[Entry]), (budget, sites): (&Budget, &BTreeMap<usize, usize>), outcome: &Outcome) -> Answers {
        let site_files: &BTreeMap<usize, BTreeSet<String>> = &outcome
            .stmts
            .iter()
            .filter_map(|stmt| match &stmt.outcome {
                crate::eval::Outcome::Sites(sites) => Some((stmt.id, sites.iter().map(|(file, _)| file.clone()).collect())),
                crate::eval::Outcome::Fail(_) => None,
            })
            .collect();
        let renames = &outcome.renames;
        let mut all = Vec::new();
        Entry::stmts(entries, &mut all);
        let spans: BTreeMap<usize, (usize, usize)> = all.iter().map(|stmt| (stmt.id, stmt.span)).collect();
        let held = Entry::scope_texts(entries);
        // The units are in files whose result equals the new file, so the trials run also when
        // a different file differs.
        let tried = crate::slots::Tried {
            sites,
            site_files,
            held: &held,
            renames,
            again: outcome.again,
        };
        let found = self.finer_verdicts(pairs, &spans, &tried);
        let mut answers = Answers {
            coarse: BTreeMap::new(),
            notes: BTreeMap::new(),
            forms: Vec::new(),
            trials: found.trials,
        };
        for coarse in pairs.coarse.iter().filter(|coarse| sites.contains_key(&coarse.stmt)) {
            let first = answers.coarse.get(&coarse.stmt).is_none_or(Vec::is_empty);
            let form = found.forms.get(&coarse.stmt).map(|form| (form, first));
            let message = self.message(pairs, coarse, (&spans, budget), form);
            answers.coarse.entry(coarse.stmt).or_default().push(message);
        }
        answers.forms = found
            .forms
            .iter()
            .filter(|(stmt, _)| answers.coarse.contains_key(stmt))
            .filter_map(|(stmt, form)| Some((*spans.get(stmt)?, form.clone())))
            .collect();
        answers
    }

    /// The message of one coarse unit: the equal elements, and a finer form only when the
    /// check accepts it in place of the statement; else the kind of statement that says the
    /// edit. `form` is the form of the statement that the trials accept, and true for the
    /// first unit of the statement; the tries here are the forms that change more than this
    /// statement (a move in place of a different statement, an inline).
    fn message(&self, pairs: &Pairs, coarse: &Coarse, (spans, budget): (&Spans, &Budget), form: Option<(&String, bool)>) -> String {
        let mut text = format!(
            "it pairs {} old element(s) ({}) with {} new element(s) ({}), and {} of them have equal tokens on the two sides:",
            coarse.old.len(),
            pairs.side(&coarse.old, true),
            coarse.new.len(),
            pairs.side(&coarse.new, false),
            coarse.equal.len()
        );
        coarse.equal.iter().for_each(|(o, n)| {
            let _ = write!(text, "\n        keep: {}", Finer::keep(pairs, o, n));
        });
        match form {
            Some((form, true)) => {
                let _ = write!(
                    text,
                    "\n      a finer form (the check accepts it in place of this statement):\n{}",
                    Finer::indent(form)
                );
                return text;
            }
            Some((_, false)) => return text + "\n      the finer form above says this part too",
            None => {}
        }
        let finer = Finer { pairs, coarse };
        let span = spans.get(&coarse.stmt).copied();
        // The statements of a run between equal elements are in the scope of one item: for an
        // equal element that goes to a different item, the finer form is the statement with a
        // hole for it. Doc lines that differ are a `doc` statement.
        let holes = span
            .filter(|_| finer.crosses() && !finer.only_docs())
            .and_then(|span| finer.holes(&self.text[span.0..span.1]).map(|form| (span, form)));
        let tries = holes
            .map(|(span, form)| Try {
                edits: vec![(span, form.clone())],
                head: "this statement".to_string(),
                shown: Finer::indent(&form),
            })
            .into_iter()
            .chain(span.map_or_else(Vec::new, |span| finer.tries(span, spans)))
            .filter(|tried| span.is_none_or(|span| tried.edits.iter().any(|(at, _)| *at != span)))
            .collect::<Vec<Try>>();
        let found = tries.iter().find(|tried| budget.take() && self.accepts_edits(&tried.edits).is_none());
        match found {
            Some(form) => {
                let _ = write!(
                    text,
                    "\n      a finer form (the check accepts it in place of {}):\n{}",
                    form.head, form.shown
                );
            }
            None => {
                let _ = write!(text, "\n      {}", finer.hint());
            }
        }
        text
    }

    /// `None` when the intent file with each text of `edits` in place of its bytes is
    /// accepted with no coarse statement in the texts; else the first reason.
    pub(crate) fn accepts_edits(&self, edits: &[((usize, usize), String)]) -> Option<String> {
        let mut edits = edits.to_vec();
        edits.sort_by_key(|((lo, _), _)| *lo);
        // The byte ranges of the texts of the edits in the new intent text.
        let placed: Vec<(usize, usize)> = edits
            .iter()
            .scan(0isize, |shift, ((lo, hi), with)| {
                let start = lo.saturating_add_signed(*shift);
                *shift += isize::try_from(with.len()).unwrap_or(0) - isize::try_from(hi - lo).unwrap_or(0);
                Some((start, start + with.len()))
            })
            .collect();
        // The edits apply from the end of the text, so each range keeps its bytes.
        let text = edits.iter().rev().fold(self.text.to_string(), |text, ((lo, hi), with)| {
            format!("{}{with}{}", &text[..*lo], &text[*hi..])
        });
        let (checked, _) = Checker {
            old: self.old,
            new: self.new,
            text: &text,
        }
        .plain();
        let first_bad = || {
            checked
                .text
                .lines()
                .find(|line| line.contains("FALSE") || line.contains("DIFFERS") || line.starts_with("ERROR"))
                .map(crate::lex::Tokens::cut)
        };
        let Some(pairs) = &checked.pairs else {
            return Some(first_bad().unwrap_or_else(|| "not equal".to_string()));
        };
        let mut all = Vec::new();
        Entry::stmts(&checked.entries, &mut all);
        let inside = |id: usize| {
            all.iter()
                .any(|stmt| stmt.id == id && placed.iter().any(|(start, end)| stmt.span.0 >= *start && stmt.span.0 < *end))
        };
        pairs
            .coarse
            .iter()
            .find(|coarse| inside(coarse.stmt))
            .map(|coarse| format!("statement {} of the form is coarse too", coarse.stmt))
    }
}

/// The finer form of a coarse unit: a statement for each run between the equal elements.
pub(crate) struct Finer<'a> {
    pub(crate) pairs: &'a Pairs,
    pub(crate) coarse: &'a Coarse,
}

/// One finer form to try: the edits of the intent text, the statements that it takes the
/// place of, and the text to show.
struct Try {
    edits: Vec<((usize, usize), String)>,
    head: String,
    shown: String,
}

impl Finer<'_> {
    /// The finer forms to try, in order: the moves of items into a different parent, an
    /// inline, then the statements of `forms`.
    fn tries(&self, span: (usize, usize), spans: &Spans) -> Vec<Try> {
        let at = |stmt: &usize| spans.get(stmt).copied().unwrap_or(span);
        if let Some(moves) = self.cross() {
            let alone = self.alone().then_some((span, String::new()));
            let places: Vec<String> = moves.iter().map(|(stmt, _)| stmt.to_string()).collect();
            let word = if places.len() == 1 { "statement" } else { "statements" };
            let also = if alone.is_some() {
                format!(", and with no statement {}", self.coarse.stmt)
            } else {
                String::new()
            };
            let forms = if moves.iter().any(|(_, texts)| texts[0] != texts[1]) { 2 } else { 1 };
            return (0..forms)
                .map(|form| Try {
                    edits: moves
                        .iter()
                        .map(|(stmt, texts)| (at(stmt), texts[form].clone()))
                        .chain(alone.clone())
                        .collect(),
                    head: format!("{word} {}{also}", places.join(", ")),
                    shown: match moves.as_slice() {
                        [(_, texts)] => Finer::indent(&texts[form]),
                        _ => moves.iter().fold(String::new(), |mut out, (stmt, texts)| {
                            let _ = write!(out, "        for statement {stmt}:\n{}", Finer::indent(&Finer::indent(&texts[form])));
                            out
                        }),
                    },
                })
                .collect();
        }
        let inline = self.inline().map(|(form, remover)| Try {
            edits: vec![(span, form.clone()), (at(&remover), String::new())],
            head: format!("this statement, and with no statement {remover}"),
            shown: Finer::indent(&form),
        });
        inline
            .into_iter()
            .chain(self.forms(&[]).into_iter().map(|form| Try {
                edits: vec![(span, form.clone())],
                head: "this statement".to_string(),
                shown: Finer::indent(&form),
            }))
            .collect()
    }

    /// True when the first equal element is in a different file or a different item on the
    /// two sides.
    fn crosses(&self) -> bool {
        self.coarse.equal.first().is_some_and(|(o, n)| {
            let (old_els, new_els) = (&self.pairs.old_els[&o.0], &self.pairs.new_els[&n.0]);
            let label = |els: &crate::elems::Els, i: usize| Finer::item(els, i).map(|k| els.list[k].label.clone());
            o.0 != n.0 || label(old_els, o.1) != label(new_els, n.1)
        })
    }

    /// The statement `text` with a hole for each equal element whose text occurs as many
    /// times in its OLD as in its NEW (see [`Finer::sides`]): the first occurrence
    /// on each side becomes the hole, `fn n($keep1) $b` for `fn n(&mut self) $b`. `None` when
    /// no element has such a text. The check of the form shows whether the hole is right.
    fn holes(&self, text: &str) -> Option<String> {
        let texts = self.coarse.equal.iter().filter_map(|(o, n)| {
            let (eo, en) = (&self.pairs.old_els[&o.0].list[o.1], &self.pairs.new_els[&n.0].list[n.1]);
            let a = Finer::show(&self.pairs.map.old[&o.0].tokens, (eo.lo, eo.hi));
            let b = Finer::show(&self.pairs.map.new[&n.0].tokens, (en.lo, en.hi));
            (a == b && !a.is_empty()).then_some(a)
        });
        Finer::holes_of(text, texts)
    }

    /// The two sides of the arrow of a statement: its first `=>` outside braces, because the
    /// code of a side can have an arrow of its own (`(a) => b` in JavaScript). A brace in a
    /// string can hide the arrow: then the statement gets no hole.
    pub(crate) fn sides(text: &str) -> Option<(&str, &str)> {
        let depth = |part: &str| part.matches('{').count().checked_sub(part.matches('}').count());
        let outer = text.match_indices("=>").find(|(at, _)| depth(&text[..*at]) == Some(0));
        outer.map(|(at, arrow)| (&text[..at], &text[at + arrow.len()..]))
    }

    /// The statement `text` with a hole for each of `texts` that occurs as many times in its
    /// OLD as in its NEW; `None` when none does.
    pub(crate) fn holes_of(text: &str, texts: impl Iterator<Item = String>) -> Option<String> {
        let (old, new) = Finer::sides(text)?;
        let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let once = |side: &str, part: &str| {
            let at: Vec<usize> = side
                .match_indices(part)
                .map(|(at, _)| at)
                .filter(|at| {
                    let before = side[..*at].chars().next_back();
                    let after = side[at + part.len()..].chars().next();
                    !before.is_some_and(ident) && !after.is_some_and(ident)
                })
                .collect();
            at.first().map(|first| (*first, at.len()))
        };
        let (old, new, count) = texts.fold((old.to_string(), new.to_string(), 0), |(old, new, count), part| {
            match (once(&old, &part), once(&new, &part)) {
                (Some((a, many)), Some((b, also))) if many == also => {
                    let hole = format!("$keep{}", count + 1);
                    let put = |side: &str, at: usize| format!("{}{hole}{}", &side[..at], &side[at + part.len()..]);
                    (put(&old, a), put(&new, b), count + 1)
                }
                _ => (old, new, count),
            }
        });
        (count > 0).then(|| format!("{old}=>{new}"))
    }

    /// The kind of statement that says the edit, from the place of the first equal pair, with
    /// the scope words that a name with twins needs.
    fn hint(&self) -> String {
        let head = "no finer form that the check accepts in place of this statement;";
        if self.only_docs() {
            let item = self
                .scope()
                .and_then(|scope| scope.strip_prefix("in ").map(str::to_string))
                .unwrap_or_default();
            return format!("{head} the elements that differ are doc lines: say the edit with `doc {item}`");
        }
        let Some((o, n)) = self.coarse.equal.first() else {
            return head.to_string();
        };
        let (old_els, new_els) = (&self.pairs.old_els[&o.0], &self.pairs.new_els[&n.0]);
        let (item_o, item_n) = (Finer::item(old_els, o.1), Finer::item(new_els, n.1));
        let label = |els: &crate::elems::Els, item: Option<usize>| item.map(|k| els.list[k].label.clone());
        // The old item and the new item are one item when the new item holds an old token of
        // the old item: a statement moves or extracts that code, so the equal element is code
        // that did not change.
        let carried = item_o
            .zip(item_n)
            .is_some_and(|(ko, kn)| self.pairs.carries(&(o.0.clone(), ko), &(n.0.clone(), kn)));
        if !carried && (o.0 != n.0 || label(old_els, item_o) != label(new_els, item_n)) {
            let target = item_n.map_or_else(|| format!("file \"{}\"", n.0), |k| Finer::named(&new_els.list[k].label));
            let scope = item_n.map_or_else(String::new, |k| self.scope_words((&n.0, k), false));
            // A target that the old tree does not have needs its own statement, else the move
            // is false.
            let label = item_n.map(|k| new_els.list[k].label.clone());
            let is_new = label.is_some_and(|label| !self.pairs.old_els.values().any(|els| els.list.iter().any(|el| el.label == label)));
            let add = if is_new {
                format!("; {target} is new: the move also needs the statement `add {target}`")
            } else {
                String::new()
            };
            return format!(
                "{head} the equal elements are the same code in a different item: say it with a `move` to a named target (`move {{ OLD }} to {target}`), or with an extract (`move {{ RUN }} => {{ CALL }} to {target}`) when a call takes their place{add}{scope}"
            );
        }
        let scope = item_o.map_or_else(String::new, |k| self.scope_words((&o.0, k), true));
        let (depth_o, depth_n) = (Finer::depth(old_els, o.1, item_o), Finer::depth(new_els, n.1, item_n));
        let kind = match depth_n.cmp(&depth_o) {
            std::cmp::Ordering::Greater => {
                "the equal elements go unchanged into new code: say it with a `wrap { OLD } => { NEW … }`, or with a hole for the equal part (`$x` on the two sides)"
            }
            std::cmp::Ordering::Less => {
                "the equal elements leave their block: say it with a hole for the equal part (`rewrite { { $..b } } => { $..b }`, or `$x` on the two sides), or with a `move { OLD } to before { ANCHOR }`"
            }
            std::cmp::Ordering::Equal => {
                "the equal elements are code that did not change: write a statement for each run between them, or a hole for each equal element (`$x` on the two sides); an equal element at a different place is a `move { OLD } to after { ANCHOR }`"
            }
        };
        let el = &old_els.list[o.1];
        let first = crate::lex::Tokens::cut(&Finer::show(&self.pairs.map.old[&o.0].tokens, (el.lo, el.hi)));
        format!("{head} {kind}{scope}; the first equal element is `{first}`")
    }

    /// The nearest named item around element `i`.
    fn item(els: &crate::elems::Els, i: usize) -> Option<usize> {
        std::iter::successors(els.list[i].parent, |k| els.list[*k].parent).find(|k| {
            els.list[*k]
                .label
                .split_once(' ')
                .is_some_and(|(kind, _)| crate::intent::KINDS.contains(&kind))
        })
    }

    /// The count of the parents of element `i` below item `item`.
    fn depth(els: &crate::elems::Els, i: usize, item: Option<usize>) -> usize {
        std::iter::successors(els.list[i].parent, |k| els.list[*k].parent)
            .take_while(|k| Some(*k) != item)
            .count()
    }

    /// The label of an item as a target: `fn x`, `impl { H }`.
    fn named(label: &str) -> String {
        match label.split_once(' ') {
            Some(("impl", head)) => format!("impl {{ {head} }}"),
            _ => label.to_string(),
        }
    }

    /// The scope words for item `k` when its label has twins on its side: the outer items and
    /// the file (`in impl { S } in file "src/b.rs"`), as a note.
    fn scope_words(&self, (file, k): (&String, usize), old: bool) -> String {
        let all = if old { &self.pairs.old_els } else { &self.pairs.new_els };
        let els = &all[file];
        let label = &els.list[k].label;
        let twins: usize = all.values().map(|els| els.list.iter().filter(|el| el.label == *label).count()).sum();
        if twins < 2 {
            return String::new();
        }
        let outer: String = std::iter::successors(els.list[k].parent, |p| els.list[*p].parent)
            .filter(|p| {
                els.list[*p]
                    .label
                    .split_once(' ')
                    .is_some_and(|(kind, _)| crate::intent::KINDS.contains(&kind))
            })
            .fold(String::new(), |mut out, p| {
                let _ = write!(out, " in {}", Finer::named(&els.list[p].label));
                out
            });
        let side = if old { "old" } else { "new" };
        format!(
            "; the {side} tree has {twins} items `{}`: name it as `{}{outer} in file \"{file}\"`",
            Finer::named(label),
            Finer::named(label)
        )
    }
    /// The forms to try: the statements inside the scope of their item, then with a kept
    /// neighbor as a hole that fixes the place of each run, then alone, then a `wrap`. A scope
    /// in `held` holds the statement already and is no part of a form.
    pub(crate) fn forms(&self, held: &[String]) -> Vec<String> {
        let scoped = |body: String| match self.scope().filter(|scope| !held.contains(scope)) {
            Some(scope) => format!("{scope} {{\n{}}}\n", Finer::indent(&body)),
            None => body,
        };
        let body = self.statements(false);
        let docs = self
            .only_docs()
            .then(|| self.scope())
            .flatten()
            .and_then(|scope| scope.strip_prefix("in ").map(|item| format!("doc {item}\n")));
        let moves = self.moves().map(scoped);
        let wraps = self.wrap().map(|wrap| [wrap.clone(), scoped(wrap)]).into_iter().flatten();
        let empty = |form: &String| {
            form.lines()
                .map(str::trim)
                .all(|line| line.is_empty() || line == "}" || line.ends_with('{'))
        };
        docs.into_iter()
            .chain(moves)
            .chain([scoped(body.clone()), scoped(self.statements(true)), body])
            .chain(wraps)
            .filter(|form| !empty(form))
            .collect()
    }

    /// The moves of the items of a unit into a different parent, in place of the statements
    /// that remove the old items alone: `move fn g to trait B` (form 0), and with the outer
    /// items of the target (`to impl { S } in mod m`, form 1). For each remover statement:
    /// the two texts. `None` when an equal pair is no such move.
    pub(crate) fn cross(&self) -> Option<Vec<(usize, [String; 2])>> {
        let mut moves: BTreeMap<usize, [String; 2]> = BTreeMap::new();
        self.coarse.equal.iter().try_for_each(|pair| {
            let (stmt, [short, long]) = self.cross_one(pair)?;
            let texts = moves.entry(stmt).or_default();
            texts[0].push_str(&short);
            texts[1].push_str(&long);
            Some(())
        })?;
        Some(moves.into_iter().collect())
    }

    /// The remover statement of one equal pair under different parents, and its two moves.
    fn cross_one(&self, (o, n): &(At, At)) -> Option<(usize, [String; 2])> {
        let (old_els, new_els) = (&self.pairs.old_els[&o.0], &self.pairs.new_els[&n.0]);
        let named = |label: &str| {
            let (kind, name) = label.split_once(' ')?;
            crate::intent::KINDS.contains(&kind).then(|| {
                if kind == "impl" {
                    format!("impl {{ {name} }}")
                } else {
                    label.to_string()
                }
            })
        };
        let moved = named(&old_els.list[o.1].label)?;
        let remover = self
            .pairs
            .records
            .iter()
            .find(|r| r.kind == crate::pairs::Kind::Removed && r.old.as_slice() == std::slice::from_ref(o))?;
        let stmt = *remover.stmts.first().filter(|stmt| **stmt != self.coarse.stmt)?;
        let parents: Vec<String> = std::iter::successors(new_els.list[n.1].parent, |k| new_els.list[*k].parent)
            .map(|k| named(&new_els.list[k].label))
            .collect::<Option<Vec<String>>>()?;
        let target = parents.first()?;
        let path: Vec<String> = parents.iter().skip(1).map(|outer| format!(" in {outer}")).collect();
        Some((
            stmt,
            [
                format!("move {moved} to {target}\n"),
                format!("move {moved} to {target}{}\n", path.concat()),
            ],
        ))
    }

    /// True when the coarse statement makes only the new element of the unit: the move takes
    /// its place, so the finer form leaves the statement out.
    fn alone(&self) -> bool {
        // A parent that changes only in its parts is no edit of its own.
        let mine: Vec<&crate::pairs::Record> = self
            .pairs
            .records
            .iter()
            .filter(|r| r.stmts.contains(&self.coarse.stmt) && (r.kind != crate::pairs::Kind::Changed || r.stated))
            .collect();
        matches!(mine.as_slice(), [one] if one.new == self.coarse.new && one.old.is_empty())
    }

    /// A `move` for each element that has no equal partner at its place but an equal element
    /// at a different place of the unit (a swap), when each such element has one: the anchor is
    /// the kept element before its new place, or else the kept element after it.
    fn moves(&self) -> Option<String> {
        let kept_new = |n: &At| self.coarse.equal.iter().find(|(_, m)| m == n).map(|(o, _)| o.clone());
        let free_old: Vec<&At> = self
            .coarse
            .old
            .iter()
            .filter(|o| !self.coarse.equal.iter().any(|(k, _)| k == *o))
            .collect();
        let free_new: Vec<&At> = self.coarse.new.iter().filter(|n| kept_new(n).is_none()).collect();
        if free_old.is_empty() || free_old.len() != free_new.len() {
            return None;
        }
        let lines: Option<Vec<String>> = free_old
            .iter()
            .map(|o| {
                let k = free_new.iter().position(|n| self.pairs.equal(o, n))?;
                let at = self.coarse.new.iter().position(|n| n == free_new[k])?;
                let show = |keep: At| self.pattern(std::slice::from_ref(&keep), true);
                let before = self.coarse.new[..at]
                    .iter()
                    .rev()
                    .find_map(kept_new)
                    .map(|keep| format!("after {{ {} }}", show(keep)));
                let after = || {
                    self.coarse.new[at + 1..]
                        .iter()
                        .find_map(kept_new)
                        .map(|keep| format!("before {{ {} }}", show(keep)))
                };
                Some(format!(
                    "move {{ {} }} to {}\n",
                    self.pattern(std::slice::from_ref(*o), true),
                    before.or_else(after)?
                ))
            })
            .collect();
        lines.map(|lines| lines.concat())
    }

    /// True if each element of the unit that has no equal partner is a doc comment, and there
    /// is one such element.
    fn only_docs(&self) -> bool {
        let equal_old = |at: &At| self.coarse.equal.iter().any(|(o, _)| o == at);
        let equal_new = |at: &At| self.coarse.equal.iter().any(|(_, n)| n == at);
        let doc = |els: &crate::elems::Els, i: usize| els.list[i].label.starts_with("doc ");
        let olds = self
            .coarse
            .old
            .iter()
            .filter(|at| !equal_old(at))
            .all(|(file, i)| doc(&self.pairs.old_els[file], *i));
        let news = self
            .coarse
            .new
            .iter()
            .filter(|at| !equal_new(at))
            .all(|(file, i)| doc(&self.pairs.new_els[file], *i));
        let any_doc = self.coarse.old.iter().any(|at| !equal_old(at)) || self.coarse.new.iter().any(|at| !equal_new(at));
        olds && news && any_doc
    }

    /// A `wrap` when the equal pairs are one run of old statements that goes unchanged into
    /// new code: `wrap { OLD } => { if c { … } }`. NEW is the outermost element around the
    /// new run whose other tokens are all new.
    fn wrap(&self) -> Option<String> {
        let (first, last) = (self.coarse.equal.first()?, self.coarse.equal.last()?);
        let ((nfile, n0), (lfile, n1)) = (&first.1, &last.1);
        if nfile != lfile {
            return None;
        }
        let els = &self.pairs.new_els[nfile];
        let provs = &self.pairs.map.toks[nfile].0;
        let (lo, hi) = (els.list[*n0].lo, els.list[*n1].hi);
        let made = |a: usize, b: usize| provs[a..b].iter().all(|prov| matches!(prov, crate::trace::Prov::Made(_)));
        let outer = std::iter::successors(els.list[*n0].parent, |k| els.list[*k].parent)
            .take_while(|k| {
                let el = &els.list[*k];
                el.lo <= lo && hi <= el.hi && made(el.lo, lo) && made(hi, el.hi)
            })
            .last()?;
        let el = &els.list[outer];
        let tokens = &self.pairs.map.new[nfile].tokens;
        let olds: Vec<At> = self.coarse.equal.iter().map(|(o, _)| o.clone()).collect();
        Some(format!(
            "wrap {{ {} }} => {{ {} … {} }}\n",
            self.pattern(&olds, true),
            Finer::show(tokens, (el.lo, lo)),
            Finer::show(tokens, (hi, el.hi))
        ))
    }

    /// An inline when the equal old elements are statements of the body of a function that a
    /// different statement removes, and the coarse statement replaces a call with them:
    /// `inline fn f into { SITE }`, and the statement that removes `fn f`.
    pub(crate) fn inline(&self) -> Option<(String, usize)> {
        let (ofile, o0) = &self.coarse.equal.first()?.0;
        let els = &self.pairs.old_els[ofile];
        let item = std::iter::successors(els.list[*o0].parent, |k| els.list[*k].parent).find(|k| els.list[*k].label.starts_with("fn "))?;
        let name = els.list[item].label.strip_prefix("fn ")?;
        let at = (ofile.clone(), item);
        let records = &self.pairs.records;
        let record = records
            .iter()
            .find(|r| r.kind == crate::pairs::Kind::Removed && r.old.as_slice() == std::slice::from_ref(&at))?;
        let remover = *record.stmts.first().filter(|stmt| **stmt != self.coarse.stmt)?;
        let (nfile, n0) = &self.coarse.equal.first()?.1;
        let new_els = &self.pairs.new_els[nfile];
        let holds = |(file, n): &At| file == nfile && std::iter::successors(Some(*n0), |k| new_els.list[*k].parent).any(|k| k == *n);
        let group = records
            .iter()
            .find(|r| r.kind == crate::pairs::Kind::Group && r.stmts.contains(&self.coarse.stmt) && r.new.iter().any(holds))?;
        Some((format!("inline fn {name} into {{ {} }}\n", self.pattern(&group.old, true)), remover))
    }

    /// The equal pairs as marks in the two runs: the index of the old and of the new element.
    /// Only the pairs inside the two runs that keep the order of both runs are marks, so each
    /// gap between two marks is a run on each side.
    fn marks(&self) -> Vec<(usize, usize)> {
        let (old, new) = (&self.coarse.old, &self.coarse.new);
        let at = |run: &[At], el: &At| run.iter().position(|x| x == el);
        let mut found: Vec<(usize, usize)> = self.coarse.equal.iter().filter_map(|(o, n)| Some((at(old, o)?, at(new, n)?))).collect();
        found.sort_unstable();
        found.iter().fold(Vec::new(), |mut marks: Vec<(usize, usize)>, (i, j)| {
            if marks.last().is_none_or(|(a, b)| i > a && j > b) {
                marks.push((*i, *j));
            }
            marks
        })
    }

    fn statements(&self, anchored: bool) -> String {
        let (old, new) = (&self.coarse.old, &self.coarse.new);
        let marks = self.marks();
        let starts = std::iter::once((0, 0)).chain(marks.iter().map(|(i, j)| (i + 1, j + 1)));
        let ends = marks.iter().copied().chain(std::iter::once((old.len(), new.len())));
        let moved = (self.coarse.old.len() == 1 && marks.len() == 1 && old[0].0 != new[0].0)
            .then(|| format!("move {{ {} }} to file \"{}\" at end\n", self.pattern(old, true), new[0].0));
        let gaps: String = starts
            .zip(ends)
            .enumerate()
            .filter_map(|(k, ((i0, j0), (i1, j1)))| {
                let gap = (&old[i0..i1], &new[j0..j1]);
                if let Some(leaves) = self.use_leaves(gap, (old.get(i0.wrapping_sub(1)), old.get(i1))) {
                    return Some(leaves);
                }
                if !anchored || gap.0.is_empty() {
                    return self.gap(gap.0, gap.1);
                }
                let list = |(file, i): &At| self.pairs.old_els[file].list[*i].list;
                let left = (i0 > 0).then(|| &old[i0 - 1]).filter(|keep| list(keep) == list(&gap.0[0]));
                left.map_or_else(|| self.gap(gap.0, gap.1), |keep| Some(self.anchored(gap, keep, k)))
            })
            .collect();
        moved.unwrap_or(gaps)
    }

    /// A `replace` of a run with the kept element before it as a hole on the two sides.
    fn anchored(&self, (os, ns): (&[At], &[At]), (file, keep): &At, k: usize) -> String {
        let label = &self.pairs.old_els[file].list[*keep].label;
        let kind = match label.split_once(' ').map(|(word, _)| word) {
            Some("stmt") => ":stmt",
            Some(word) if crate::intent::KINDS.contains(&word) || word == "item" => ":item",
            _ => "",
        };
        let hole = format!("$keep{k}");
        let old = self.pattern(os, true);
        let new = if ns.is_empty() { String::new() } else { self.full(ns) };
        format!("replace {{ {hole}{kind} {old} }} => {{ {hole} {new} }}\n")
    }

    /// The file, the first element, and the last element in that file of a run that is not
    /// empty: a run that crosses files is cut at the end of its first file.
    fn ends(run: &[At]) -> (&String, &usize, &usize) {
        let (file, first) = &run[0];
        let last = run.iter().take_while(|(other, _)| other == file).map(|(_, i)| i).last().unwrap_or(first);
        (file, first, last)
    }

    /// The whole text of a run of new elements.
    fn full(&self, run: &[At]) -> String {
        let (file, first, last) = Finer::ends(run);
        let els = &self.pairs.new_els[file];
        Finer::show(&self.pairs.map.new[file].tokens, (els.list[*first].lo, els.list[*last].hi))
    }

    /// The tokens `lo..hi` with a space where the source has one and a line break after a doc
    /// comment, as the text of a statement side (`Pattern::side_text`).
    pub(crate) fn show(tokens: &crate::lex::Tokens, (lo, hi): (usize, usize)) -> String {
        if tokens.lang.is_lowered() {
            return crate::pattern::Pattern::side_text(&tokens.code(lo, hi), tokens.lang);
        }
        let text = (lo..hi).fold(String::new(), |mut text, i| {
            let tok = &tokens.toks[i];
            let gap = if i > lo && tokens.toks[i - 1].end < tok.start { " " } else { "" };
            let end = if tok.class == crate::lex::Class::Doc { "\n" } else { "" };
            let _ = write!(text, "{gap}{}{end}", tok.text);
            text
        });
        crate::pattern::Pattern::side_text(&text, tokens.lang)
    }

    /// One statement for a run of old elements and a run of new elements.
    fn gap(&self, os: &[At], ns: &[At]) -> Option<String> {
        let ins = self.pairs.insides(os, ns);
        if !ins.is_empty() {
            return Some(self.split_run((os, ns), &ins));
        }
        match (os.is_empty(), ns.is_empty()) {
            (true, true) => None,
            (false, true) => Some(format!("remove {{ {} }}\n", self.pattern(os, true))),
            (true, false) => Some(format!("add {{ {} }}\n", self.pattern(ns, false))),
            (false, false) => Some(format!("replace {{ {} }} => {{ {} }}\n", self.pattern(os, true), self.pattern(ns, false))),
        }
    }

    /// The tokens of a run: whole when short, else its first token trees, `…`, and its last
    /// token tree.
    pub(crate) fn pattern(&self, run: &[At], old: bool) -> String {
        let (file, first, last) = Finer::ends(run);
        let (els, src) = if old {
            (&self.pairs.old_els[file], &self.pairs.map.old[file])
        } else {
            (&self.pairs.new_els[file], &self.pairs.map.new[file])
        };
        // The tail is the whole last element when it is short, so that a shorter run (one
        // that ends at an earlier `;`) does not fit the pattern.
        let last_lo = els.list[*last].lo;
        let tail = (first != last).then_some(last_lo);
        Finer::cut(&src.tokens, (els.list[*first].lo, els.list[*last].hi), old, tail)
    }

    /// The tokens `lo..hi`: whole when short, else the first token trees, `…`, and (on the old
    /// side) the last token tree, or the tokens from `tail` when they are short.
    pub(crate) fn cut(tokens: &crate::lex::Tokens, (lo, hi): (usize, usize), old: bool, tail: Option<usize>) -> String {
        let trees: Vec<(usize, usize)> = std::iter::successors(Some(lo), |at| Some(tokens.tree_end[*at].max(at + 1)).filter(|next| *next < hi))
            .map(|at| (at, tokens.tree_end[at].max(at + 1).min(hi)))
            .collect();
        let show = |a: usize, b: usize| Finer::show(tokens, (a, b));
        if hi - lo <= 14 || trees.len() < 3 {
            return if hi - lo <= 14 {
                show(lo, hi)
            } else {
                format!("{} …", show(lo, trees[0].1))
            };
        }
        let head = trees.iter().take_while(|(a, _)| a - lo < 6).last().map_or(lo + 1, |(_, b)| *b);
        let tail = tail.filter(|at| hi - at <= 10).unwrap_or(trees[trees.len() - 1].0).max(head);
        if old {
            format!("{} … {}", show(lo, head), show(tail, hi))
        } else {
            format!("{} …", show(lo, head))
        }
    }

    /// An `add` of new leaves of a `use` tree next to a kept leaf: `add { C } after { B }`, or
    /// `before { B }` at the start of the group. The anchor makes the group of a tree with no
    /// braces (see `usegroup.rs`).
    fn use_leaves(&self, (os, ns): (&[At], &[At]), (left, right): (Option<&At>, Option<&At>)) -> Option<String> {
        let leaf = |(file, i): &At| self.pairs.new_els[file].list[*i].kind == semilla_syntax::rs::SyntaxKind::USE_TREE;
        if !os.is_empty() || ns.is_empty() || !ns.iter().all(leaf) {
            return None;
        }
        let keep = |(file, i): &At| {
            let el = &self.pairs.old_els[file].list[*i];
            Finer::show(&self.pairs.map.old[file].tokens, (el.lo, el.hi))
        };
        let (side, anchor) = left.map(|at| ("after", at)).or(right.map(|at| ("before", at)))?;
        Some(format!("add {{ {} }} {side} {{ {} }}\n", self.full(ns), keep(anchor)))
    }

    /// `in use { TREE }` for the leaves of a `use` item, else `in fn x` for the nearest named
    /// item around the old run.
    pub(crate) fn scope(&self) -> Option<String> {
        let (file, first) = self.coarse.old.first()?;
        let els = &self.pairs.old_els[file];
        let item = els.list[*first].parent.and_then(|i| els.list[i].node.clone());
        if let Some(tree) = item
            .and_then(<semilla_syntax::rs::ast::Use as semilla_syntax::rs::AstNode>::cast)
            .and_then(|item| item.use_tree())
        {
            let src = &self.pairs.map.old[file];
            let range = semilla_syntax::rs::AstNode::syntax(&tree).text_range();
            let (lo, hi) = src.tokens.range_of(range.start().into(), range.end().into());
            return Some(format!("in use {{ {} }}", Finer::show(&src.tokens, (lo, hi))));
        }
        let named = std::iter::successors(els.list[*first].parent, |i| els.list[*i].parent).find_map(|i| {
            let (kind, name) = els.list[i].label.split_once(' ')?;
            crate::intent::KINDS.contains(&kind).then(|| (kind.to_string(), name.to_string()))
        })?;
        Some(if named.0 == "impl" {
            format!("in impl {{ {} }}", named.1)
        } else {
            format!("in {} {}", named.0, named.1)
        })
    }

    /// The old line, the new line, and the new tokens of a pair of equal elements.
    fn keep(pairs: &Pairs, (ofile, o): &At, (nfile, n): &At) -> String {
        let (a, b) = (&pairs.old_els[ofile].list[*o], &pairs.new_els[nfile].list[*n]);
        let (ta, tb) = (&pairs.map.old[ofile].tokens, &pairs.map.new[nfile].tokens);
        let line = |tokens: &crate::lex::Tokens, lo: usize| tokens.line(tokens.toks[lo].start);
        // A column tells two equal elements of one line apart (a closure parameter and a loop
        // pattern of the same name); it shows only when a line holds the text more than once.
        let column = |tokens: &crate::lex::Tokens, (lo, hi): (usize, usize)| {
            let start = tokens.toks[lo].start;
            let line_start = tokens.text[..start].rfind('\n').map_or(0, |at| at + 1);
            let line_end = tokens.text[start..].find('\n').map_or(tokens.text.len(), |at| start + at);
            let text = &tokens.text[start..tokens.toks[hi - 1].end];
            (tokens.column(start) + 1, tokens.text[line_start..line_end].matches(text).count() > 1)
        };
        let ((old_column, old_twice), (new_column, new_twice)) = (column(ta, (a.lo, a.hi)), column(tb, (b.lo, b.hi)));
        let columns = if old_twice || new_twice {
            format!(" (old column {old_column}, new column {new_column})")
        } else {
            String::new()
        };
        format!(
            "old line {} = new line {}: `{}`{columns}",
            line(ta, a.lo),
            line(tb, b.lo),
            tb.short(b.lo, b.hi, 10)
        )
    }

    pub(crate) fn indent(text: &str) -> String {
        text.lines().fold(String::new(), |mut out, line| {
            let _ = writeln!(out, "        {line}");
            out
        })
    }
}
