//! The statements on files that are not Rust: the same statements, the same answers.
//!
//! A case is a list of files for each side and an intent text. The first line of a file is
//! `=== PATH`.

use semilla_syntax::lang::marks;

use crate::refinerun::RefineRun;
use crate::set::{Properties, RowCheck};
use crate::{Files, Mapping, Verdict, ViewFold};

/// The two trees and the intent text of a case.
pub(crate) struct Case {
    pub(crate) name: &'static str,
    pub(crate) old: &'static str,
    pub(crate) new: &'static str,
    pub(crate) intent: &'static str,
}

impl Case {
    fn files(text: &str) -> Files {
        let parts = text.split("=== ").filter(|part| !part.trim().is_empty());
        let named = parts.filter_map(|part| part.split_once('\n'));
        Files::from_texts(named.map(|(path, text)| (path.to_string(), text.to_string())).collect())
    }

    /// True when the check accepts an intent text for the files of two sides, and its report.
    fn check((old, new): (&str, &str), intent: &str) -> (bool, String) {
        let (old, new) = (Case::files(old), Case::files(new));
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: intent,
        }
        .check();
        (verdict.accepted(), verdict.report().to_string())
    }

    /// The report of the check, true when it accepts the file, and the review view.
    fn run(&self) -> (String, bool, String) {
        let (old, new) = (Case::files(self.old), Case::files(self.new));
        let verdict = Mapping {
            old: &old,
            new: &new,
            text: self.intent,
        }
        .check();
        let view = verdict.review().unwrap_or_default();
        (verdict.report().to_string(), verdict.accepted(), view)
    }

    /// Panics when the check does not accept a case, when a text of the case shows a mark of the
    /// layout, or when a property of a review does not hold (see `Properties`).
    fn accept(cases: &[Case]) {
        Case::all(cases, |case| {
            let (old, new) = (Case::files(case.old), Case::files(case.new));
            let verdict = Mapping {
                old: &old,
                new: &new,
                text: case.intent,
            }
            .check();
            let failure = if verdict.accepted() {
                Properties::of(&verdict).failure()
            } else {
                Some("accepted")
            };
            let shown = Case::texts(&verdict).into_iter().find(|text| marks::has_mark(text));
            failure
                .map(|name| format!("not {name}: {}\n{}", RowCheck::property_reason(name, &verdict), verdict.report()))
                .or_else(|| shown.map(|text| format!("a mark in {text:?}")))
        });
    }

    /// The texts of a verdict that a reader sees.
    fn texts(verdict: &Verdict) -> Vec<String> {
        let folds = [ViewFold::Removed, ViewFold::Carried, ViewFold::Large];
        let views = folds.into_iter().filter_map(|fold| verdict.review_with(fold));
        let parts = [
            verdict.pairs_text(),
            verdict.measure(),
            verdict.frame(),
            verdict.part_review().map(|part| part.0),
        ];
        let similar = [
            format!("{:?}", verdict.similar()),
            format!("{:?}", verdict.restated()),
            format!("{:?}", verdict.holes_over_change()),
        ];
        let lists = verdict.warnings().iter().map(|warning| format!("{warning:?}"));
        let texts = views.chain(parts.into_iter().flatten()).chain(similar).chain(lists);
        texts
            .chain([verdict.report().to_string(), verdict.notes_text()])
            .chain(verdict.answers())
            .collect()
    }

    /// Panics with each case that has a fault, also a case that panics.
    fn all(cases: &[Case], fault: impl Fn(&Case) -> Option<String>) {
        let bad = cases.iter().filter_map(|case| {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fault(case)));
            let fault = run.unwrap_or_else(|_| Some("PANIC".to_string()));
            fault.map(|fault| format!("#### {}: {fault}\n{}", case.name, case.intent))
        });
        let bad: Vec<String> = bad.collect();
        assert!(bad.is_empty(), "{} of {} cases fail\n{}", bad.len(), cases.len(), bad.join("\n"));
    }

    /// Wrong intent files for each case: the file with no statement, the statements against a new
    /// tree that did not change, and the statements with each name `a` and number `1` changed.
    /// The check refuses each one that is wrong for its case, and no answer shows a mark. A case
    /// that changes only the layout has the empty intent file.
    fn refuse(cases: &[Case]) {
        Case::all(cases, |case| {
            let (old, new) = (Case::files(case.old), Case::files(case.new));
            let wrong = case.intent.replace("a(", "qq(").replace('1', "9173");
            let edits = !case.intent.is_empty();
            let texts = [
                ("", &new, edits),
                (case.intent, &old, edits),
                (wrong.as_str(), &new, wrong != case.intent),
            ];
            texts.into_iter().find_map(|(text, new, refused)| {
                let verdict = Mapping { old: &old, new, text }.check();
                let shown = Case::texts(&verdict).into_iter().find(|text| marks::has_mark(text));
                shown
                    .map(|text| format!("a mark in {text:?}"))
                    .or_else(|| (refused && verdict.accepted()).then(|| format!("accepted {text:?}")))
            })
        });
    }

    /// `refine` of a coarse file for each case that changes files in place: the written file has
    /// no mark, and the check of it gives a result that equals the new tree.
    fn refine(cases: &[Case]) {
        Case::all(cases, |case| {
            let (old, new) = (Case::files(case.old), Case::files(case.new));
            let refined = RefineRun {
                old: &old,
                new: &new,
                bound: 40,
                until: None,
            }
            .run(case.intent.to_string());
            let text = refined.text?;
            let verdict = Mapping {
                old: &old,
                new: &new,
                text: &text,
            }
            .check();
            let lines = refined.lines.iter().chain(&refined.answers);
            let marked = lines.chain([&text, &refined.result]).any(|text| marks::has_mark(text));
            (marked || !verdict.accepted()).then(|| format!("refined to (mark: {marked})\n{text}\n{}", verdict.report()))
        });
    }
}

#[path = "tests_lang_c.rs"]
mod c;
#[path = "tests_lang_comments.rs"]
mod comments;
#[path = "tests_lang_forms.rs"]
mod forms;
#[path = "tests_lang_go.rs"]
mod go;
#[path = "tests_lang_guide.rs"]
mod guide;
#[path = "tests_lang_java.rs"]
mod java;
#[path = "tests_lang_js.rs"]
mod js;
#[path = "tests_lang_jsx.rs"]
mod jsx;
#[path = "tests_lang_matrix.rs"]
mod matrix;
#[path = "tests_lang_mixed.rs"]
mod mixed;
#[path = "tests_lang_named.rs"]
mod named;
#[path = "tests_lang_parts.rs"]
mod parts;
#[path = "tests_lang_python.rs"]
mod python;
