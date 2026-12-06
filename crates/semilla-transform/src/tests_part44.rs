//! The tests of part 44: a hole of a statement does not hide a change (the rule of the mixed
//! holes, by the local diff of each site), with its minimal pairs and its controls.

use crate::tests_part43::Pair;

/// A function whose `let b` changes its value, between two calls.
const OLD: &str = "fn f(a: u8) -> u8 {\n    a1();\n    let b = g(a, 2);\n    z();\n    b\n}\n";
const NEW: &str = "fn f(a: u8) -> u8 {\n    a2();\n    let b = g(a, 3);\n    z();\n    b\n}\n";

/// The head of the answer of a mixed hole: a refusal, or a note when the switch of the rule is
/// off.
const HEAD: &str = if crate::holeforms::REFUSE_MIXED {
    "MIXED: the hole"
} else {
    "note: mixed hole: the hole"
};

/// True when the check accepts a file with a mixed hole.
const MIXED_ACCEPTED: bool = !crate::holeforms::REFUSE_MIXED;

/// The check of an intent text with one file `src/lib.rs`.
fn check(pair: &Pair, body: &str) -> (bool, String) {
    pair.check(&format!("file \"src/lib.rs\" {{\n    {body}\n}}\n"))
}

/// A `let` that stays and changes its value, under two holes, is mixed and refused: the kept run `g(a,`
/// has two words, and the change is in no statement. The lone `)` is removed and added. The
/// answer names the lines and the element that changes.
#[test]
fn a_hole_that_holds_a_changed_let_is_mixed() {
    let pair = Pair::of(OLD, NEW);
    let (accepted, report) = check(&pair, "replace { a1 } => { a2 }\n    replace { let b = …; } => { let b = …; }");
    let verdict = MIXED_ACCEPTED || report.contains("result: MIXED: 2 statements, 0 false, 1 mixed");
    assert!(accepted == MIXED_ACCEPTED && verdict, "{report}");
    assert!(
        report.contains(&(HEAD.to_string() + " of each of its sides holds code that stays (old \"src/lib.rs\" line 3, new \"src/lib.rs\" line 3) with 4 changed token(s) that no statement states; it changes: call_expr (old line 3), call_expr (new line 3)")),
        "{report}"
    );
}

/// The exact forms of the same change are accepted: the two values written out, and an inner
/// scope that states the change. An old value under a hole keeps `g` and `a` that the new side
/// writes again: mixed.
#[test]
fn the_exact_forms_of_a_changed_let_are_accepted() {
    let pair = Pair::of(OLD, NEW);
    let (accepted, report) = check(&pair, "replace { a1 } => { a2 }\n    replace { let b = …; } => { let b = g(a, 3); }");
    assert!(
        accepted == MIXED_ACCEPTED && report.contains(&(HEAD.to_string() + " of the statement holds code that stays (old")),
        "{report}"
    );
    for form in [
        "replace { let b = g(a, 2); } => { let b = g(a, 3); }",
        "in let b { replace { 2 } => { 3 } }",
    ] {
        let (accepted, report) = check(&pair, &format!("replace {{ a1 }} => {{ a2 }}\n    {form}"));
        assert!(accepted && !report.contains(HEAD), "{form}\n{report}");
    }
}

/// A run `…` between two written statements holds the changed `let`: mixed (the written `z();`
/// makes the statement coarse too).
#[test]
fn a_run_that_holds_a_changed_let_is_mixed() {
    let pair = Pair::of(OLD, NEW);
    let (accepted, report) = check(&pair, "replace { a1(); … z(); } => { a2(); … z(); }");
    assert!(!accepted && report.contains("COARSE: it"), "{report}");
    assert!(report.contains(HEAD) && report.contains("it changes: call_expr"), "{report}");
}

/// A whole old value and a whole new value that keep only marks (`(`, `)`) are not mixed; nor
/// are a whole new and a whole removed statement.
#[test]
fn whole_code_under_a_hole_is_not_mixed() {
    let replaced = Pair::of("fn f() {\n    let b = g(1);\n}\n", "fn f() {\n    let c = k(3);\n}\n");
    let (accepted, report) = check(&replaced, "replace { let b = …; } => { let c = …; }");
    assert!(accepted && !report.contains(HEAD), "{report}");
    let added = Pair::of("fn f() {\n    let x = g(1);\n}\n", "fn f() {\n    let frame = k(3);\n}\n");
    let (accepted, report) = check(&added, "remove { let x = …; }\n    add { let frame = …; }");
    assert!(accepted && !report.contains(HEAD), "{report}");
}

/// A run `…` whose code is equal on the two sides holds no change: not mixed.
#[test]
fn a_run_with_equal_code_is_not_mixed() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4));\n}\n", "fn f(a: u8) {\n    h(a.min(4));\n}\n");
    let (accepted, report) = check(&pair, "replace { g(…) } => { h(…) }");
    assert!(accepted && !report.contains(HEAD), "{report}");
}

