//! The tests of the same code at a new place for each kind of statement.

use crate::tests_map::Tree;

/// The trees of a test target that a change removes and of one that it adds, with a module
/// file that stays.
fn targets(old: &str, new: &str, intent: &'static str) -> Tree {
    let common = "pub fn help() -> u8 {\n    1\n}\n";
    Tree {
        old: Box::leak(vec![("tests/common/mod.rs", common), ("tests/a.rs", &*Box::leak(old.into()))].into_boxed_slice()),
        new: Box::leak(vec![("tests/common/mod.rs", common), ("tests/b.rs", &*Box::leak(new.into()))].into_boxed_slice()),
        intent,
    }
}

const FILES: &str = "remove file \"tests/a.rs\"\nadd file \"tests/b.rs\"\n";

#[test]
fn a_module_declaration_in_a_new_file_is_a_note() {
    let (text, accepted) = targets("mod common;\n\nfn a() {}\n", "mod common;\n\nfn b() {}\n", FILES).measured();
    assert!(
        accepted && text.contains("possibly moved: old tests/a.rs:1 = new tests/b.rs:1: `mod common;`"),
        "{text}"
    );
    // Control: an `extern crate` and a macro call are no definitions either.
    let old = "extern crate core;\nm!(x);\n\nfn a() {}\n";
    let new = "extern crate core;\nm!(x);\n\nfn b() {}\n";
    targets(old, new, FILES).equal();
    // Control: a definition has an identity at each size.
    targets("struct Unit;\n\nfn a() {}\n", "struct Unit;\n\nfn b() {}\n", FILES).not_equal("COARSE");
}

#[test]
fn an_equal_function_in_a_new_file_is_the_same_item_at_a_new_place() {
    let f = "fn f(a: u8, b: u8) -> u8 {\n    a.wrapping_add(b)\n}\n";
    let old = format!("mod common;\n\n{f}\nfn a() {{}}\n");
    let new = format!("mod common;\n\n{f}\nfn b() {{}}\n");
    targets(&old, &new, FILES).not_equal("COARSE");
    // Control: the move of the file says it.
    let intent = "file \"tests/a.rs\" => \"tests/b.rs\" {\n    rename fn a => b\n}\n";
    targets(&old, &new, intent).equal();
}

const STMT: &str = "let n = text.lines().count() + 1;";

/// A removed file and an added file that hold the statement `STMT`, with a third file.
fn three(third: (&str, &str), intent: &'static str) -> Tree {
    let a = format!("pub fn a(text: &str) -> usize {{\n    {STMT}\n    n * 2\n}}\n");
    let b = format!("pub fn b(text: &str) -> usize {{\n    {STMT}\n    n * 3\n}}\n");
    let (old_c, new_c) = (third.0.to_string(), third.1.to_string());
    Tree {
        old: Box::leak(vec![("src/a.rs", &*Box::leak(a.into())), ("src/c.rs", &*Box::leak(old_c.into()))].into_boxed_slice()),
        new: Box::leak(vec![("src/b.rs", &*Box::leak(b.into())), ("src/c.rs", &*Box::leak(new_c.into()))].into_boxed_slice()),
        intent,
    }
}

#[test]
fn an_equal_statement_under_two_statements_is_a_note_in_each_change() {
    let c = "pub fn c(text: &str) -> usize {\n    text.len()\n}\n";
    let with: &'static str = Box::leak(format!("pub fn c(text: &str) -> usize {{\n    {STMT}\n    n\n}}\n").into_boxed_str());
    let files = "remove file \"src/a.rs\"\nadd file \"src/b.rs\"\n";
    let note = "possibly moved: old src/a.rs:2 = new src/b.rs:2: `let n = text.lines";
    for (third, intent) in [
        ((c, c), files),
        (
            (c, with),
            "remove file \"src/a.rs\"\nadd file \"src/b.rs\"\nfile \"src/c.rs\" { replace { { text.len() } } => { { let n = text.lines().count() + 1; n } } }\n",
        ),
        ((with, with), files),
    ] {
        let (text, accepted) = three(third, intent).measured();
        assert!(accepted && text.contains(note), "{text}");
    }
    // Control: one statement that removes and writes the statement again is coarse.
    let old = format!("pub fn a(text: &str) -> usize {{\n    {STMT}\n    n * 2\n}}\n");
    let new = format!("pub fn a(text: &str) -> usize {{\n    if text.is_empty() {{\n        {STMT}\n        return n;\n    }}\n    2\n}}\n");
    let intent = "replace { let n = text.lines().count() + 1; n * 2 } => { if text.is_empty() { let n = text.lines().count() + 1; return n; } 2 }";
    tree(&old, &new, intent).not_equal("COARSE");
}

