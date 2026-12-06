//! The tests of the answers of the two refusals of the rule "a hole is context" as data: each
//! statement with a `HOLE:` or a `SIMILAR:` answer is one answer of the verdict, and the result
//! line counts the holes over a change and the similar pairs at one place.

use crate::files::Files;
use crate::mapping::Mapping;

/// The files `src/lib.rs` of an old and a new text.
fn files(text: &str) -> Files {
    Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect())
}

/// A hole over a change gives one answer with the statement and its `HOLE:` line, and the
/// result line counts the hole.
#[test]
fn a_hole_over_a_change_is_an_answer_and_the_result_line_counts_it() {
    let old = files("fn f(a: u8) -> u8 {\n    let b = g(a, 2);\n    b\n}\n");
    let new = files("fn f(a: u8) -> u8 {\n    let b = g(a, 3);\n    b\n}\n");
    let text = "replace { let b = …; } => { let b = …; }\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    let on = crate::tests::Case::switch("HOLE");
    let answers = verdict.answers();
    let found = answers
        .iter()
        .any(|answer| answer.starts_with("statement 1 (intent line 1) replace: true at ") && answer.contains("\n    HOLE: "));
    assert_eq!(found, on, "{answers:#?}");
    let counted = verdict.result_line().contains(", 2 holes over a change;");
    assert_eq!(counted, on, "{}", verdict.result_line());
    let fine = Mapping {
        old: &old,
        new: &new,
        text: "replace { 2 } => { 3 }\n",
    }
    .check();
    assert!(fine.accepted(), "{}", fine.report());
}

/// A removed and an added constant at one place that are similar (a new name and a new value) give one answer with the
/// statement of the added constant and its `SIMILAR:` line, and the result line counts the pair.
#[test]
fn a_similar_pair_at_one_place_is_an_answer_and_the_result_line_counts_it() {
    let old = files("pub fn f() -> u32 {\n    1\n}\n\npub const LIMIT: u32 = 10;\n\npub fn g() -> u32 {\n    2\n}\n");
    let new = files("pub fn f() -> u32 {\n    1\n}\n\npub const MAX: u32 = 20;\n\npub fn g() -> u32 {\n    2\n}\n");
    let text = "remove const LIMIT\nadd const MAX\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    let on = crate::tests::Case::switch("SIMILAR");
    let answers = verdict.answers();
    let found = answers
        .iter()
        .any(|answer| answer.starts_with("statement 2 (intent line 2) add: true at ") && answer.contains("\n    SIMILAR: "));
    assert_eq!(found, on, "{answers:#?}");
    let counted = verdict.result_line().contains(", 1 similar pair at one place;");
    assert_eq!(counted, on, "{}", verdict.result_line());
    let fine = Mapping {
        old: &old,
        new: &new,
        text: "replace { pub const LIMIT: u32 = 10; } => { pub const MAX: u32 = 20; }\n",
    }
    .check();
    assert!(fine.accepted(), "{}", fine.report());
}
