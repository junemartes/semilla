//! The tests of the lines of the view by one definition (see `viewgroups.rs` and
//! `viewbody.rs`) and of the two checks of the view (see `viewdiff.rs`).

use crate::tests_view37::Lib;
use crate::viewdiff::PlainDiff;
use crate::viewfold::ViewFold;

/// The view of an intent file that the check accepts; the view passes the two checks.
fn view(old: &str, new: &str, intent: &str) -> String {
    Lib::of(old, new).verdict(intent, ViewFold::default()).1
}

/// A statement that adds a token inside a line prints the old line and the new line, and the
/// marks are on the new token only.
#[test]
fn a_changed_line_prints_its_two_sides() {
    let text = view(
        "fn is_zero(n: u8) -> bool {\n    n == 0\n}\n",
        "pub(crate) fn is_zero(n: u8) -> bool {\n    n == 0\n}\n",
        "add { pub(crate) } before { fn is_zero }\n",
    );
    assert!(
        text.contains("    -    1  fn is_zero(n: u8) -> bool {\n    +    1  «pub(crate)» fn is_zero(n: u8) -> bool {\n"),
        "{text}"
    );
}

/// A line that two statements change prints one time, under the first, with the list of the
/// two; the second says where it prints.
#[test]
fn a_line_of_two_statements_prints_one_time_and_the_other_says_see() {
    let text = view(
        "fn f() -> u8 {\n    let v = g(1, 2);\n    v\n}\n",
        "fn f() -> u8 {\n    let v = h(1, 3);\n    v\n}\n",
        "replace { g(1, $b) } => { h(1, $b) }\nreplace { 2 } => { 3 }\n",
    );
    assert_eq!(text.matches("«h»(1, «3»);").count(), 1, "{text}");
    assert!(text.contains("see [1]: src/lib.rs:2"), "{text}");
}

/// A group whose tokens are all kept (only line breaks differ) prints in the part "layout
/// only" and under no statement.
#[test]
fn a_group_with_no_owner_is_layout_only() {
    let text = view(
        "fn f() -> u8 {\n    g(1,\n        2)\n}\n\nfn k() -> u8 {\n    1\n}\n",
        "fn f() -> u8 {\n    g(1, 2)\n}\n\nfn k() -> u8 {\n    2\n}\n",
        "in fn k {\n    replace { 1 } => { 2 }\n}\n",
    );
    assert!(text.contains("layout only\n"), "{text}");
    assert!(text.contains("src/lib.rs:2-3 -> 2, layout only"), "{text}");
}

/// The plain line diff keeps a longest common run of the lines: its count of changed lines is
/// the least count.
#[test]
fn the_plain_diff_changes_the_least_lines() {
    let cases: [(&[&str], &[&str], usize); 4] = [
        (&["a", "b", "c"], &["a", "c"], 1),
        (&["a", "b", "c", "d"], &["b", "x", "d", "a"], 4),
        (&[], &["a", "b"], 2),
        (&["}", "x", "}", "y"], &["}", "y", "}", "x", "}"], 3),
    ];
    for (old, new, changed) in cases {
        let mut diff = PlainDiff::new(old.to_vec(), new.to_vec());
        diff.run();
        assert_eq!(diff.changed(), changed, "{old:?} {new:?}");
    }
}
