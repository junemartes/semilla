//! The tests of part 44: a hole of a statement does not hide a change (the rule of the mixed
//! holes), with its minimal pairs and its controls. The rule gives a note; the verdict does not
//! change until the real files follow it.

use crate::tests_part43::Pair;

/// A function whose `let b` changes its value, between two calls.
const OLD: &str = "fn f(a: u8) -> u8 {\n    a1();\n    let b = g(a, 2);\n    z();\n    b\n}\n";
const NEW: &str = "fn f(a: u8) -> u8 {\n    a2();\n    let b = g(a, 3);\n    z();\n    b\n}\n";

/// The check of an intent text with one file `src/lib.rs`.
fn check(pair: &Pair, body: &str) -> (bool, String) {
    pair.check(&format!("file \"src/lib.rs\" {{\n    {body}\n}}\n"))
}

/// A `let` that stays and changes its value, under two holes, is mixed: the change is in no
/// statement. The answer names the binding and the lines.
#[test]
fn a_hole_that_holds_a_changed_let_is_mixed() {
    let pair = Pair::of(OLD, NEW);
    let (accepted, report) = check(&pair, "replace { a1 } => { a2 }\n    replace { let b = …; } => { let b = …; }");
    assert!(accepted, "{report}");
    assert!(
        report.contains("note: mixed hole: a hole holds code that stays with a change inside"),
        "{report}"
    );
    assert!(
        report.contains("the same statement (binding `let b`): old \"src/lib.rs\" line 3, new \"src/lib.rs\" line 3"),
        "{report}"
    );
}

/// The exact forms of the same change are accepted: the old value under a hole is a whole
/// removed thing, and an inner scope states the change.
#[test]
fn the_exact_forms_of_a_changed_let_are_accepted() {
    let pair = Pair::of(OLD, NEW);
    for form in ["replace { let b = …; } => { let b = g(a, 3); }", "in let b { replace { 2 } => { 3 } }"] {
        let (accepted, report) = check(&pair, &format!("replace {{ a1 }} => {{ a2 }}\n    {form}"));
        assert!(accepted && !report.contains("mixed hole"), "{form}\n{report}");
    }
}

/// A run `…` between two written statements holds the changed `let`: a note (the written
/// `z();` makes the statement coarse too).
#[test]
fn a_run_that_holds_a_changed_let_is_mixed() {
    let pair = Pair::of(OLD, NEW);
    let (accepted, report) = check(&pair, "replace { a1(); … z(); } => { a2(); … z(); }");
    assert!(!accepted && report.contains("COARSE: it"), "{report}");
    assert!(report.contains("note: mixed hole") && report.contains("binding `let b`"), "{report}");
}

/// A whole removed statement and a whole new statement with no binding, head, or node in
/// common are not mixed; nor are a whole new and a whole removed statement.
#[test]
fn whole_code_under_a_hole_is_not_mixed() {
    let replaced = Pair::of("fn f() {\n    let b = g(1);\n}\n", "fn f() {\n    let c = k(3);\n}\n");
    let (accepted, report) = check(&replaced, "replace { let b = …; } => { let c = …; }");
    assert!(accepted && !report.contains("mixed hole"), "{report}");
    let added = Pair::of("fn f() {\n    let x = g(1);\n}\n", "fn f() {\n    let frame = k(3);\n}\n");
    let (accepted, report) = check(&added, "remove { let x = …; }\n    add { let frame = …; }");
    assert!(accepted && !report.contains("mixed hole"), "{report}");
}

/// A run `…` whose code is equal on the two sides holds no change: not mixed.
#[test]
fn a_run_with_equal_code_is_not_mixed() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4));\n}\n", "fn f(a: u8) {\n    h(a.min(4));\n}\n");
    let (accepted, report) = check(&pair, "replace { g(…) } => { h(…) }");
    assert!(accepted && !report.contains("mixed hole"), "{report}");
}

/// A kept node (a call with its arguments) under a run, with a change next to it: mixed,
/// and the answer prints the exact form that the check accepts; `refine` writes it.
#[test]
fn a_kept_node_under_a_run_is_mixed_with_its_exact_form() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4) + 2);\n}\n", "fn f(a: u8) {\n    h(a.min(4) + 3);\n}\n");
    let text = "file \"src/lib.rs\" {\n    replace { g(…) } => { h(…) }\n}\n";
    let (accepted, report) = pair.check(text);
    assert!(accepted && report.contains("note: mixed hole"), "{report}");
    assert!(
        report.contains("kept: `a.min(4)`: old \"src/lib.rs\" line 2, new \"src/lib.rs\" line 2"),
        "{report}"
    );
    let refined = pair.refined(text).unwrap_or_default();
    assert!(refined.contains("replace { g(a.min(4) + 2) } => { h(a.min(4) + 3) }"), "{refined}");
    let (accepted, report) = pair.check(&refined);
    assert!(accepted && !report.contains("mixed hole"), "{refined}\n{report}");
}

/// A named hole carries the kept node from the old side to the new side: not mixed.
#[test]
fn a_named_hole_that_carries_kept_code_is_not_mixed() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4) + 2);\n}\n", "fn f(a: u8) {\n    h(a.min(4) + 3);\n}\n");
    let (accepted, report) = check(&pair, "replace { g($x + 2) } => { h($x + 3) }");
    assert!(accepted && !report.contains("mixed hole"), "{report}");
}

/// The same head (the callee of a call statement) and the same binding with a new `mut`: the
/// name is the binding, so `let x` and `let mut x` are the same statement.
#[test]
fn the_same_head_and_a_binding_with_mut_are_the_same_statement() {
    let call = Pair::of("fn f() {\n    log(1, 2);\n}\n", "fn f() {\n    log(1, 3);\n}\n");
    let (accepted, report) = check(&call, "replace { log(…); } => { log(…); }");
    assert!(accepted && report.contains("head `call log`"), "{report}");
    let binding = Pair::of("fn f() {\n    let x = g(1);\n}\n", "fn f() {\n    let mut x = g(2);\n}\n");
    let (accepted, report) = check(&binding, "replace { let x = …; } => { let mut x = …; }");
    assert!(accepted && report.contains("binding `let x`"), "{report}");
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
