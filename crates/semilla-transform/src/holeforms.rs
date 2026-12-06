//! The answers of the rule of the mixed holes in the check, and their exact forms (see "The
//! mixed holes" in `README.md`).
//!
//! The exact form of a refused statement is the same command with the code of its one site
//! written out on each side (`exactform.rs`). The check accepts it when the file with the form
//! in place of the statement, after the rounds of `refine` (each kept part becomes a `$keep`
//! hole), is accepted. A group of forms whose file the check accepts is accepted whole; else
//! each half of the group is a group of its own, down to one form.

use std::cell::Cell;
use std::collections::BTreeMap;

use crate::coarse::{Checked, Checker, Finer};
use crate::exact::Census;
use crate::intent::Entry;
use crate::refine::Refine;

/// True when the check refuses a statement with a mixed hole; else the answer is a note and the
/// verdict does not change.
pub(crate) const REFUSE_MIXED: bool = false;

/// The count of the rounds of `refine` in the trial of an exact form.
const FORM_ROUNDS: usize = 8;

/// An exact form at the byte range of its statement in the intent text.
type Form = ((usize, usize), String);

/// The answers of the rule of the mixed holes: the answer of each refused statement, the
/// exact forms that the check accepts, and the count of the applies of their trials.
pub(crate) struct MixedAnswers {
    pub(crate) answers: BTreeMap<usize, String>,
    pub(crate) forms: Vec<Form>,
    pub(crate) trials: usize,
    /// The counts of the full map.
    pub(crate) map: Option<crate::MapCount>,
}

impl Checker<'_> {
    /// The answers of the rule of the mixed holes for a file whose result equals the new tree.
    /// With `forms`, the check tries the exact form of each refused statement.
    pub(crate) fn mixed_answers(&self, checked: &Checked, forms: bool) -> MixedAnswers {
        let mut out = MixedAnswers {
            answers: BTreeMap::new(),
            forms: Vec::new(),
            trials: 0,
            map: None,
        };
        let Some(pairs) = checked.pairs.as_ref() else {
            return out;
        };
        let census = Census {
            pairs,
            trees: (self.old, self.new),
            text: self.text,
        };
        let sides = census.sides();
        let locals = census.locals(&sides);
        out.map = Some(sides.map_count(&locals));
        let found = crate::holes::Mixed::of(locals);
        if found.is_empty() {
            return out;
        }
        let mut all = Vec::new();
        Entry::stmts(&checked.entries, &mut all);
        let spans: BTreeMap<usize, (usize, usize)> = all.iter().map(|stmt| (stmt.id, stmt.span)).collect();
        let made = &sides.made;
        let none = Vec::new();
        let written: Vec<Form> = all
            .iter()
            .filter(|stmt| forms && found.iter().any(|mixed| mixed.stmt == stmt.id))
            .filter_map(|stmt| Some((stmt.span, Checker::layout(&census.form(stmt, made.get(&stmt.id).unwrap_or(&none))?))))
            .collect();
        let trials = Cell::new(0);
        out.forms = self.accepted_forms(&written, &trials);
        for mixed in &found {
            let form = out.forms.iter().find(|(span, _)| Some(span) == spans.get(&mixed.stmt));
            let none = if forms {
                "\n      no exact form that the check accepts: write the change outside a hole (an inner statement for each change, or the new code written out)"
            } else {
                "\n      write the change outside a hole (an inner statement for each change, or the new code written out); `refine` tries the exact form"
            };
            let tail = form.map_or_else(
                || none.to_string(),
                |(_, form)| {
                    format!(
                        "\n      the exact form (the check accepts it in place of this statement; `refine` writes it, with a `$keep` hole for each part that stays):\n{}",
                        Finer::indent(form)
                    )
                },
            );
            out.answers.insert(mixed.stmt, mixed.reason() + tail.trim_end());
        }
        out.trials = trials.get();
        out
    }

    /// The forms of `forms` that the check accepts: the group when its file is accepted, else
    /// the accepted forms of each half.
    fn accepted_forms(&self, forms: &[Form], trials: &Cell<usize>) -> Vec<Form> {
        if forms.is_empty() || self.accepts(forms, trials) {
            return forms.to_vec();
        }
        let half = forms.len() / 2;
        if half == 0 {
            return Vec::new();
        }
        let (a, b) = forms.split_at(half);
        [self.accepted_forms(a, trials), self.accepted_forms(b, trials)].concat()
    }

    /// True when the check accepts the file with each form in place of its statement, after the
    /// rounds of `refine`.
    fn accepts(&self, forms: &[Form], trials: &Cell<usize>) -> bool {
        let mut text = Refine { text: self.text }.apply(forms);
        for _ in 0..FORM_ROUNDS {
            let checked = Checker {
                old: self.old,
                new: self.new,
                text: &text,
            }
            .run_with(false);
            trials.set(trials.get() + checked.applies);
            if checked.accepted {
                return true;
            }
            if checked.refined.is_empty() {
                return false;
            }
            text = Refine { text: &text }.apply(&checked.refined);
        }
        false
    }

    /// A form with the lines of its code in the layout of `refine`: the first line as it is,
    /// and each other line one level deeper than the statement, with one more level for each 4
    /// spaces that the line has more than the least indented line.
    fn layout(form: &str) -> String {
        let mut lines = form.lines();
        let first = lines.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = lines.collect();
        let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
        let least = rest
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| indent(line))
            .min()
            .unwrap_or_default();
        let shaped = rest.iter().map(|line| {
            let depth = 1 + indent(line).saturating_sub(least) / 4;
            format!("{}{}", " ".repeat(8 * depth), line.trim_start_matches(' '))
        });
        std::iter::once(first).chain(shaped).collect::<Vec<String>>().join("\n")
    }
}
