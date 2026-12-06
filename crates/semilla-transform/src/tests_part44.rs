//! The tests of the rule of the mixed holes: a hole of a statement does not hold a list element
//! that stays together with a list element that changes, with the minimal pairs and the controls.

use crate::tests_part43::Pair;

/// A function whose `let b` changes its value, between two calls.
const OLD: &str = "fn f(a: u8) -> u8 {\n    a1();\n    let b = g(a, 2);\n    z();\n    b\n}\n";
const NEW: &str = "fn f(a: u8) -> u8 {\n    a2();\n    let b = g(a, 3);\n    z();\n    b\n}\n";

/// A body of three statements between two calls: the middle one changes.
const RUN_OLD: &str = "fn f() {\n    a1();\n    b();\n    c(1);\n    d();\n    z();\n}\n";
const RUN_NEW: &str = "fn f() {\n    a2();\n    b();\n    c(2);\n    d();\n    z();\n}\n";

/// The head of the answer of a hole that holds a list element that stays and one that changes:
/// it is a hole over a change.
const HEAD: &str = "HOLE: a hole of the statement holds code that changes";

/// True when the check accepts a file with a hole over a change.
const MIXED_ACCEPTED: bool = !crate::convert::REFUSE_HOLE_OVER_CHANGE;

/// The check of an intent text with one file `src/lib.rs`.
fn check(pair: &Pair, body: &str) -> (bool, String) {
    pair.check(&format!("file \"src/lib.rs\" {{\n    {body}\n}}\n"))
}

/// The check of a body that must be mixed: refused with the switch on (the coarse rule can
/// refuse it too), else a note.
fn assert_mixed(pair: &Pair, body: &str) -> String {
    let (accepted, report) = check(pair, body);
    assert!(accepted == MIXED_ACCEPTED && (accepted || report.contains(HEAD)), "{body}\n{report}");
    report
}

/// The check of a body that must be accepted with no mixed hole.
fn assert_not_mixed(pair: &Pair, body: &str) {
    let (accepted, report) = check(pair, body);
    assert!(accepted && !report.contains(HEAD), "{body}\n{report}");
}

/// The same body with an inner statement that states each change: not mixed.
#[test]
fn a_body_whose_changes_inner_statements_state_is_not_mixed() {
    let pair = Pair::of(RUN_OLD, RUN_NEW);
    assert_not_mixed(
        &pair,
        "replace { fn f() { $..b } } => { fn f() { $..b } } {\n        replace { a1 } => { a2 }\n        replace { 1 } => { 2 }\n    }",
    );
}

/// A function whose body keeps two statements and changes one, under a hole: mixed; the
/// written head does not change it.
#[test]
fn a_body_that_keeps_two_statements_and_changes_one_is_mixed() {
    let pair = Pair::of(
        "fn f() {\n    a();\n    b(1);\n    c();\n}\n",
        "fn f() {\n    a();\n    b(2);\n    c();\n}\n",
    );
    assert_mixed(&pair, "replace { fn f() { … } } => { fn f() { … } }");
}

/// A changed element that holds a kept list is mixed: the head of a function changes under the
/// hole and its body stays.
#[test]
fn a_changed_element_that_keeps_its_body_under_a_hole_is_mixed() {
    let pair = Pair::of(
        "mod m {\n    fn f() {\n        a();\n        b(1);\n    }\n}\n",
        "mod m {\n    fn g() {\n        a();\n        b(1);\n    }\n}\n",
    );
    assert_mixed(&pair, "replace { mod m { … } } => { mod m { … } }");
}

/// Carried code that changes with no inner statement gives a result that differs: a `wrap`,
/// a `move`, and a `rename` state each change of their carried code.
#[test]
fn carried_code_with_a_change_needs_an_inner_statement() {
    let pair = Pair::of(OLD, NEW);
    let carried = [
        "wrap { g(a, 2) } => { (…) }",
        "move { let b = g(a, 2); } to after { z(); }",
        "rename local b => c",
    ];
    for form in carried {
        let (accepted, report) = check(&pair, &format!("replace {{ a1 }} => {{ a2 }}\n    {form}"));
        assert!(!accepted && report.contains("DIFFERS"), "{form}\n{report}");
    }
}

/// The `map:` line: each token has one answer. A `replace` that writes `let b = g(a,` and `);`
/// again has them as context; the changed `2` and `3` are removed and added tokens. The tokens
/// of the two sides under a mixed hole are U.
#[test]
fn the_map_line_counts_each_token_once() {
    let pair = Pair::of(OLD, NEW);
    let text = "file \"src/lib.rs\" {\n    replace { a1 } => { a2 }\n    replace { let b = g(a, 2); } => { let b = g(a, 3); }\n}\n";
    let map = pair.map(text).unwrap_or_default();
    assert_eq!(
        (map.removed, map.added, map.context, map.middle, map.over),
        (2, 2, 9, 0, 0),
        "{}",
        map.line()
    );
    assert!(map.full() && map.line().ends_with("; the map is full"), "{}", map.line());
    let run = Pair::of(RUN_OLD, RUN_NEW);
    let mixed = run
        .map("file \"src/lib.rs\" {\n    replace { a1(); … z(); } => { a2(); … z(); }\n}\n")
        .unwrap_or_default();
    assert!(
        mixed.full() != crate::convert::REFUSE_HOLE_OVER_CHANGE && mixed.over == 2,
        "{}",
        mixed.line()
    );
}

/// Kept code between two changes of one statement is in the middle: `) ; x(1); b (` stays
/// between the changed first and last tokens.
#[test]
fn kept_code_between_two_changes_is_in_the_middle() {
    let pair = Pair::of(
        "fn f() {\n    a(1);\n    x(1);\n    b(1);\n}\n",
        "fn f() {\n    a(2);\n    x(1);\n    b(2);\n}\n",
    );
    let text = "file \"src/lib.rs\" {\n    replace { a(1); x(1); b(1); } => { a(2); x(1); b(2); }\n}\n";
    let map = pair.map(text).unwrap_or_default();
    assert_eq!((map.middle, map.context), (9, 4), "{}", map.line());
}

/// A changed run with two equal places takes the place where it is a whole element: the
/// added `b(1);` before the kept `b(1);`, not `(1); b` across the two statements.
#[test]
fn a_changed_run_takes_the_place_of_a_whole_element() {
    let pair = Pair::of("fn f() {\n    a();\n    b(1);\n}\n", "fn f() {\n    a();\n    b(1);\n    b(1);\n}\n");
    let text = "file \"src/lib.rs\" {\n    replace { a(); b(1); } => { a(); b(1); b(1); }\n}\n";
    let map = pair.map(text).unwrap_or_default();
    assert_eq!((map.added, map.middle, map.context), (5, 0, 9), "{}", map.line());
}
