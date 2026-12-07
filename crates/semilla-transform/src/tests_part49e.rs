//! The tests of the changed tokens of a statement (the tokens that it removes or makes minus its
//! context), of the order of the lines of a block, and of the counts of a statement head.

use crate::tests_part49b::under;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

/// The view of an intent file that the check accepts, with the property of the view places.
fn checked(lib: &Lib, intent: &str) -> String {
    let (verdict, view) = lib.verdict(intent, ViewFold::default());
    let places = verdict.view_diff().unwrap_or_default();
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