/// A kept node (a call with its arguments) under a run, with a change next to it: mixed,
/// and the answer prints the exact form that the check accepts; `refine` writes it.
#[test]
fn a_kept_node_under_a_run_is_mixed_with_its_exact_form() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4) + 2);\n}\n", "fn f(a: u8) {\n    h(a.min(4) + 3);\n}\n");
    let text = "file \"src/lib.rs\" {\n    replace { g(…) } => { h(…) }\n}\n";
    let (accepted, report) = pair.check(text);
    assert!(accepted == MIXED_ACCEPTED && report.contains(HEAD), "{report}");
    assert!(
        report.contains("(old \"src/lib.rs\" line 2, new \"src/lib.rs\" line 2) with 2 changed token(s)"),
        "{report}"
    );
    let refined = pair.refined(text).unwrap_or_default();
    assert!(refined.contains("replace { g(a.min(4) + 2) } => { h(a.min(4) + 3) }"), "{refined}");
    let (accepted, report) = pair.check(&refined);
    assert!(accepted && !report.contains(HEAD), "{refined}\n{report}");
}

/// A named hole carries the kept node from the old side to the new side: not mixed.
#[test]
fn a_named_hole_that_carries_kept_code_is_not_mixed() {
    let pair = Pair::of("fn f(a: u8) {\n    g(a.min(4) + 2);\n}\n", "fn f(a: u8) {\n    h(a.min(4) + 3);\n}\n");
    let (accepted, report) = check(&pair, "replace { g($x + 2) } => { h($x + 3) }");
    assert!(accepted && !report.contains(HEAD), "{report}");
}

/// A call that keeps two arguments and a `let` that keeps its callee with an argument under a
/// hole: mixed. With one kept argument or a lone callee, the kept run has one word: not mixed.
#[test]
fn kept_arguments_and_a_kept_callee_under_a_hole_are_mixed() {
    let call = |old: &str, new: &str| {
        let pair = Pair::of(&format!("fn f() {{\n    {old}\n}}\n"), &format!("fn f() {{\n    {new}\n}}\n"));
        check(&pair, "replace { log(…); } => { log(…); }")
    };
    let binding = |old: &str, new: &str| {
        let pair = Pair::of(
            &format!("fn f() {{\n    let x = {old};\n}}\n"),
            &format!("fn f() {{\n    let mut x = {new};\n}}\n"),
        );
        check(&pair, "replace { let x = …; } => { let mut x = …; }")
    };
    for (mixed, (accepted, report)) in [
        (true, call("log(1, 4, 2);", "log(1, 4, 3);")),
        (false, call("log(1, 2);", "log(1, 3);")),
        (true, binding("g(a, 1)", "g(a, 2)")),
        (false, binding("g(1)", "g(2)")),
    ] {
        assert!(accepted == (MIXED_ACCEPTED || !mixed) && report.contains(HEAD) == mixed, "{report}");
    }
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

/// The `map:` line: each token has one answer. A `replace` that writes `let b = g(a,` again has
/// it as context; the changed `2` and `3` and the lone `);` are removed and added tokens.
#[test]
fn the_map_line_counts_each_token_once() {
    let pair = Pair::of(OLD, NEW);
    let text = "file \"src/lib.rs\" {\n    replace { a1 } => { a2 }\n    replace { let b = g(a, 2); } => { let b = g(a, 3); }\n}\n";
    let map = pair.map(text).unwrap_or_default();
    assert_eq!(
        (map.removed, map.added, map.context, map.middle, map.under),
        (4, 4, 7, 0, 0),
        "{}",
        map.line()
    );
    assert!(map.full() && map.line().ends_with("; the map is full"), "{}", map.line());
    let mixed = pair.map(&text.replace("let b = g(a, 2);", "let b = …;")).unwrap_or_default();
    assert!(!mixed.full() && mixed.under == 6, "{}", mixed.line());
}

/// Kept code between two changes of one statement is in the middle: `) ; x(1); b (` stays
/// between the changed first and last tokens; the one kept element is `x(1);`. The runs `a (`
/// and `) ;` hold fewer than two words: they are no context, but removed and added.
#[test]
fn kept_code_between_two_changes_is_in_the_middle() {
    let pair = Pair::of(
        "fn f() {\n    a(1);\n    x(1);\n    b(1);\n}\n",
        "fn f() {\n    a(2);\n    x(1);\n    b(2);\n}\n",
    );
    let text = "file \"src/lib.rs\" {\n    replace { a(1); x(1); b(1); } => { a(2); x(1); b(2); }\n}\n";
    let map = pair.map(text).unwrap_or_default();
    assert_eq!((map.middle, map.elements, map.context), (9, 1, 0), "{}", map.line());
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

/// A lone equal word is not kept code: `self .` before a changed method, `Ok (` before a
/// changed value, and two equal names far from each other under a hole are not mixed.
#[test]
fn a_lone_kept_word_is_not_mixed() {
    let cases = [
        (
            "struct S;\nimpl S {\n    fn f(&self) -> u8 {\n        let b = self.a();\n        b\n    }\n}\n",
            "struct S;\nimpl S {\n    fn f(&self) -> u8 {\n        let b = self.c();\n        b\n    }\n}\n",
        ),
        (
            "fn f(x: u8, y: u8) -> Result<u8, ()> {\n    let b = Ok(x);\n    b\n}\n",
            "fn f(x: u8, y: u8) -> Result<u8, ()> {\n    let b = Ok(y + 1);\n    b\n}\n",
        ),
        (
            "fn f(a: u8, c: u8) {\n    let b = g(a, 1 + 2, c);\n}\n",
            "fn f(a: u8, c: u8) {\n    let b = h(a, 3 * 4, c);\n}\n",
        ),
    ];
    for (old, new) in cases {
        let (accepted, report) = check(&Pair::of(old, new), "replace { let b = …; } => { let b = …; }");
        assert!(accepted && !report.contains(HEAD), "{new}\n{report}");
    }
}
