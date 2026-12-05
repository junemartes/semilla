//! The commands `exact` and `exact --form` of the binary (see "The exact rule" in `README.md`).

use std::path::Path;

use semilla_transform::{Files, Mapping};

/// The count of the rounds of `refine` on an exact form.
const FORM_ROUNDS: usize = 8;

/// The two trees and the text of an accepted intent file.
pub(crate) struct ExactRun<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) text: &'a str,
}

/// An intent text, and its size in lines and bytes.
struct Sized<'t>(&'t str);

impl Sized<'_> {
    fn show(&self) -> String {
        format!("{} lines, {} bytes", self.0.lines().count(), self.0.len())
    }
}

impl ExactRun<'_> {
    fn mapping<'t>(&'t self, text: &'t str) -> Mapping<'t> {
        Mapping {
            old: self.old,
            new: self.new,
            text,
        }
    }

    /// `exact`: the measure of each statement and the summary.
    pub(crate) fn census(&self) -> bool {
        let verdict = self.mapping(self.text).check();
        let exact = verdict.exact().filter(|_| ExactRun::measured(&verdict));
        print!(
            "{}",
            exact
                .as_ref()
                .map_or_else(|| verdict.report().to_string(), semilla_transform::Exact::text)
        );
        exact.is_some()
    }

    /// True when the measure reads the file: it is accepted (a note of the rule of the mixed
    /// holes does not change that).
    fn measured(verdict: &semilla_transform::Verdict) -> bool {
        verdict.accepted()
    }

    /// The text with each form in place of the bytes of its statement.
    fn with_forms(text: &str, forms: &[((usize, usize), &String)]) -> String {
        let mut forms = forms.to_vec();
        forms.sort_by_key(|((lo, _), _)| std::cmp::Reverse(*lo));
        forms.iter().fold(text.to_string(), |mut text, ((lo, hi), form)| {
            text.replace_range(*lo..*hi, form);
            text
        })
    }

    /// The text after the rounds of `refine`, and true when the check accepts it.
    fn refined(&self, text: String) -> (String, bool) {
        let mut text = text;
        for _ in 0..FORM_ROUNDS {
            let Some(next) = self.mapping(&text).check().refined() else {
                break;
            };
            text = next;
        }
        let accepted = self.mapping(&text).check().accepted();
        (text, accepted)
    }

    /// The spans of the forms that the check accepts: a group of forms whose file the check
    /// accepts (after `refine`) is accepted whole; else each half of the group is a group of
    /// its own, down to one form.
    fn accepted_forms(&self, forms: &[((usize, usize), &String)]) -> Vec<(usize, usize)> {
        if forms.is_empty() || self.refined(ExactRun::with_forms(self.text, forms)).1 {
            return forms.iter().map(|(span, _)| *span).collect();
        }
        let half = forms.len() / 2;
        if half == 0 {
            return Vec::new();
        }
        let (a, b) = forms.split_at(half);
        [self.accepted_forms(a), self.accepted_forms(b)].concat()
    }

    /// `exact --form`: each statement with a hidden token, its exact form, and whether the
    /// check accepts the file with that form (after `refine`); then the file with each accepted
    /// form, written to `out`, and its summary.
    pub(crate) fn forms(&self, out: &Path) -> Result<bool, String> {
        let verdict = self.mapping(self.text).check();
        let Some(exact) = verdict.exact().filter(|_| ExactRun::measured(&verdict)) else {
            print!("{}", verdict.report());
            return Ok(false);
        };
        let open: Vec<&semilla_transform::ExactStmt> = exact.stmts.iter().filter(|stmt| stmt.hidden(false) != (0, 0)).collect();
        let all: Vec<((usize, usize), &String)> = open.iter().filter_map(|stmt| Some((stmt.span, stmt.form.as_ref()?))).collect();
        let passed = self.accepted_forms(&all);
        let tried: Vec<(&semilla_transform::ExactStmt, bool)> = open
            .iter()
            .map(|stmt| (*stmt, stmt.form.is_some() && passed.contains(&stmt.span)))
            .collect();
        for (stmt, accepted) in &tried {
            let form = stmt.form.as_ref().map_or_else(
                || "no form: a proposal is to state the hidden code with inner statements".to_string(),
                |form| {
                    format!(
                        "{}form:\n    {}",
                        if *accepted { "" } else { "proposal (the check does not accept it), " },
                        form.replace('\n', "\n    ")
                    )
                },
            );
            println!(
                "statement {} (intent line {}) {} kind {}: {form}",
                stmt.id,
                stmt.line,
                stmt.kind,
                stmt.hidden_kind.name()
            );
        }
        let accepted: Vec<((usize, usize), &String)> = tried
            .iter()
            .filter(|(_, ok)| *ok)
            .filter_map(|(stmt, _)| Some((stmt.span, stmt.form.as_ref()?)))
            .collect();
        let (written, ok) = self.refined(ExactRun::with_forms(self.text, &accepted));
        std::fs::write(out, &written).map_err(|error| format!("{}: {error}", out.display()))?;
        println!(
            "exact form: statements with a hidden token {}; with a form {}; accepted {}; today {}; all forms written out {}; the file with the accepted forms {} (accepted: {})",
            open.len(),
            all.len(),
            accepted.len(),
            Sized(self.text).show(),
            Sized(&ExactRun::with_forms(self.text, &all)).show(),
            Sized(&written).show(),
            if ok { "yes" } else { "no" }
        );
        let after = self.mapping(&written).check();
        if let Some(exact) = after.exact() {
            print!("{}", exact.summary());
        }
        Ok(ok)
    }
}
