//! The tests of the rule "a hole is context" with the two refusals on: the class of a hole
//! comes from the ranges of the match, the answer `HOLE:`, the answer `SIMILAR:` at one place,
//! and explicit context (see "A hole is context" in `README.md`).

use crate::HoleOverChange;
use crate::files::Files;
use crate::mapping::Mapping;

/// The holes over a change of a file `src/lib.rs` whose result equals the new tree.
fn over(old: &str, new: &str, text: &str) -> Vec<HoleOverChange> {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    verdict.holes_over_change()
}

/// The two `…` hold the same `1`: the written `1, ` is the change, and each hole is context.
#[test]
fn a_run_with_equal_code_next_to_written_equal_text_is_context() {
    let holes = over(
        "fn f() {\n    g(1);\n}\n",
        "fn f() {\n    g(1, 1);\n}\n",
        "replace { g(…) } => { g(1, …) }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// A named hole of OLD that NEW does not use holds code that goes: a hole over a change.
#[test]
fn a_named_hole_that_new_does_not_use_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    g(1, h(2));\n}\n",
        "fn f() {\n    g(1);\n}\n",
        "replace { g($x, $y) } => { g($x) }\n",
    );
    assert_eq!(holes.len(), 1, "{holes:?}");
    assert!(holes[0].old && holes[0].text == "h ( 2 )", "{holes:?}");
}

/// A run `…` of NEW with no run of OLD holds new code: a hole over a change.
#[test]
fn a_run_of_new_only_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    g(1);\n}\n",
        "fn f() {\n    g(1, h(2));\n}\n",
        "replace { g(1) } => { g(1, …) }\n",
    );
    assert_eq!(holes.len(), 1, "{holes:?}");
    assert!(!holes[0].old && holes[0].text == "h ( 2 )", "{holes:?}");
}

/// Written text that is equal on the two sides is explicit context: the statement says that
/// `a();` and `c();` stay, and the check accepts it.
#[test]
fn written_equal_text_is_explicit_context() {
    crate::tests::Case {
        old: "fn f() {\n    a();\n    b(1);\n    c();\n}\n",
        new: "fn f() {\n    a();\n    b(2);\n    c();\n}\n",
        intent: "replace { a(); b(1); c(); } => { a(); b(2); c(); }",
    }
    .equal();
}

/// A removed function and an added function in the same place that are more than 50 % similar
/// are one change in place: one `SIMILAR:` answer, on the added thing.
#[test]
fn a_similar_removed_and_added_thing_in_one_place_is_refused() {
    let old = "fn a() {}\n\nfn g(x: u8) -> u8 {\n    x + 1\n}\n\nfn z() {}\n";
    let new = "fn a() {}\n\nfn h(x: u8) -> u8 {\n    x + 2\n}\n\nfn z() {}\n";
    let (text, accepted) = crate::tests::Case {
        old,
        new,
        intent: "remove fn g\nadd fn h",
    }
    .check();
    let on = crate::tests::Case::switch("SIMILAR");
    assert!(accepted != on && (accepted || text.contains("result: SIMILAR:")), "{text}");
    assert_eq!(text.matches("SIMILAR: the added fn h").count(), usize::from(on), "{text}");
    assert!(
        !on || (text.contains("% similar to the removed fn g") && text.contains("in the same place")),
        "{text}"
    );
    crate::tests::Case {
        old,
        new,
        intent: "rename fn g => h\nreplace { x + 1 } => { x + 2 }",
    }
    .equal();
}

/// A similar function at a different place gets a warning: the check accepts the file.
#[test]
fn a_similar_item_at_a_different_place_is_a_warning() {
    let old = "fn a() {}\n\nfn g(x: u8) -> u8 {\n    x + 1\n}\n\nfn z() {}\n";
    let new = "fn a() {}\n\nfn z() {}\n\nfn h(x: u8) -> u8 {\n    x + 2\n}\n";
    let (text, accepted) = crate::tests::Case {
        old,
        new,
        intent: "remove fn g\nadd fn h",
    }
    .check();
    assert!(
        accepted && text.contains("warning: similar: the added fn h") == crate::tests::Case::switch("SIMILAR"),
        "{text}"
    );
}
