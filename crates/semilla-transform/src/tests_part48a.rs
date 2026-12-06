//! The tests of one measure of the similarity for each decision, of the measure on the
//! composition, and of the holes of an inner statement of a `copy` and of a `move` (see "The
//! warnings of the similarity" and "A hole is context" in `README.md`).

use crate::HoleOverChange;
use crate::files::Files;
use crate::mapping::Mapping;

/// The holes over a change of a file `src/lib.rs` whose result equals the new tree.
fn over(old: &str, new: &str, text: &str) -> Vec<HoleOverChange> {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    verdict.holes_over_change()
}

/// An inner `replace` of a `copy` whose runs `…` hold a comment that differs on the two sides:
/// a hole over a change.
#[test]
fn a_changed_comment_under_a_run_of_an_inner_statement_of_a_copy_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    a();\n    // One.\n    b(1);\n}\n",
        "fn f() {\n    a();\n    // One.\n    b(1);\n}\n\nfn g() {\n    a();\n    // Two.\n    b(2);\n}\n",
        "copy fn f to g { replace { a(); … b(1); } => { a(); … b(2); } }\n",
    );
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().all(|hole| hole.comments), "{holes:?}");
}

/// An inner `replace` of a `copy` whose doc lines under a run differ on the two sides: a hole
/// over a change.
#[test]
fn a_changed_doc_line_under_a_run_of_an_inner_statement_of_a_copy_is_a_hole_over_a_change() {
    let holes = over(
        "/// A\n/// X\n/// B\nfn f() {}\n",
        "/// A\n/// X\n/// B\nfn f() {}\n\n/// C\n/// Y\n/// D\nfn g() {}\n",
        "copy fn f to g { replace { /// A\n … /// B\n } => { /// C\n … /// D\n } }\n",
    );
    assert!(!holes.is_empty(), "{holes:?}");
}

/// An inner `replace` of a `copy` whose run `…` holds code that differs on the two sides: a
/// hole over a change.
#[test]
fn a_changed_token_under_a_run_of_an_inner_statement_of_a_copy_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    a(1);\n    b(1);\n}\n",
        "fn f() {\n    a(1);\n    b(1);\n}\n\nfn g() {\n    a(2);\n    b(2);\n}\n",
        "copy fn f to g { replace { a(…); b(1); } => { a(…); b(2); } }\n",
    );
    assert!(!holes.is_empty(), "{holes:?}");
}

/// An inner `replace` of a `copy` whose run `…` holds equal code: context.
#[test]
fn an_equal_run_of_an_inner_statement_of_a_copy_is_context() {
    let holes = over(
        "fn f() {\n    a(1);\n    b(1);\n}\n",
        "fn f() {\n    a(1);\n    b(1);\n}\n\nfn g() {\n    a(1);\n    b(2);\n}\n",
        "copy fn f to g { replace { a(…); b(1); } => { a(…); b(2); } }\n",
    );
    assert!(holes.is_empty(), "{holes:?}");
}

/// An inner `replace` of a `move` whose run `…` holds code that differs on the two sides: a
/// hole over a change.
#[test]
fn a_changed_token_under_a_run_of_an_inner_statement_of_a_move_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    a(1);\n    b(1);\n}\n\nfn z() {}\n",
        "fn z() {}\n\nfn f() {\n    a(2);\n    b(2);\n}\n",
        "move { fn f() … } to after { fn z() {} } { replace { a(…); b(1); } => { a(…); b(2); } }\n",
    );
    assert!(!holes.is_empty(), "{holes:?}");
}

/// An inner `replace` of a `move` whose run `…` holds a comment that differs: a hole over a
/// change.
#[test]
fn a_changed_comment_under_a_run_of_an_inner_statement_of_a_move_is_a_hole_over_a_change() {
    let holes = over(
        "fn f() {\n    a();\n    // One.\n    b(1);\n}\n\nfn z() {}\n",
        "fn z() {}\n\nfn f() {\n    a();\n    // Two.\n    b(2);\n}\n",
        "move { fn f() … } to after { fn z() {} } { replace { a(); … b(1); } => { a(); … b(2); } }\n",
    );
    assert!(!holes.is_empty(), "{holes:?}");
}

/// Two functions of one shape at one place with different names, types, and literals: their
/// names, literals, and operators differ, so the pair is not similar, also when their keywords
/// and brackets are equal.
#[test]
fn two_functions_of_one_shape_with_other_names_types_and_literals_at_one_place_are_accepted() {
    crate::tests::Case {
        old: "pub fn alpha(first: u8, second: u8) -> u8 {\n    first.min(second).max(1)\n}\n",
        new: "pub fn beta(left: i64, right: i64) -> i64 {\n    left.pow(right).abs(7)\n}\n",
        intent: "remove fn alpha\nadd fn beta",
    }
    .equal();
}

/// A constant with a new value at one place: its type and its `=` stay, so the pair is more
/// than 50 % similar.
#[test]
fn a_constant_with_a_new_value_at_one_place_is_refused() {
    crate::tests::Case {
        old: "pub const LIMIT: usize = 10;\n",
        new: "pub const LIMIT: usize = 20;\n",
        intent: "remove { pub const LIMIT: usize = 10; }\nadd { pub const LIMIT: usize = 20; }",
    }
    .refused("SIMILAR: the added const LIMIT");
}

