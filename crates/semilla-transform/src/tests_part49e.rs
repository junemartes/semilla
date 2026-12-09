//! The tests of the changed tokens of a statement (the tokens that it removes or makes minus its
//! context), of the order of the lines of a block, and of the counts of a statement head.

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

/// The tokens that a `rewrite` writes on its two sides with equal text are context: only the
/// changed literal has marks.
#[test]
fn a_rewrite_marks_only_the_token_that_changes() {
    let lib = Lib::of("type T = [(u8, bool); 6];\n", "type T = [(u8, bool); 7];\n");
    let view = checked(&lib, "rewrite { [$t; 6] } => { [$t; 7] }\n");
    let first = under(&view, 1);
    assert!(first.contains("type T = [(u8, bool); «6»];"), "{first}");
    assert!(first.contains("type T = [(u8, bool); «7»];"), "{first}");
}

const OLD_CHAIN: &str = "fn f(a: A, head: H) -> usize {\n    a.iter()\n        .chain(head)\n        .count()\n}\n";

const NEW_CHAIN: &str = "fn f(a: A, head: H) -> usize {\n    a.iter()\n        .chain(head)\n        .chain(folded)\n        .count()\n}\n";

/// A line that a `replace` writes again with equal text on its two sides is a context line:
/// it has no sign, and only the new line has a sign.
#[test]
fn a_line_that_a_statement_writes_again_with_equal_text_is_context() {
    let lib = Lib::of(OLD_CHAIN, NEW_CHAIN);
    let view = checked(&lib, "replace { .chain(head) } => { .chain(head).chain(folded) }\n");
    let first = under(&view, 1);
    assert!(!first.contains("-    3"), "{first}");
    assert!(!first.contains("+    3"), "{first}");
    assert!(
        first.contains("+    4  .chain(folded)") || first.contains("+    4      .chain(folded)"),
        "{first}"
    );
}

/// A line that a statement writes as a whole and that keeps a part shows the part that changes.
#[test]
fn a_line_that_a_statement_writes_whole_marks_its_changed_part() {
    let lib = Lib::of(
        "fn f() {\n    let p = (sides, Free::default());\n}\n",
        "fn f() {\n    let p = (sides, Free::default(), Vec::new());\n}\n",
    );
    let view = checked(&lib, "replace { (sides, Free::default()) } => { (sides, Free::default(), Vec::new()) }\n");
    let first = under(&view, 1);
    assert!(first.contains("let p = (sides, Free::default()«, Vec::new()»);"), "{first}");
    assert!(!first.contains("-    2"), "{first}");
}

const OLD_ATTR: &str = "macro_rules! table { ($($(#[$m:meta])* $n:ident = $v:expr,)*) => { $($(#[$m])* pub const $n: u32 = $v;)* } }\ntable!(\n    A = 1,\n    B = 2,\n);\n";

const NEW_ATTR: &str = "macro_rules! table { ($($(#[$m:meta])* $n:ident = $v:expr,)*) => { $($(#[$m])* pub const $n: u32 = $v;)* } }\ntable!(\n    A = 1,\n    #[cfg(windows)]\n    B = 2,\n);\n";

/// The case `x_macro_attr_line_add`: the kept `B = 2` is context of the `replace`, so only the
/// new attribute line has a sign, and the head count is the count of the signed lines.
#[test]
fn a_kept_element_in_a_macro_call_is_context_of_its_statement() {
    let lib = Lib::of(OLD_ATTR, NEW_ATTR);
    let view = checked(&lib, "replace { B = 2 } => { #[cfg(windows)] B = 2 }\n");
    let first = under(&view, 1);
    assert!(first.contains("+    4      #[cfg(windows)]"), "{first}");
    assert!(!first.contains("-    4") && !first.contains("+    5"), "{first}");
    assert!(view.contains("(changed -0 +1)"), "{view}");
}

