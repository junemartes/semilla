//! One round of `refine`: the forms that it proves, in the order of value (see "The bound of a
//! refine run" in `README.md`).
//!
//! - The finer forms of the check go first: the check proves them, with no trial.
//! - Else the better forms of the notes: the form that removes the most written tokens goes
//!   first. The forms with a named hole for code that stays go as one group before the forms
//!   of a group of statements. One trial can prove the forms of a group together.
//! - Else the forms of a move: each closes a warning, and each takes one check. They go in the
//!   order of the warnings.
//! - Each trial takes applies of the intent file from the one count of the run ([`Spend`]). No
//!   trial starts after the bound. A candidate with no trial counts as "not tried".

use std::cell::Cell;
use std::collections::BTreeSet;

use crate::coarse::Checker;
use crate::convert::{Form, NOT_COUNTED};
use crate::intent::{Entry, Parser};
use crate::mapping::{Mapping, Verdict};
use crate::moveforms::{MoveForm, WarningKey};
use crate::notes::{Note, Notes};
use crate::refine::Refine;
use crate::warnings::Warning;

/// The applies of the intent file of one `refine` run: the bound, the count that the trials
/// and the checks used, and the count of the candidates that the bound leaves with no trial.
pub(crate) struct Spend {
    pub(crate) bound: usize,
    pub(crate) used: Cell<usize>,
    skipped: Cell<usize>,
}

impl Spend {
    pub(crate) fn new(bound: usize) -> Spend {
        Spend {
            bound,
            used: Cell::new(0),
            skipped: Cell::new(0),
        }
    }

    /// True while a trial can start.
    pub(crate) fn open(&self) -> bool {
        self.used.get() < self.bound
    }

    /// The count of the applies that are left before the bound.
    pub(crate) fn left(&self) -> usize {
        self.bound.saturating_sub(self.used.get())
    }

    /// Adds the applies of a check.
    pub(crate) fn add(&self, applies: usize) {
        // A count at the largest value stays there: the run is then at its bound.
        self.used.set(self.used.get().saturating_add(applies));
    }

    /// Adds candidates that get no trial.
    pub(crate) fn skip(&self, count: usize) {
        self.skipped.set(self.skipped.get().saturating_add(count));
    }

    /// Adds the forms of `refused` that get no trial because of the bound.
    pub(crate) fn skip_refused(&self, refused: &[((usize, usize), String)]) {
        self.skip(refused.iter().filter(|(_, why)| why == NOT_COUNTED).count());
    }

    pub(crate) fn skipped(&self) -> usize {
        self.skipped.get()
    }
}

/// The kind of a form that `refine` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormKind {
    /// A finer form that the check proves: a converted form, the exact form of a mixed hole, or
    /// a finer form of a coarse statement.
    Finer,
    /// A form of a move that closes a warning of the similarity.
    Move,
    /// The better form of a quality note.
    Note,
}

/// The forms of one round: the text with them, one line for each form of a move and each note,
/// their kind, and their count.
pub(crate) struct RoundForms {
    pub(crate) text: Option<String>,
    pub(crate) lines: Vec<String>,
    pub(crate) kind: FormKind,
    pub(crate) count: usize,
}

impl Refine<'_> {
    /// True when an edit of `forms` and an edit of `others` change the same bytes of the file.
    fn overlap(forms: &[Form], others: &[Form]) -> bool {
        forms.iter().any(|((a, b), _)| others.iter().any(|((lo, hi), _)| a < hi && lo < b))
    }

    /// The count of the tokens that the forms take away from the file: the tokens of the bytes
    /// of each form less the tokens of its text.
    pub(crate) fn removed(&self, forms: &[Form]) -> usize {
        let all = crate::regions::Intent::of(self.text, self.lang);
        let count = |text: &str, at: usize| crate::regions::Intent::of(text, all.list_lang(at)).src.tokens.toks.len();
        let before: usize = forms.iter().map(|((lo, hi), _)| count(&self.text[*lo..*hi], *lo)).sum();
        let after: usize = forms.iter().map(|((lo, _), form)| count(form, *lo)).sum();
        // A form that writes more tokens than it takes away has the value 0.
        before.saturating_sub(after)
    }
}