/// A function with a new name and small edits at one place: its body stays nearly the same,
/// so the pair is more than 50 % similar.
#[test]
fn a_function_with_a_new_name_and_small_edits_at_one_place_is_refused() {
    crate::tests::Case {
        old: "pub fn alpha(x: u8) -> u8 {\n    let y = x + 1;\n    let z = y * 2;\n    z - 3\n}\n",
        new: "pub fn beta(x: u8) -> u8 {\n    let y = x + 1;\n    let z = y * 4;\n    z - 3\n}\n",
        intent: "remove fn alpha\nadd fn beta",
    }
    .refused("SIMILAR: the added fn beta");
}

/// A removed function whose body parts a `move` carries to a different file is no whole thing:
/// the measure compares only the parts that the `remove` takes away, and the moved tokens do
/// not count.
#[test]
fn a_removed_function_whose_parts_a_move_carries_is_compared_by_its_own_parts() {
    let files = |list: [(&str, &str); 2]| Files::from_texts(list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect());
    let old = files([
        (
            "src/lib.rs",
            "mod b;\nfn f(x: u8) -> u8 {\n    let total = compute(x, 1, 2, 3);\n    let other = combine(total, x);\n    other + 1\n}\n",
        ),
        ("src/b.rs", "fn z() {\n    start();\n}\n"),
    ]);
    let new = files([
        ("src/lib.rs", "mod b;\nfn g(x: u8) -> u8 {\n    other + 2\n}\n"),
        (
            "src/b.rs",
            "fn z() {\n    start();\n    let total = compute(x, 1, 2, 3);\n    let other = combine(total, x);\n}\n",
        ),
    ]);
    let text = "remove fn f\nadd fn g\nmove { let total = compute(x, 1, 2, 3); let other = combine(total, x); } to after { start(); } in file \"src/b.rs\" { }\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.equal(), "{}", verdict.report());
    let all = verdict.similar();
    assert!(all.iter().all(|thing| thing.label != "fn f"), "{all:?}");
    assert!(all.iter().filter(|thing| !thing.added).all(|thing| thing.tokens <= 3), "{all:?}");
}

/// The example of the rule: an inner `replace` of a `copy` with doc lines under a run `…` that
/// are equal on the two sides is context; with doc lines that differ, it is a hole over a
/// change.
#[test]
fn doc_lines_under_a_run_of_an_inner_statement_of_a_copy_follow_the_rule_of_the_holes() {
    let text = "copy fn f to g { replace { /// A\n … /// B\n } => { /// C\n … /// D\n } }\n";
    let equal = over(
        "/// A\n/// X\n/// B\nfn f() {}\n",
        "/// A\n/// X\n/// B\nfn f() {}\n\n/// C\n/// X\n/// D\nfn g() {}\n",
        text,
    );
    assert!(equal.is_empty(), "{equal:?}");
    let changed = over(
        "/// A\n/// X\n/// B\nfn f() {}\n",
        "/// A\n/// X\n/// B\nfn f() {}\n\n/// C\n/// Y\n/// D\nfn g() {}\n",
        text,
    );
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(changed.iter().all(|hole| hole.comments), "{changed:?}");
}

/// Each similar pair in one place gets one `SIMILAR:` answer, the result line counts each
/// answer one time, and `Verdict::answers` gives one answer for each statement with an answer:
/// two removed and two added functions in one gap (each added one with its own best removed
/// one), and a statement with a hole over a change.
#[test]
fn each_similar_pair_in_one_place_has_one_answer_and_one_count() {
    let old = "pub fn alpha(x: u8) -> u8 {\n    let y = x + 1;\n    let z = y * 2;\n    z - 3\n}\n\npub fn gamma(v: &str) -> usize {\n    let n = v.len() + 4;\n    n * 5 - 6\n}\n\nfn k() {\n    g(1);\n}\n";
    let new = "pub fn beta(x: u8) -> u8 {\n    let y = x + 1;\n    let z = y * 7;\n    z - 3\n}\n\npub fn delta(v: &str) -> usize {\n    let n = v.len() + 4;\n    n * 8 - 6\n}\n\nfn k() {\n    g(2);\n}\n";
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let text = "remove fn alpha\nremove fn gamma\nadd fn beta\nadd fn delta\nin fn k { replace { g(…); } => { g(…); } }\n";
    let verdict = Mapping { old: &old, new: &new, text }.check();
    let report = verdict.report();
    let on = crate::tests::Case::switch("SIMILAR");
    let lines = report.matches("\n    SIMILAR: ").count();
    assert_eq!(lines, if on { 2 } else { 0 }, "{report}");
    assert!(!on || report.contains(", 2 similar pairs at one place"), "{report}");
    let answers = verdict.answers();
    let similar = answers.iter().filter(|answer| answer.contains("\n    SIMILAR: ")).count();
    assert_eq!(similar, lines, "{answers:?}");
    assert!(answers.iter().all(|answer| answer.matches("SIMILAR: ").count() <= 1), "{answers:?}");
}