const OLD_STRING: &str = "macro_rules! s { ($t:expr) => { pub const S: &str = $t; } }\ns!(\"a\n#[b]\n\");\n";

const NEW_STRING: &str = "macro_rules! s { ($t:expr) => { pub const S: &str = $t; } }\ns!(\"a\n#[c]\n\");\n";

/// The case `x_macro_string_line_starts_attr`: a string over three lines changes in its middle
/// line only; its first and its last line are equal on the two sides and are context.
#[test]
fn the_equal_first_line_of_a_changed_string_is_context() {
    let lib = Lib::of(OLD_STRING, NEW_STRING);
    let view = checked(&lib, "replace { \"a\n#[b]\n\" } => { \"a\n#[c]\n\" }\n");
    let first = under(&view, 1);
    assert!(first.contains("-    3  #[b]") && first.contains("+    3  #[c]"), "{first}");
    assert!(!first.contains("-    2") && !first.contains("+    2"), "{first}");
    assert!(!first.contains('«'), "{first}");
}

/// An old line with a sign prints at its place in the file: before the context line that a
/// line of it changes into, and the property of the order reads each block.
#[test]
fn an_old_line_prints_before_the_context_line_that_it_changes_into() {
    let lib = Lib::of("fn f(a: u8, b: u8, c: u8) {}\n", "fn f(a: u8, c: u8) {}\n");
    let view = checked(&lib, "remove { b: u8 }\n");
    assert!(
        view.contains("    -old 1  fn f(a: u8, «b: u8,» c: u8) {}\n     new 1  fn f(a: u8, c: u8) {}\n"),
        "{view}"
    );
    let line = |side, line| crate::ReviewLine::Code {
        side,
        file: "src/lib.rs".to_string(),
        line,
        text: String::new(),
        marks: Vec::new(),
        changed: Vec::new(),
    };
    let block = crate::ReviewBlock {
        indent: 0,
        place: None,
        lines: vec![
            line(crate::LineSide::Old, 26),
            line(crate::LineSide::Both, 25),
            line(crate::LineSide::Old, 25),
        ],
    };
    assert_eq!(crate::vieworder::LineOrder::disorder(&block), vec![(true, "src/lib.rs".to_string(), 25)]);
}

/// The counts of a head are the lines with a sign below it: an `add` of a visibility shows only
/// the new line, so its head says `changed -0 +1`.
#[test]
fn the_counts_of_a_head_are_its_lines_with_a_sign() {
    let lib = Lib::of(
        "fn is_zero(n: u8) -> bool {\n    n == 0\n}\n",
        "pub(crate) fn is_zero(n: u8) -> bool {\n    n == 0\n}\n",
    );
    let view = checked(&lib, "add { pub(crate) } before { fn is_zero }\n");
    assert!(view.contains("(changed -0 +1)"), "{view}");
    assert!(!under(&view, 1).contains("-    1"), "{view}");
}

#[test]
fn the_review_header_counts_only_visible_changes_to_a_moved_struct_literal() {
    let lib = Lib::of(
        "fn f(a: A, y: Y) -> Option<E> {
    Some(E {
        x: a,
        y,
    })
}",
        "fn f(a: A, y: Y) -> Option<E> {
    let e = E {
        x: a,
        y,
    };
    Some(e)
}",
    );
    let view = checked(&lib, "move { E { … } } => { e } to let e");
    assert!(
        view.lines().next().unwrap().contains("new 2, removed 0, changed -0 +1, moved 2"),
        "{view}"
    );
}

#[test]
fn the_review_header_counts_a_line_shared_by_two_statements_once() {
    let lib = Lib::of("fn f() { g(1, 2); }", "fn f() { g(3, 4); }");
    let view = checked(
        &lib,
        "replace { 1 } => { 3 }
replace { 2 } => { 4 }",
    );
    assert!(view.lines().next().unwrap().contains("changed -1 +1"), "{view}");
    assert_eq!(view.matches("(changed -1 +1)").count(), 2, "{view}");
}