impl Verdict<'_> {
    /// The intent text with each coarse statement that has a finer form that the check
    /// accepts replaced by that form, at its place, with each other byte kept, with the
    /// default count of the trials of `refine`. `None` when no statement has such a form.
    #[must_use]
    pub fn refined(&self) -> Option<String> {
        self.refined_within(crate::keptforms::NOTE_TRIALS)
    }

    /// The text of [`Verdict::refined`] with at most `trials` applies of the intent file. The
    /// result is a fixed function of the trees, the file, and `trials`.
    #[must_use]
    pub fn refined_within(&self, trials: usize) -> Option<String> {
        self.refine_round(&Spend::new(trials)).text
    }

    /// The forms of one round in the order of the module doc, with the applies from `spend`.
    pub(crate) fn refine_round(&self, spend: &Spend) -> RoundForms {
        let text = self.mapping.text;
        let round = |edits: Vec<Form>, (lines, kind, count): (Vec<String>, FormKind, usize)| RoundForms {
            text: (!edits.is_empty()).then(|| {
                Refine {
                    text,
                    lang: self.mapping.lang(),
                }
                .apply(&edits)
            }),
            lines,
            kind,
            count,
        };
        if !self.checked.refined.is_empty() {
            let count = self.checked.refined.len();
            return round(self.checked.refined.clone(), (Vec::new(), FormKind::Finer, count));
        }
        let notes = self.kept_notes(self.proved_notes(spend), spend);
        if !notes.is_empty() {
            let lines = notes.iter().map(Note::refine_line).collect();
            let count = notes.len();
            return round(notes.into_iter().flat_map(|note| note.forms).collect(), (lines, FormKind::Note, count));
        }
        let moves = self.proved_moves(spend);
        let lines = moves.iter().map(MoveForm::line).collect();
        let count = moves.len();
        round(moves.into_iter().flat_map(|found| found.forms).collect(), (lines, FormKind::Move, count))
    }

    /// The forms of a move of the open warnings that the check proves (see
    /// [`crate::moveforms`]), in the order of the warnings. A form whose edits overlap an
    /// earlier proved form, or whose warning an earlier form closes, gets no trial.
    fn proved_moves(&self, spend: &Spend) -> Vec<MoveForm> {
        let open: BTreeSet<WarningKey> = self.checked.warnings.iter().filter(|warning| warning.open()).map(Warning::key).collect();
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted && !open.is_empty()) else {
            return Vec::new();
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        let mut all = Vec::new();
        Entry::stmts(&self.checked.entries, &mut all);
        let wholes = self.checked.warnings.iter().any(|warning| warning.open() && !warning.run);
        let restated = if wholes {
            stmt_tokens.restated(&stmt_tokens.similar(&stmt_tokens.sides()))
        } else {
            Vec::new()
        };
        let candidates = stmt_tokens.move_forms(&self.checked.warnings, (&all, &restated, &stmt_tokens.sides()));
        candidates.into_iter().fold(Vec::new(), |mut proved, candidate| {
            let taken = proved.iter().any(|found: &MoveForm| Refine::overlap(&found.forms, &candidate.forms));
            let closed = proved.iter().any(|found| found.key == candidate.key);
            if taken || closed {
                return proved;
            }
            if !spend.open() {
                spend.skip(1);
                return proved;
            }
            let edits: Vec<Form> = proved.iter().chain([&candidate]).flat_map(|found| found.forms.iter().cloned()).collect();
            let text = Refine {
                text: self.mapping.text,
                lang: self.mapping.lang(),
            }
            .apply(&edits);
            if self.closes(&text, (&open, Some(&candidate.key)), spend) {
                proved.push(candidate);
            }
            proved
        })
    }

    /// The notes of `notes` with a form whose forms keep the file accepted by the check (a
    /// trial of a form runs with no warning, so a form can take away the warning that a
    /// confirmation `unlike` of a different statement names). When the check refuses the file
    /// with each form, the notes are taken one at a time, the note whose forms remove the most
    /// written tokens first: a note is kept when the check accepts the file with it and the
    /// kept notes before it. Two notes can edit one statement (one keeps its code in holes, one
    /// says its group with one `rewrite`): only the first of them is taken.
    fn kept_notes(&self, notes: Vec<Note>, spend: &Spend) -> Vec<Note> {
        let refine = Refine {
            text: self.mapping.text,
            lang: self.mapping.lang(),
        };
        let mut notes: Vec<Note> = notes.into_iter().filter(|note| !note.forms.is_empty()).collect();
        notes.sort_by_key(|note| std::cmp::Reverse(refine.removed(&note.forms)));
        let open: BTreeSet<WarningKey> = self.checked.warnings.iter().filter(|warning| warning.open()).map(Warning::key).collect();
        let text = |notes: &[&Note]| {
            let edits: Vec<Form> = notes.iter().flat_map(|note| note.forms.iter().cloned()).collect();
            refine.apply(&edits)
        };
        let taken = |kept: &[&Note], note: &Note| kept.iter().any(|other| Refine::overlap(&other.forms, &note.forms));
        let all = notes.iter().fold(Vec::new(), |mut all: Vec<&Note>, note| {
            if !taken(&all, note) {
                all.push(note);
            }
            all
        });
        if notes.is_empty() || (spend.open() && self.closes(&text(&all), (&open, None), spend)) {
            return all.into_iter().cloned().collect();
        }
        let kept = notes.iter().fold(Vec::new(), |mut kept: Vec<&Note>, note| {
            let with: Vec<&Note> = kept.iter().copied().chain([note]).collect();
            if taken(&kept, note) {
                return kept;
            }
            if !spend.open() {
                spend.skip(1);
            } else if self.closes(&text(&with), (&open, None), spend) {
                kept.push(note);
            }
            kept
        });
        kept.into_iter().cloned().collect()
    }

    /// True when the check accepts `text`, and each open warning of it is a warning of `open`
    /// other than `key`. The applies of the check go to `spend`. A text with a parse error gets
    /// no check: the check does not accept it.
    fn closes(&self, text: &str, (open, key): (&BTreeSet<WarningKey>, Option<&WarningKey>), spend: &Spend) -> bool {
        if !Entry::errors(&Parser::parse(text, self.mapping.lang())).is_empty() {
            return false;
        }
        let verdict = Mapping {
            old: self.mapping.old,
            new: self.mapping.new,
            text,
        }
        .check();
        spend.add(verdict.checked.applies);
        let still = |warning: &Warning| {
            let found = warning.key();
            Some(&found) != key && open.contains(&found)
        };
        verdict.checked.accepted && verdict.checked.warnings.iter().filter(|warning| warning.open()).all(still)
    }

    /// The notes of an accepted file with the better forms that the check accepts, with the
    /// applies from `spend`; none for a file that is not accepted.
    fn proved_notes(&self, spend: &Spend) -> Vec<Note> {
        let Some(pairs) = self.checked.pairs.as_ref().filter(|_| self.checked.accepted) else {
            return Vec::new();
        };
        let notes = Notes::of(pairs, (&self.checked.entries, self.mapping.text));
        // A trial reads only the files that the check reads: the check narrows the trees too.
        let (old, new) = self.mapping.narrowed();
        let checker = Checker {
            old: &old,
            new: &new,
            text: self.mapping.text,
        };
        let stmt_tokens = crate::stmttokens::StmtTokens {
            pairs,
            trees: (self.mapping.old, self.mapping.new),
            text: self.mapping.text,
        };
        checker.better_notes(&notes, &self.checked.kept, (&stmt_tokens, &self.checked.entries), spend)
    }

    /// The count of the answers that are not on a true statement: the false statements, the
    /// errors of the intent file, and the files that differ.
    pub(crate) fn faults(&self) -> usize {
        let head = |answer: &&String| answer.lines().next().unwrap_or_default().contains(": true at ");
        self.answers().iter().filter(|answer| !head(answer)).count()
    }
}
