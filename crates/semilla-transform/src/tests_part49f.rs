//! The tests of the marks of the changed tokens (one pair `«` `»`), of the folded head of a
//! statement, of the alignment of the changed tokens in a line by the tree, and of the small
//! rules of the print of the view.

use crate::tests_part49b::under;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

/// The view of an intent file that the check accepts, with the property of the view places.
fn checked(lib: &Lib, intent: &str) -> String {
    let (verdict, view) = lib.verdict(intent, ViewFold::default());
    let places = verdict.view_places().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    view
}

/// The changed tokens of a line print between one pair of marks: the sign of the line says the
/// side, so a bracket of the code next to a mark stays readable.
#[test]
fn the_changed_tokens_print_between_one_pair_of_marks() {
    let lib = Lib::of("pub fn first(v: &[u32]) -> u32 { v[0] }\n", "pub fn first(v: &[u32]) -> u32 { v[1] }\n");
    let view = checked(&lib, "rewrite { v[0] } => { v[1] }\n");
    let first = under(&view, 1);
    assert!(first.contains("-    1  pub fn first(v: &[u32]) -> u32 { v[«0»] }"), "{first}");
    assert!(first.contains("+    1  pub fn first(v: &[u32]) -> u32 { v[«1»] }"), "{first}");
}

/// A `«` or a `»` of the code prints two times, so that a single `«` or `»` is always a mark.
#[test]
fn a_mark_character_of_the_code_prints_two_times() {
    assert_eq!(
        crate::ReviewLine::marked("let s = \"«a»\"; f(1);", &[(19, 20)]),
        "let s = \"««a»»\"; f(«1»);"
    );
    let lib = Lib::of("fn f() {\n    g(\"«a»\", 1);\n}\n", "fn f() {\n    g(\"«a»\", 2);\n}\n");
    let view = checked(&lib, "rewrite { g(\"«a»\", 1) } => { g(\"«a»\", 2) }\n");
    assert!(under(&view, 1).contains("g(\"««a»»\", «2»);"), "{view}");
}

/// Two runs of changed tokens with only white space between them are one run.
#[test]
fn two_runs_with_only_white_space_between_them_are_one_run() {
    let lib = Lib::of("fn f() {\n    let a = g(x + y);\n}\n", "fn f() {\n    let a = g(p - q);\n}\n");
    let view = checked(&lib, "rewrite { g(x + y) } => { g(p - q) }\n");
    let first = under(&view, 1);
    assert!(first.contains("let a = g(«p - q»);"), "{first}");
    assert_eq!(first.matches('«').count(), 2, "{first}");
}

const OLD_LETS: &str = "fn a() {\n    start();\n    stop();\n}\n";

const NEW_LETS: &str = "fn a() {\n    start();\n    let alpha_value = compute_alpha(1);\n    let beta_value = compute_beta(2);\n    let gamma_value = compute_gamma(3);\n    let delta_value = compute_delta(4);\n    stop();\n}\n";

/// A folded head keeps each part of the statement that the code below does not show: its
/// kind, its anchor, and its scope; only its blocks of code are `{ … }`.
#[test]
fn a_folded_head_keeps_its_anchor_and_its_scope() {
    let lib = Lib::of(OLD_LETS, NEW_LETS);
    let intent = "in fn a {\n    add {\n        let alpha_value = compute_alpha(1);\n        let beta_value = compute_beta(2);\n        let gamma_value = compute_gamma(3);\n        let delta_value = compute_delta(4);\n    } after { start(); }\n}\n";
    let view = checked(&lib, intent);
    let first = under(&view, 1);
    assert!(first.contains("[1] add { … } after { start(); }\n"), "{first}");
    assert!(first.contains("… 5 more lines of the statement, as the code below shows"), "{first}");
}

/// With two statements on one line, each of the two blocks shows the list of the statements
/// that change a token of the line.
#[test]
fn each_block_of_a_line_with_two_statements_shows_the_list() {
    let lib = Lib::of(
        "fn one() {\n    let s = \"alpha beta gamma delta\";\n}\n",
        "fn one() {\n    let s = \"ALPHA beta gamma DELTA\";\n}\n",
    );
    let view = checked(&lib, "text \"alpha\" => \"ALPHA\"\ntext \"delta\" => \"DELTA\"\n");
    let (first, second) = (under(&view, 1), under(&view, 2));
    assert!(first.contains("-    2 [1][2]  let s = \"«alpha» beta gamma delta\";"), "{first}");
    assert!(second.contains("+    2 [1][2]  let s = \"ALPHA beta gamma «DELTA»\";"), "{second}");
}

/// A scope prints with one space inside each brace.
#[test]
fn a_scope_prints_with_one_space_inside_each_brace() {
    let lib = Lib::of(
        "struct Counts;\nimpl Counts {\n    fn text() -> u8 {\n        1\n    }\n}\n",
        "struct Counts;\nimpl Counts {\n    fn text() -> u8 {\n        2\n    }\n}\n",
    );
    let view = checked(&lib, "in fn text in impl {  Counts  } {\n    rewrite { 1 } => { 2 }\n}\n");
    assert!(view.contains("in fn text in impl { Counts }\n"), "{view}");
}

