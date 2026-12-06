//! The tests of the small and true forms: one pair for each difference of a site, a whole old
//! thing and a whole new thing with no pair as a `remove` and an `add`, and the code that a
//! different statement changes inside a site as a named hole (see "One pair for each
//! difference" in `README.md`).

use crate::files::Files;
use crate::mapping::Mapping;

/// The answers of the converter for an intent text on a file `src/lib.rs`, as the rounds, the
/// reason, and the form of each statement.
fn converted(old: &str, new: &str, text: &str) -> Vec<(Option<usize>, String, String)> {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check_forms();
    (verdict.converted().iter())
        .map(|converted| (converted.rounds, converted.why.clone(), converted.form.clone()))
        .collect()
}

/// A site with two separate differences gets one statement for each difference, not one pair
/// that holds the two differences and the code between them.
#[test]
fn a_site_with_two_differences_gets_two_pairs() {
    let answers = converted(
        "fn f() {\n    let b = g(first, a, last);\n}\n",
        "fn f() {\n    let b = g(other, a, final_one);\n}\n",
        "replace { let b = …; } => { let b = …; }\n",
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(
        (answers[0].0, answers[0].2.as_str()),
        (Some(0), "replace { first } => { other }\nreplace { last } => { final_one }"),
        "{answers:?}"
    );
}

/// A whole old statement and a whole new statement of a different kind are a `remove` and an
/// `add` next to an old neighbor, not the two sides of the block written in full.
#[test]
fn a_whole_old_thing_and_a_whole_new_thing_are_a_remove_and_an_add() {
    let answers = converted(
        "fn f() {\n    start();\n    let r = 1;\n    g(r);\n}\n",
        "fn f() {\n    start();\n    while go() {}\n    g(r);\n}\n",
        "replace { let r = …; } => { while go() {} }\n",
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(
        (answers[0].0, answers[0].2.as_str()),
        (Some(0), "remove { let r = 1; }\nadd { while go() {} } before { g(r); }"),
        "{answers:?}"
    );
}

/// Code that a different statement changes inside a site is a named hole of the form: the
/// different statement applies in the hole, so it keeps its effect.
#[test]
fn the_code_of_a_different_statement_is_a_hole_of_the_form() {
    let answers = converted(
        "fn f() {\n    let b = g(1, k(2));\n}\n",
        "fn f() {\n    let b = h(1, k(4), 5);\n}\n",
        "replace { let b = …(1, $k); } => { let b = h(1, $k, 5); }\nreplace { k(2) } => { k(4) }\n",
    );
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(answers[0].0.is_some(), "{answers:?}");
    assert!(answers[0].2.contains("$inner1"), "{answers:?}");
}
