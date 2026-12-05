//! The tests of the separators of a list, of file moves that swap paths, and of the other
//! wrong answers of part 13.

use crate::tests::Case;

const ARMS: &str = "fn f(n: u8) -> u8 {\n    match n {\n        0..=5 => 1,\n        3 => 2,\n        _ => 3,\n    }\n}\n";
const ARMS_NEW: &str = "fn f(n: u8) -> u8 {\n    match n {\n        3 => 2,\n        0..=5 => 1,\n        _ => 3,\n    }\n}\n";

#[test]
fn a_moved_last_element_of_a_token_tree_takes_its_separator_with_it() {
    let (old, new) = ("#[derive(Clone, Debug)]\nstruct A;\n", "#[derive(Debug, Clone)]\nstruct A;\n");
    Case {
        old,
        new,
        intent: "move { Debug } to before { Clone }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "move { Clone } to after { Debug }",
    }
    .equal();
    // A removed last element leaves no `,` at the end of the token tree.
    Case {
        old,
        new: "#[derive(Clone)]\nstruct A;\n",
        intent: "remove { Debug }",
    }
    .equal();
    // A list with an end `,` keeps it when an element goes to its end.
    let (old, new) = ("fn f() {\n    m!(A, B, C,);\n}\n", "fn f() {\n    m!(B, C, A,);\n}\n");
    Case {
        old,
        new,
        intent: "move { A } to after { C }",
    }
    .equal();
    // Negative: the end `,` of the new tree is a token of the compare in a token tree.
    Case {
        old,
        new: "fn f() {\n    m!(B, C, A);\n}\n",
        intent: "move { A } to after { C }",
    }
    .not_equal("DIFFERS");
    // In a list where an end `,` does not count, a removed last element and an added one work.
    Case {
        old: "fn f(a: u8, b: u8) {}\n",
        new: "fn f(a: u8, c: u16) {}\n",
        intent: "remove { b: u8 }\nadd { c: u16 }",
    }
    .equal();
}

#[test]
fn a_moved_match_arm_keeps_one_separator_at_each_place() {
    Case {
        old: ARMS,
        new: ARMS_NEW,
        intent: "move { 3 => 2 } to before { 0..=5 => 1 }",
    }
    .equal();
    // The last arm with no `,` goes first, and the first arm goes after it.
    let old = "fn f(n: u8) -> u8 {\n    match n {\n        0 => 1,\n        _ => 3\n    }\n}\n";
    let new = "fn f(n: u8) -> u8 {\n    match n {\n        _ => 3,\n        0 => 1,\n    }\n}\n";
    Case {
        old,
        new,
        intent: "move { _ => 3 } to before { 0 => 1 }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "move { 0 => 1 } to after { _ => 3 }",
    }
    .equal();
    // An arm after an arm whose body is a block needs no `,` before it.
    let old = "fn f(n: u8) -> u8 {\n    match n {\n        0 => 1,\n        _ => {\n            3\n        }\n    }\n}\n";
    let new = "fn f(n: u8) -> u8 {\n    match n {\n        _ => {\n            3\n        }\n        0 => 1,\n    }\n}\n";
    Case {
        old,
        new,
        intent: "move { 0 => 1 } to after { _ => { 3 } }",
    }
    .equal();
}

const PUSH_OLD: &str = "fn first(v: &mut Vec<u32>, w: u32) {\n    v.push(w);\n    v.push(1);\n}\n";
const PUSH_NEW: &str = "fn first(v: &mut Vec<u32>, w: u32) {\n    v.push(w);\n    if w > 0 {\n        v.push(1);\n    }\n}\n";

#[test]
fn one_equal_statement_that_a_replace_puts_into_a_new_block_is_coarse() {
    Case {
        old: PUSH_OLD,
        new: PUSH_NEW,
        intent: "replace { v.push(1); } => { if w > 0 { v.push(1); } }",
    }
    .not_equal("wrap { v.push(1); } => { if w > 0 { … } }");
    Case {
        old: PUSH_OLD,
        new: PUSH_NEW,
        intent: "wrap { v.push(1); } => { if w > 0 { … } }",
    }
    .equal();
    // The tail of a block is such a node too.
    let (old, new) = (
        "fn g(w: u32) -> u32 {\n    let a = w;\n    a + 1\n}\n",
        "fn g(w: u32) -> u32 {\n    let a = w;\n    if w > 0 { a + 1 } else { 0 }\n}\n",
    );
    Case {
        old,
        new,
        intent: "replace { a + 1 } => { if w > 0 { a + 1 } else { 0 } }",
    }
    .not_equal("wrap { a + 1 } => { if w > 0 { … } else { 0 } }");
    Case {
        old,
        new,
        intent: "wrap { a + 1 } => { if w > 0 { … } else { 0 } }",
    }
    .equal();
    // Negative: a statement that changes inside the new block is no equal node.
    let changed = "fn first(v: &mut Vec<u32>, w: u32) {\n    v.push(w);\n    if w > 0 {\n        v.push(2);\n    }\n}\n";
    Case {
        old: PUSH_OLD,
        new: changed,
        intent: "replace { v.push(1); } => { if w > 0 { v.push(2); } }",
    }
    .equal();
}

#[test]
fn one_equal_statement_that_leaves_its_block_is_coarse() {
    Case {
        old: PUSH_NEW,
        new: PUSH_OLD,
        intent: "replace { if w > 0 { v.push(1); } } => { v.push(1); }",
    }
    .not_equal("replace { if w > 0 { $keep1 } } => { $keep1 }");
    Case {
        old: PUSH_NEW,
        new: PUSH_OLD,
        intent: "rewrite { if w > 0 { $s } } => { $s }",
    }
    .equal();
}
