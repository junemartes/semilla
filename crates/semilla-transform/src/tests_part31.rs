//! The tests of part 31: a changed element that writes an equal child again, a part that
//! stays in a hole, and a list that gets one element where the names of its neighbors repeat.

use crate::tests::Case;

#[test]
fn a_statement_that_changes_a_child_and_adds_none_is_not_coarse() {
    let old = "pub fn f(a: u8) -> u8 {\n    let b = 1;\n    a + 1 + b\n}\n";
    let new = "pub fn f(a: u8) -> u8 {\n    let b = 7;\n    a + 2 + b\n}\n";
    Case {
        old,
        new,
        intent: "replace { a + 1 } => { a + 2 }\nreplace { let b = 1; } => { let b = 7; }\n",
    }
    .equal();
    // Control: two operands that change places are no part that the statement adds.
    let old = "pub fn s(i: &mut u8) -> bool {\n    *i < u8::MAX\n}\n";
    let new = "pub fn s(i: &mut u8) -> bool {\n    u8::MAX > *i\n}\n";
    Case {
        old,
        new,
        intent: "replace { *i < u8::MAX } => { u8::MAX > *i }\n",
    }
    .equal();
}
