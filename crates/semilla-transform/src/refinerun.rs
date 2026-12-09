//! One run of `refine` (see "The bound of a refine run" in `README.md`).
//!
//! - Each round checks the file and writes the forms of the round (see
//!   [`crate::refineround`]); the last round has no form.
//! - One bound over the run: the count of the applies of the intent file in all rounds, the
//!   checks of the rounds included. No round and no trial starts after the bound; a check that
//!   starts runs to its end. Two runs on one file write the same file.
//! - At the bound, the run writes the file with each form that it proved up to there. A run on
//!   that file tries the candidates that are left.

use std::time::Instant;

use crate::coarse::Forms;
use crate::convert::{Converted, NOT_COUNTED};
use crate::files::Files;
use crate::mapping::{Mapping, Verdict};
use crate::refineround::{FormKind, Spend};

/// The count of the rounds of `refine`: a form of a round can have a finer form in turn.
const REFINE_ROUNDS: usize = 8;

/// The two trees and the bounds of one run of `refine`.
pub struct RefineRun<'a> {
    pub old: &'a Files,
    pub new: &'a Files,
    /// The count of the applies of the intent file of the run.
    pub bound: usize,
    /// The time after which no trial of the converter starts (`convert --seconds N`); the run
    /// then also gives the answer of the converter for each statement of its first round.
    pub until: Option<Instant>,
}

/// The result of one run of `refine`.
pub struct Refined {
    /// The text to write; `None` when the file is not written.
    pub text: Option<String>,
    /// The lines of the rounds: the answers of the converter, one line for each written form of
    /// a move and each note, and the report with the reason when the file is not written.
    pub lines: Vec<String>,
    /// The answers of the check of the written file.
    pub answers: Vec<String>,
    /// The result line of the check of the last round.
    pub result: String,
    pub accepted: bool,
    pub rounds: usize,
    /// The count of the applies of the run, and its bound.
    pub used: usize,
    pub bound: usize,
    /// The count of the written forms of each kind: finer, move, note.
    pub written: [usize; 3],
    /// The count of the candidates that the bound leaves with no trial.
    pub not_tried: usize,
}

/// The state between two rounds.
struct State {
    text: String,
    rounds: usize,
    /// The count of the faults of the check of the round before.
    before: Option<usize>,
    lines: Vec<String>,
    written: [usize; 3],
}

/// The result of one round: the state of the next round, or the end of the run.
enum Next {
    Round(State),
    End(Refined),
}

impl RefineRun<'_> {
    /// The run on `text`.
    #[must_use]
    pub fn run(&self, text: String) -> Refined {
        let spend = Spend::new(self.bound);
        let mut state = State {
            text,
            rounds: 0,
            before: None,
            lines: Vec::new(),
            written: [0; 3],
        };
        loop {
            match self.round(state, &spend) {
                Next::Round(next) => state = next,
                Next::End(done) => return done,
            }
        }
    }

    /// One round: the check of the text, then its forms while the bound is not reached. A
    /// round that adds a false statement, an error, or a file that differs ends the run, and the
    /// file is then not written. With no form and a file that is not equal, the file is not
    /// written.
    fn round(&self, mut state: State, spend: &Spend) -> Next {
        let text = std::mem::take(&mut state.text);
        let mapping = Mapping {
            old: self.old,
            new: self.new,
            text: &text,
        };
        let verdict = if state.rounds == 0 {
            mapping.check_as(Forms::Refine(self.until, spend.left()))
        } else {
            mapping.check_rounds()
        };
        spend.add(verdict.checked.applies);
        if state.rounds == 0 {
            state.lines.extend(self.converted(verdict.converted(), spend));
        }
        let faults = verdict.faults();
        let worse = state.before.is_some_and(|count| faults > count);
        let forms = (spend.open() && state.rounds < REFINE_ROUNDS).then(|| verdict.refine_round(spend));
        if forms.is_none() && !spend.open() {
            spend.skip(verdict.checked.refined.len());
        }
        let forms = forms.filter(|forms| forms.text.is_some());
        if worse || (state.rounds == 0 && !verdict.equal() && forms.is_none()) {
            let why = if worse {
                format!("a finer form of round {} makes a statement false or a file differ", state.rounds)
            } else {
                "a statement is false, or the result is not the new tree, and no coarse statement has a form that the check accepts; `check` shows why".to_string()
            };
            state.lines.push(format!("{}refine: the file is not written: {why}", verdict.report()));
            return Next::End(RefineRun::end(None, (&verdict, state, spend)));
        }
        let Some(forms) = forms else {
            return Next::End(RefineRun::end(Some(text.clone()), (&verdict, state, spend)));
        };
        state.lines.extend(forms.lines);
        state.written[forms.kind.index()] += forms.count;
        Next::Round(State {
            text: forms.text.unwrap_or_default(),
            rounds: state.rounds + 1,
            before: Some(faults),
            ..state
        })
    }

    /// The lines of the answers of the converter of the first round, when the run has a time;
    /// each form that the bound leaves with no trial counts as not tried.
    fn converted(&self, converted: &[Converted], spend: &Spend) -> Vec<String> {
        spend.skip(converted.iter().filter(|answer| answer.why == NOT_COUNTED).count());
        let lines = converted.iter().map(Converted::line);
        lines.filter(|_| self.until.is_some()).collect()
    }

    /// The end of the run with the check of its last round.
    fn end(text: Option<String>, (verdict, state, spend): (&Verdict, State, &Spend)) -> Refined {
        Refined {
            text,
            lines: state.lines,
            answers: verdict.answers(),
            result: verdict.result_line().to_string(),
            accepted: verdict.accepted(),
            rounds: state.rounds,
            used: spend.used.get(),
            bound: spend.bound,
            written: state.written,
            not_tried: spend.skipped(),
        }
    }
}

impl Refined {
    /// The last line of `refine`: the applies used, the written forms by kind, and the
    /// candidates that the bound leaves with no trial.
    #[must_use]
    pub fn last_line(&self) -> String {
        let [finer, moves, notes] = self.written;
        let more = if self.used >= self.bound { "; run it again to continue" } else { "" };
        format!(
            "refine: {} of {} trials, {} forms written ({finer} finer, {moves} move, {notes} note), {} candidates not tried{more}",
            self.used,
            self.bound,
            finer + moves + notes,
            self.not_tried
        )
    }
}

impl FormKind {
    /// The place of the kind in [`Refined::written`].
    fn index(self) -> usize {
        match self {
            FormKind::Finer => 0,
            FormKind::Move => 1,
            FormKind::Note => 2,
        }
    }
}
