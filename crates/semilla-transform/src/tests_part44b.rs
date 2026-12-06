//! The tests of the answers of the rule of the mixed holes: the elements that the answer names,
//! the `map:` line, the exact forms, and the old tokens of a statement.

use crate::coarse::Checker;
use crate::files::Files;
use crate::stmttokens::StmtTokens;
use crate::tests_part43::Pair;

/// One file `src/lib.rs` with a text.
fn files(text: &str) -> Files {
    Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect())
}

/// An inner `if` that keeps `a();` and changes `b(1);`, under a hole of an outer `if`.
const INNER_OLD: &str = "fn f(c: bool, z: bool) {\n    g();\n    if z {\n        if c {\n            a();\n            b(1);\n        }\n    }\n}\n";
const INNER_NEW: &str = "fn f(c: bool, z: bool) {\n    g();\n    if z {\n        if !c {\n            a();\n            b(2);\n        }\n    }\n}\n";

/// The answer names the lines of the elements that stay, and it counts only the elements that
/// change at the deepest paired level: the changed `if` is a pair, not a changed element.
#[test]
fn the_mixed_answer_names_the_kept_elements_and_the_deepest_change() {
    let pair = Pair::of(INNER_OLD, INNER_NEW);
    let (_, report) = pair.check("file \"src/lib.rs\" {\n    replace { if z { … } } => { if z { … } }\n}\n");
    assert!(
        report.contains(
            "holds list elements that stay (old \"src/lib.rs\" line 5, new \"src/lib.rs\" line 5) and 2 list element(s) that change with no statement; it changes: expr_stmt (old line 6), expr_stmt (new line 6)"
        ),
        "{report}"
    );
}

/// The `map:` line is right only when the result equals the new tree: a coarse file gets it, a
/// file whose result differs does not. The guide says so.
#[test]
fn the_map_line_is_for_a_result_that_equals_the_new_tree() {
    let pair = Pair::of(INNER_OLD, INNER_NEW);
    let coarse = "file \"src/lib.rs\" {\n    in fn f { replace { if c { a(); b(1); } } => { if !c { a(); b(2); } } }\n}\n";
    let (accepted, _) = pair.check(coarse);
    assert!(!accepted && pair.map(coarse).is_some());
    assert!(pair.map("file \"src/lib.rs\" {\n    replace { b(1) } => { b(3) }\n}\n").is_none());
    assert!(crate::GUIDE.contains("`check` prints the `map:` line of a file whose result equals the new tree"));
}

/// The exact form of an `add` escapes each `$` of its new text, as the form of a `replace` does.
#[test]
fn the_form_of_an_add_escapes_a_dollar() {
    let (old, new) = (files("fn f() {\n    a();\n}\n"), files("fn f() {\n    a();\n    m!($x);\n}\n"));
    let text = "file \"src/lib.rs\" {\n    add { m!($$x); } after { a(); }\n}\n";
    let (checked, _) = Checker { old: &old, new: &new, text }.plain();
    let Some(pairs) = checked.pairs.as_ref() else {
        panic!("no pairs: {}", checked.text);
    };
    let stmt_tokens = StmtTokens {
        pairs,
        trees: (&old, &new),
        text,
    };
    let sides = stmt_tokens.sides();
    let mut stmts = Vec::new();
    crate::intent::Entry::stmts(&checked.entries, &mut stmts);
    let form = stmt_tokens.form(stmts[0], sides.made.get(&stmts[0].id).map_or(&[][..], Vec::as_slice));
    assert!(
        form.as_deref().is_some_and(|form| form.starts_with("add { m!($$x); } after {")),
        "{form:?}"
    );
}

/// A close bracket that ends the code of the first line of a form is at the level of the
/// statement; the code inside it is one level deeper. A run of statements goes on one level
/// deeper than the statement, as before.
#[test]
fn the_closing_brackets_of_a_form_are_at_the_level_of_the_statement() {
    let nested =
        "replace { if z {\n        if c {\n            a();\n        }\n    } } => { if z {\n        if !c {\n            a();\n        }\n    } }";
    assert_eq!(
        Checker::layout(nested),
        "replace { if z {\n        if c {\n                a();\n        }\n} } => { if z {\n        if !c {\n                a();\n        }\n} }"
    );
    let run = "replace { a();\n    b(1); } => { a();\n    b(2); }";
    assert_eq!(Checker::layout(run), "replace { a();\n        b(1); } => { a();\n        b(2); }");
}

/// A `,` after a removed token with no statement of its own is an old token of the statement
/// that removes the token before it, in the map and in the counts.
#[test]
fn a_removed_comma_is_an_old_token_of_its_statement() {
    let (old, new) = (files("fn f() {\n    g(a, b, c);\n}\n"), files("fn f() {\n    g(a, c);\n}\n"));
    let text = "file \"src/lib.rs\" {\n    remove { b }\n}\n";
    let (checked, _) = Checker { old: &old, new: &new, text }.plain();
    let Some(pairs) = checked.pairs.as_ref() else {
        panic!("no pairs: {}", checked.text);
    };
    let stmt_tokens = StmtTokens {
        pairs,
        trees: (&old, &new),
        text,
    };
    let sides = stmt_tokens.sides();
    let listed: usize = sides.removed.values().map(Vec::len).sum();
    assert_eq!((listed, sides.map_count(&[]).removed), (2, 2));
}
