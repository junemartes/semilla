//! The tests of the forms and the answers of part 12: a text in a string literal, a moved run
//! that a new node splits, and the forms that exist already (a merge of two conditions, an
//! expression that stays inside a new outer expression).

use crate::tests::Case;
use crate::tests_mapping::Trees;
use crate::{LineKind, PairKind};

const HELP_OLD: &str =
    "const HELP: &str = r#\"\nline one\nline two\nline three\n\"#;\n\n// line two of a comment\nfn f() -> &'static str {\n    \"alpha beta\"\n}\n";
const HELP_NEW: &str =
    "const HELP: &str = r#\"\nline one\nline 2\nline three\n\"#;\n\n// line 2 of a comment\nfn f() -> &'static str {\n    \"alpha beta\"\n}\n";

#[test]
fn a_text_states_a_change_inside_a_string_literal_and_the_pair_shows_the_changed_line() {
    let trees = Trees::of(HELP_OLD, HELP_NEW);
    // The text applies at each site in the scope: the string literal and the comment.
    let verdict = trees.mapping("text \"line two\" => \"line 2\"").check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let pairs = verdict.pairs().unwrap_or_default();
    let Some(constant) = pairs
        .iter()
        .find(|pair| pair.old.first().is_some_and(|place| place.label == "const HELP"))
    else {
        panic!("no pair of the constant: {pairs:?}");
    };
    assert_eq!(constant.kind, PairKind::Changed);
    let changed: Vec<(Option<usize>, Option<usize>)> = verdict
        .pair_lines(constant)
        .iter()
        .filter(|line| line.kind != LineKind::Kept)
        .map(|line| (line.old, line.new))
        .collect();
    assert_eq!(changed, vec![(Some(3), Some(3))]);
}

#[test]
fn a_text_in_a_string_literal_is_one_site_of_its_text_and_needs_the_text() {
    let old = "fn f() -> &'static str {\n    \"alpha beta\"\n}\n";
    let new = "fn f() -> &'static str {\n    \"alpha gamma\"\n}\n";
    Case {
        old,
        new,
        intent: "text \"beta\" => \"gamma\"",
    }
    .equal();
    // Negative: a text that no string literal and no comment holds.
    Case {
        old,
        new,
        intent: "text \"delta\" => \"gamma\"",
    }
    .not_equal("no comment, doc comment, or string literal in the scope holds the text");
    // Negative: the quotes are not the text of the literal.
    Case {
        old,
        new,
        intent: "text \"beta\\\"\" => \"gamma\\\"\"",
    }
    .not_equal("holds the text");
}

#[test]
fn a_moved_run_that_a_new_node_splits_names_the_split() {
    let old = "mod a {\n    fn x() {}\n    fn y() {}\n}\n\nmod b {\n    fn z() {}\n}\n";
    let new = "mod a {}\n\nmod b {\n    fn z() {}\n    fn x() {}\n    fn n() {}\n    fn y() {}\n}\n";
    Case {
        old,
        new,
        intent: "move { fn x() {} fn y() {} } to mod b\nadd fn n",
    }
    .not_equal("the run is split at new line 6 (`fn n() {}`): each part needs its own `move`");
    Case {
        old,
        new,
        intent: "move { fn x() {} } to mod b\nmove { fn y() {} } to mod b\nadd fn n",
    }
    .equal();
    // Negative: a run that the new tree keeps whole is no split.
    let whole = "mod a {}\n\nmod b {\n    fn z() {}\n    fn x() {}\n    fn y() {}\n}\n";
    Case {
        old,
        new: whole,
        intent: "move { fn x() {} fn y() {} } to mod b",
    }
    .equal();
}

#[test]
fn two_nested_conditions_that_merge_are_one_replace_with_holes() {
    let old = "fn f(joins: bool, e: Option<u8>) {\n    if joins {\n        if let Some(v) = e {\n            g(v);\n        }\n        return;\n    }\n    k();\n}\n";
    let new = "fn f(joins: bool, e: Option<u8>) {\n    if let (true, Some(v)) = (joins, e) {\n        g(v);\n        return;\n    }\n    k();\n}\n";
    let intent = "replace { if $j { if let $p = $e { $..b } $r } } => { if let (true, $p) = ($j, $e) { $..b $r } }";
    Case { old, new, intent }.equal();
    let trees = Trees::of(old, new);
    let pairs = trees.mapping(intent).check().pairs().unwrap_or_default();
    let kind = |label: &str| {
        pairs
            .iter()
            .find(|pair| pair.new.first().is_some_and(|place| place.label == label))
            .map(|pair| pair.kind)
    };
    // B goes one level up: moved by the statement of its hole; `return;` stays at its depth: kept.
    assert_eq!(
        (kind("stmt `g(v);`"), kind("stmt `return;`")),
        (Some(PairKind::Moved), Some(PairKind::Kept))
    );
    // Negative: `return;` written on the two sides with no hole is coarse.
    let written = "replace { if $j { if let $p = $e { $..b } return; } } => { if let (true, $p) = ($j, $e) { $..b return; } }";
    Case { old, new, intent: written }.not_equal("COARSE");
}

#[test]
fn an_expression_that_stays_inside_a_new_outer_expression_is_a_hole() {
    let old = "fn f(a: String, b: String, c: String) -> (String, String) {\n    let s = a + &b + &c;\n    s\n}\n";
    let new = "fn f(a: String, b: String, c: String) -> (String, String) {\n    let s = (a + &b, c);\n    s\n}\n";
    Case {
        old,
        new,
        intent: "replace { $x:expr + &c } => { ($x, c) }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "wrap { a + &b } => { (…, c) }\nreplace { + &c } => { }",
    }
    .equal();
    // Negative: a hole with no kind binds the first node, so the result differs.
    Case {
        old,
        new,
        intent: "replace { $x + &$c } => { ($x, $c) }",
    }
    .not_equal("DIFFERS");
}
