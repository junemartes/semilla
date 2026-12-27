//! The tests of the answers of the rule of the mixed holes: the elements that the answer names,
//! the `map:` line, the exact forms, and the old tokens of a statement.

use semilla_syntax::lang::Lang;

use crate::coarse::Checker;
use crate::files::Files;
use crate::stmttokens::StmtTokens;

/// One file `src/lib.rs` with a text.
fn files(text: &str) -> Files {
    Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect())
}

/// A close bracket that ends the code of the first line of a form is at the level of the
/// statement; the code inside it is one level deeper. A run of statements goes on one level
/// deeper than the statement, as before.
#[test]
fn the_closing_brackets_of_a_form_are_at_the_level_of_the_statement() {
    let nested =
        "replace { if z {\n        if c {\n            a();\n        }\n    } } => { if z {\n        if !c {\n            a();\n        }\n    } }";
    assert_eq!(
        Checker::layout(nested, Lang::Rust),
        "replace { if z {\n        if c {\n                a();\n        }\n} } => { if z {\n        if !c {\n                a();\n        }\n} }"
    );
    let run = "replace { a();\n    b(1); } => { a();\n    b(2); }";
    assert_eq!(
        Checker::layout(run, Lang::Rust),
        "replace { a();\n        b(1); } => { a();\n        b(2); }"
    );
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