/// The contents line of a `text` statement keeps the spaces of its strings.
#[test]
fn the_contents_line_keeps_the_spaces_of_a_string() {
    let lib = Lib::of("fn f() {\n    g(\"a    b\");\n}\n", "fn f() {\n    g(\"a    c\");\n}\n");
    let view = checked(&lib, "text \"a    b\"   =>   \"a    c\"\n");
    assert!(view.contains("  [1] text \"a    b\" => \"a    c\"  (changed -1 +1)\n"), "{view}");
}

/// A whole added argument is one run of changed tokens with its separator: the alignment of
/// the two argument lists pairs their equal elements, not a closing bracket of a different node.
#[test]
fn a_whole_added_argument_is_one_run_with_its_separator() {
    let lib = Lib::of(
        "fn f() {\n    let p = g(sides, Free::default());\n}\n",
        "fn f() {\n    let p = g(sides, Free::default(), Vec::new());\n}\n",
    );
    let view = checked(
        &lib,
        "replace { g(sides, Free::default()) } => { g(sides, Free::default(), Vec::new()) }\n",
    );
    assert!(under(&view, 1).contains("let p = g(sides, Free::default()«, Vec::new()»);"), "{view}");
}

/// A node that a new node wraps is its pair in the new node: only the new tokens around it are
/// changed tokens.
#[test]
fn a_wrapped_node_pairs_with_its_place_in_the_new_node() {
    let lib = Lib::of(
        "fn f(c: bool) -> u8 {\n    if c {\n        1\n    } else {\n        2\n    }\n}\n",
        "fn f(c: bool) -> u8 {\n    if c {\n        1\n    } else if !c {\n        3\n    } else {\n        2\n    }\n}\n",
    );
    let view = checked(&lib, "replace { else { 2 } } => { else if !c { 3 } else { 2 } }\n");
    let first = under(&view, 1);
    assert!(first.contains("} else «if !c {»"), "{first}");
    assert!(first.contains("«} else» {"), "{first}");
    assert!(!first.contains("+    7"), "{first}");
}

/// The code line of a block at a number that an old line of the block also has.
fn code(side: crate::LineSide, file: &str, line: usize) -> crate::ReviewLine {
    crate::ReviewLine::Code {
        side,
        file: file.to_string(),
        line,
        text: format!("x{line}();"),
        marks: Vec::new(),
        changed: Vec::new(),
    }
}

/// An old line and a kept line of one block with the same number each say their side.
#[test]
fn an_old_line_and_a_kept_line_with_one_number_say_their_side() {
    let block = crate::ReviewBlock {
        indent: 0,
        place: None,
        lines: vec![
            code(crate::LineSide::Both, "src/lib.rs", 24),
            code(crate::LineSide::Old, "src/lib.rs", 25),
            code(crate::LineSide::Both, "src/lib.rs", 25),
        ],
    };
    assert_eq!(block.print(), "    24  x24();\n-old 25  x25();\n new 25  x25();\n");
}

/// A block with no place line whose lines are of a different file than the lines before it,
/// or before them in the order of the file, gets a place line with the kind of the place
/// before it.
#[test]
fn a_block_of_a_different_file_or_an_earlier_line_gets_a_place_line() {
    let old = crate::LineSide::Old;
    let block = |place: Option<crate::ReviewPlace>, lines: Vec<crate::ReviewLine>| crate::ReviewBlock { indent: 0, place, lines };
    let removed = crate::ReviewPlace::side("src/a.rs:10-11".to_string(), true);
    let mut stmt = crate::ReviewStatement {
        blocks: vec![
            block(Some(removed), vec![code(old, "src/a.rs", 10), code(old, "src/a.rs", 11)]),
            block(None, vec![code(old, "src/a.rs", 12)]),
            block(None, vec![code(old, "src/a.rs", 3)]),
            block(None, vec![code(old, "src/b.rs", 4), code(old, "src/b.rs", 6)]),
        ],
        ..crate::ReviewStatement::default()
    };
    stmt.own_places();
    let places: Vec<Option<String>> = stmt
        .blocks
        .iter()
        .map(|block| block.place.as_ref().map(crate::ReviewPlace::text))
        .collect();
    assert_eq!(
        places,
        vec![
            Some("- src/a.rs:10-11".to_string()),
            None,
            Some("- src/a.rs:3".to_string()),
            Some("- src/b.rs:4-6".to_string())
        ]
    );
}

/// The contents line of a statement stays one line: a line break inside a string of the
/// statement prints as `\n`.
#[test]
fn the_contents_line_of_a_string_with_a_line_break_is_one_line() {
    let lib = Lib::of("fn f() {\n    g(\"a\nb\");\n}\n", "fn f() {\n    g(\"a\nc\");\n}\n");
    let view = checked(&lib, "replace { \"a\nb\" } => { \"a\nc\" }\n");
    assert!(view.contains("  [1] replace { \"a\\nb\" } => { \"a\\nc\" }  (changed -1 +1)\n"), "{view}");
}
