//! The tests of the full map: each token of the two trees has one answer (a separator goes
//! with its list element), the written tokens of a statement come from its match, and a form
//! writes each `$` of the code so that the parser reads the code back.

use crate::coarse::Checker;
use crate::files::Files;
use crate::pattern::Pattern;
use crate::stmttokens::StmtTokens;
use crate::tests_part43::Pair;

/// The code of each token kind that can hold a `$`: a string literal, a char literal (a text
/// like a lifetime), a macro input, and a doc comment.
const DOLLARS: [&str; 4] = ["s(\"$x\");", "c('$');", "m!($x $$y $..z);", "/// $x\n    fn g() {}"];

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

/// The exact form (`holeforms.rs`) of the first statement of an accepted file.
fn exact_form(old: &str, new: &str, text: &str) -> Option<String> {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let (checked, _) = Checker { old: &old, new: &new, text }.plain();
    let pairs = checked.pairs.as_ref()?;
    let stmt_tokens = StmtTokens {
        pairs,
        trees: (&old, &new),
        text,
    };
    let sides = stmt_tokens.sides();
    let mut stmts = Vec::new();
    crate::intent::Entry::stmts(&checked.entries, &mut stmts);
    stmt_tokens.form(stmts[0], sides.made.get(&stmts[0].id).map_or(&[][..], Vec::as_slice))
}

/// For each token kind that can hold a `$`, each form that the tool shows is accepted by the
/// check: the exact form of a `remove`, of a `replace` (its two sides), and of an `add`, and
/// the finer form of a coarse statement.
#[test]
fn each_form_with_a_dollar_is_accepted() {
    let file = |body: &str| format!("fn f() {{\n    a();\n{body}}}\n");
    let intent = |stmt: &str| format!("file \"src/lib.rs\" {{\n    {stmt}\n}}\n");
    for (k, code) in DOLLARS.iter().enumerate() {
        let (side, next) = (Pattern::side_text(code), DOLLARS[(k + 1) % DOLLARS.len()]);
        let (bare, with) = (file(""), file(&format!("    {code}\n")));
        let other = file(&format!("    {next}\n"));
        let cases = [
            (&with, &bare, format!("remove {{ {side} }}")),
            (&bare, &with, format!("add {{ {side} }} after {{ a(); }}")),
            (&with, &other, format!("replace {{ {side} }} => {{ {} }}", Pattern::side_text(next))),
        ];
        for (old, new, stmt) in cases {
            let pair = Pair::of(old, new);
            let (accepted, report) = pair.check(&intent(&stmt));
            assert!(accepted, "{stmt}: {report}");
            let Some(form) = exact_form(old, new, &intent(&stmt)) else {
                panic!("no form: {stmt}");
            };
            let (accepted, report) = pair.check(&intent(&form));
            assert!(accepted, "{code}: the form `{form}` is not accepted: {report}");
        }
        let coarse = intent(&format!("in fn f {{ replace {{ a(); }} => {{ a(); {side} }} }}"));
        let (_, report) = Pair::of(&bare, &with).check(&coarse);
        assert!(report.contains("a finer form (the check accepts it"), "{code}: {report}");
    }
}

/// Each form writer writes a `$` of a literal as it is and a `$` token as `$$`: the old side
/// and the new side of a `replace`, an `add`, and the finer form of a coarse statement.
#[test]
fn each_form_writer_escapes_by_token() {
    let file = |body: &str| format!("fn f() {{\n    a();\n{body}}}\n");
    let intent = |stmt: &str| format!("file \"src/lib.rs\" {{\n    {stmt}\n}}\n");
    let (bare, lit, chr) = (file(""), file("    s(\"$x\");\n"), file("    c('$');\n"));
    let replace = exact_form(&lit, &chr, &intent("replace { s(\"$x\"); } => { c('$'); }"));
    assert_eq!(replace.as_deref(), Some("replace { s(\"$x\"); } => { c('$'); }"));
    let add = exact_form(&bare, &lit, &intent("add { s(\"$x\"); } after { a(); }"));
    assert!(add.as_deref().is_some_and(|add| add.starts_with("add { s(\"$x\"); } after")), "{add:?}");
    let remove = exact_form(&lit, &bare, &intent("remove { s(\"$x\"); }"));
    assert_eq!(remove.as_deref(), Some("remove { s(\"$x\"); }"));
    let coarse = intent("in fn f { replace { a(); } => { a(); m!($$x $$$$y); } }");
    let (_, report) = Pair::of(&bare, &file("    m!($x $$y);\n")).check(&coarse);
    assert!(report.contains("add { m!($$x $$$$y); }"), "{report}");
}
