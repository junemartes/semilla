//! The tests of the full map: each token of the two trees has one answer (a separator goes
//! with its list element), the written tokens of a statement come from its match, and a form
//! writes each `$` of the code so that the parser reads the code back.

use crate::tests_part43::Pair;

/// The map of an accepted file: the count of the tokens with no answer and the count of the
/// removed tokens.
fn none_and_removed(old: &str, new: &str, text: &str) -> (usize, usize) {
    let pair = Pair::of(old, new);
    let Some(map) = pair.map(text) else {
        panic!("no map: {}", pair.check(text).1);
    };
    (map.none, map.removed)
}

/// The `,` before a removed last element goes with that element: the `remove` removes it.
#[test]
fn a_comma_before_a_removed_last_element_is_removed_by_its_statement() {
    let text = "file \"src/lib.rs\" {\n    remove { b }\n}\n";
    let counts = none_and_removed("fn f() {\n    g(a, b);\n}\n", "fn f() {\n    g(a);\n}\n", text);
    assert_eq!(counts, (0, 2));
}

/// The `,` of a match arm whose value becomes a block goes with the statement that writes the
/// block: a `,` after a block arm does not count.
#[test]
fn the_comma_of_an_arm_that_becomes_a_block_is_removed_by_the_wrap() {
    let old = "fn f(x: u8) {\n    match x {\n        0 => a += 1,\n        _ => {}\n    }\n}\n";
    let new = "fn f(x: u8) {\n    match x {\n        0 => {\n            a += 1;\n        }\n        _ => {}\n    }\n}\n";
    let text = "file \"src/lib.rs\" {\n    in arm { 0 } { wrap { a += 1 } => { { …; } } }\n}\n";
    assert_eq!(none_and_removed(old, new, text), (0, 1));
}

/// A `,` that the new tree keeps as a trailing `,` is kept: the old `,` after `a: u8` is the
/// image of the new trailing `,`, and the `remove` removes only `b: u8,`.
#[test]
fn a_comma_that_becomes_a_trailing_comma_is_kept() {
    let text = "file \"src/lib.rs\" {\n    remove { b: u8 }\n}\n";
    let counts = none_and_removed("struct S {\n    a: u8,\n    b: u8,\n}\n", "struct S {\n    a: u8,\n}\n", text);
    assert_eq!(counts, (0, 3));
}

/// The holes of a `replace` come from its match: with two holes, the code that the text
/// writes is the code outside the ranges that the holes hold on each side, not a common run of
/// equal texts (`( ) ;` of `b();` is under the first hole, not written).
#[test]
fn the_written_tokens_of_a_statement_come_from_its_match() {
    let pair = Pair::of(
        "fn f() {\n    a1();\n    b();\n    c(1);\n}\n",
        "fn f() {\n    a2();\n    b();\n    c(2);\n}\n",
    );
    let text = "file \"src/lib.rs\" {\n    replace { a1(); … (1); } => { a2(); … (2); }\n}\n";
    let Some(map) = pair.map(text) else {
        panic!("no map: {}", pair.check(text).1);
    };
    // The 5 tokens `b ( ) ; c` are under the holes on the two sides: 6 old tokens and 5 under the holes are kept.
    assert_eq!((map.kept, map.context, map.middle), (11, 2, 4));
}

/// The code of each token kind that can hold a `$`: a string literal, a char literal (a text
/// like a lifetime), a macro input, and a doc comment.
const DOLLARS: [&str; 4] = ["s(\"$x\");", "c('$');", "m!($x $$y $..z);", "/// $x\n    fn g() {}"];

/// For each token kind that can hold a `$`, the converted form of a statement with a hole over
/// a change writes each `$` of its two sides so that the check accepts it: the `HOLE:` answer
/// of `refine` shows the form.
#[test]
fn each_converted_form_with_a_dollar_is_accepted() {
    let file = |body: &str| format!("fn f() {{\n    a();\n{body}}}\n");
    let intent = "file \"src/lib.rs\" {\n    replace { fn f() { … } } => { fn f() { … } }\n}\n";
    for (k, code) in DOLLARS.iter().enumerate() {
        let next = DOLLARS[(k + 1) % DOLLARS.len()];
        let pair = Pair::of(&file(&format!("    {code}\n")), &file(&format!("    {next}\n")));
        let (accepted, report) = pair.check_forms(intent);
        assert!(
            accepted != crate::tests::Case::switch("HOLE") && (accepted || report.contains("the form with the change written")),
            "{code}: {report}"
        );
    }
}
