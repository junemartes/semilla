//! The tests of the fast check and of the trials of the converter: the check names each hole
//! over a change and makes no trial of a form; a trial ignores an answer of a statement outside
//! its forms (see "A hole is context" in `README.md`).

use crate::coarse::Checker;
use crate::files::Files;
use crate::mapping::Mapping;

/// The files `src/lib.rs` of an old and a new text.
fn files(text: &str) -> Files {
    Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect())
}

/// The check of a file with a hole over a change runs one apply and converts no statement: the
/// answer names the hole and says how to get the form.
#[test]
fn the_check_of_a_hole_over_a_change_makes_no_trial() {
    let (old, new) = (files("fn f() {\n    g(1);\n}\n"), files("fn f() {\n    g(1, h(2));\n}\n"));
    let text = "replace { g(1) } => { g(1, …) }\n";
    let checked = Checker { old: &old, new: &new, text }.run();
    assert_eq!(checked.applies, 1, "{}", checked.text);
    assert!(checked.converted.is_empty(), "{}", checked.text);
    let on = crate::tests::Case::switch("HOLE");
    assert_eq!(checked.text.contains("`refine` or `convert` writes the form"), on, "{}", checked.text);
}

/// A removed and an added function in one place that are similar get a `SIMILAR:` answer; the
/// trial of the form of a different statement ignores that answer, so the form is accepted.
#[test]
fn a_trial_ignores_an_answer_of_a_statement_outside_its_forms() {
    let old = "fn a() {}\n\nfn g(x: u8) -> u8 {\n    x + 1\n}\n\nfn z() {}\n\nfn k() {\n    m(1);\n}\n";
    let new = "fn a() {}\n\nfn h(x: u8) -> u8 {\n    x + 2\n}\n\nfn z() {}\n\nfn k() {\n    m(1, 2);\n}\n";
    let (old, new) = (files(old), files(new));
    let text = "remove fn g\nadd fn h\nreplace { m(1) } => { m(1, …) }\n";
    let verdict = Mapping { old: &old, new: &new, text }.check_forms();
    let converted = verdict.converted();
    assert_eq!(converted.len(), 1, "{converted:?}");
    assert!(converted.iter().all(|one| one.rounds.is_some()), "{converted:?}");
}

/// At the bound of the time, the converter starts no trial: each form is "not tried".
#[test]
fn a_form_after_the_bound_of_the_time_is_not_tried() {
    let (old, new) = (files("fn f() {\n    g(1);\n}\n"), files("fn f() {\n    g(1, h(2));\n}\n"));
    let text = "replace { g(1) } => { g(1, …) }\n";
    let converted = Mapping { old: &old, new: &new, text }.check_forms_within(0).converted().to_vec();
    assert_eq!(converted.len(), 1, "{converted:?}");
    assert!(
        converted[0].rounds.is_none() && converted[0].why.starts_with("not tried"),
        "{converted:?}"
    );
    let converted = Mapping { old: &old, new: &new, text }.check_forms().converted().to_vec();
    assert!(converted[0].rounds.is_some(), "{converted:?}");
}