/// One file in each tree, with an intent file.
fn tree(old: &str, new: &str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(vec![("src/lib.rs", &*Box::leak(old.into()))].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", &*Box::leak(new.into()))].into_boxed_slice()),
        intent,
    }
}

const RANGE: &str = "pub fn f(a: u8, b: u8) -> S {\n    let n = 1;\n    S { n, ..Scope::of_range(a, b) }\n}\n";

#[test]
fn an_expression_that_moves_into_a_new_local_is_a_move() {
    let new = "pub fn f(a: u8, b: u8) -> S {\n    let n = 1;\n    let scope = Scope::of_range(a, b);\n    S { n, ..scope }\n}\n";
    let moved = tree(RANGE, new, "move { Scope::of_range(a, b) } => { scope } to let scope");
    moved.equal();
    assert!(moved.pairs().contains("moved"), "{}", moved.pairs());
    // An inner statement changes the moved expression.
    let new = new.replace("of_range(a, b)", "of_range(b, a)");
    tree(
        RANGE,
        &new,
        "move { Scope::of_range(a, b) } => { scope } to let scope { replace { (a, b) } => { (b, a) } }",
    )
    .equal();
    // Control: a `mut` local.
    let new = "pub fn f(a: u8, b: u8) -> S {\n    let n = 1;\n    let mut scope = Scope::of_range(a, b);\n    S { n, ..scope }\n}\n";
    tree(RANGE, new, "move { Scope::of_range(a, b) } => { scope } to let mut scope").equal();
}

#[test]
fn an_expression_with_two_sites_moves_into_one_local() {
    let old = "pub fn f(a: u8) -> u8 {\n    let v = 1;\n    g(v, h(a), h(a))\n}\n";
    let new = "pub fn f(a: u8) -> u8 {\n    let v = 1;\n    let x = h(a);\n    g(v, x, x)\n}\n";
    tree(old, new, "move { h(a) } => { x } to let x").equal();
    // Control: the name of the new local exists already in the scope.
    let new = "pub fn f(a: u8) -> u8 {\n    let v = 1;\n    let v = h(a);\n    g(v, v, v)\n}\n";
    tree(old, new, "move { h(a) } => { v } to let v").equal();
}

#[test]
fn an_expression_with_a_side_effect_moves_before_a_different_call() {
    let old = "pub fn f() -> u8 {\n    log();\n    g(next())\n}\n";
    let new = "pub fn f() -> u8 {\n    let x = next();\n    log();\n    g(x)\n}\n";
    tree(old, new, "move { next() } => { x } to let x before { log(); }").equal();
    // Control: with no anchor, the new `let` goes before the statement that holds the site.
    tree(old, new, "move { next() } => { x } to let x").not_equal("DIFFERS");
}

#[test]
fn an_add_inside_code_that_an_add_of_its_parent_states_says_so() {
    let old = "pub struct T;\n";
    let new = "pub struct T;\n\nimpl T {\n    pub fn a() {}\n\n    pub fn b() {}\n}\n";
    tree(old, new, "add impl { T }").equal();
    let (text, accepted) = tree(old, new, "add impl { T }\nadd { pub fn a … pub fn b }").check();
    assert!(!accepted && text.contains("which a statement adds whole (`add impl { T }`)"), "{text}");
}
