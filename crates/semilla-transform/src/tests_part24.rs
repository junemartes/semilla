//! The tests of a list element that a statement takes away with its separator, of the scopes
//! and sites of one step, and of the order of new nodes in one gap.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;
use crate::tests::Case;

/// The report of a check of two trees of files, and true when the check accepts it.
fn check_files(old: &[(&str, &str)], new: &[(&str, &str)], text: &str) -> (String, bool) {
    let files = |list: &[(&str, &str)]| {
        Files::from_texts(
            list.iter()
                .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                .collect::<BTreeMap<_, _>>(),
        )
    };
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    (verdict.report().to_string(), verdict.accepted())
}

/// A `rewrite` or a `replace` with an empty NEW takes a whole list element away with its `,`,
/// in each kind of list.
#[test]
fn an_empty_new_takes_a_list_element_away_with_its_separator() {
    let cases = [
        (
            "fn f() -> S {\n    S { x: 1, a: false, }\n}\n",
            "fn f() -> S {\n    S { x: 1, }\n}\n",
            "in fn f { rewrite { a: false } => { } }",
        ),
        ("use m::{has_opaque, other};\n", "use m::{other};\n", "rewrite { has_opaque } => { }"),
        ("enum E {\n    A,\n    B,\n}\n", "enum E {\n    A,\n}\n", "rewrite { B } => { }"),
        (
            "fn f() {\n    g(1, 2, 3);\n}\n",
            "fn f() {\n    g(1, 3);\n}\n",
            "in fn f { rewrite { 2 } => { } }",
        ),
        ("const A: [u8; 3] = [1, 2, 3];\n", "const A: [u8; 3] = [1, 3];\n", "replace { 2 } => { }"),
        ("fn f(a: u8, b: u8) {}\n", "fn f(b: u8) {}\n", "replace { a: u8 } => { }"),
        ("fn f<A, B>() {}\n", "fn f<B>() {}\n", "replace { A } => { }"),
        (
            "fn f() {\n    m!(a, b);\n}\n",
            "fn f() {\n    m!(a);\n}\n",
            "in fn f { rewrite { b } => { } }",
        ),
    ];
    for (old, new, intent) in cases {
        Case { old, new, intent }.equal();
    }
    // Control: a NEW that is not empty keeps the separator.
    Case {
        old: "fn f() {\n    g(1, 2, 3);\n}\n",
        new: "fn f() {\n    g(1, 5, 3);\n}\n",
        intent: "in fn f { rewrite { 2 } => { 5 } }",
    }
    .equal();
    // Control: an empty NEW on a node that is no list element removes only its tokens.
    Case {
        old: "fn f() {\n    h();\n    g();\n}\n",
        new: "fn f() {\n    g();\n}\n",
        intent: "in fn f { rewrite { h(); } => { } }",
    }
    .equal();
}

/// The `,` before the `|` that ends the parameters of a closure is an end `,` of the list.
#[test]
fn a_removed_last_closure_parameter_leaves_a_well_formed_list() {
    Case {
        old: "fn f() {\n    let c = |line: String, id: &str| g(line, id);\n}\n",
        new: "fn f() {\n    let c = |line: String| g(line);\n}\n",
        intent: "in fn f { remove { id: &str } rewrite { g(line, id) } => { g(line) } }",
    }
    .equal();
    // Control: the first parameter takes its own `,`.
    Case {
        old: "fn f() {\n    let c = |id: &str, line: String| g(line, id);\n}\n",
        new: "fn f() {\n    let c = |line: String| g(line);\n}\n",
        intent: "in fn f { remove { id: &str } rewrite { g(line, id) } => { g(line) } }",
    }
    .equal();
}

const MOVED_OLD: &str = "pub fn a() {}\n\n/// Old doc.\n#[must_use]\npub fn is_node() -> bool {\n    true\n}\n\npub fn keep() {}\n";
const MOVED_NEW: &str = "pub fn b() {}\n\n/// New doc.\n#[must_use]\npub fn is_node() -> bool {\n    true\n}\n";

/// The site of a whole-item `move` that starts after the attributes of the item holds its
/// docs and its attributes: an inner `doc` or `text` changes the moved docs.
#[test]
fn an_inner_statement_of_a_move_finds_the_docs_above_the_attributes() {
    let old = [("a.rs", MOVED_OLD), ("b.rs", "pub fn b() {}\n")];
    let new = [("a.rs", "pub fn a() {}\n\npub fn keep() {}\n"), ("b.rs", MOVED_NEW)];
    for inner in ["doc fn is_node", "text \"Old\" => \"New\""] {
        let intent = format!("file \"a.rs\" {{ move {{ pub fn is_node … }} to file \"b.rs\" {{ {inner} }} }}");
        let (text, accepted) = check_files(&old, &new, &intent);
        assert!(accepted, "{text}");
    }
    // Control: the `text` next to the move, outside its block.
    let intent = "file \"a.rs\" { move { pub fn is_node … } to file \"b.rs\" }\ntext \"Old\" => \"New\"";
    let (text, accepted) = check_files(&old, &new, intent);
    assert!(accepted, "{text}");
    // Control: an item with no attribute.
    let strip = |text: &str| text.replace("#[must_use]\n", "");
    let (a, b) = (strip(MOVED_OLD), strip(MOVED_NEW));
    let (text, accepted) = check_files(
        &[("a.rs", &a), ("b.rs", "pub fn b() {}\n")],
        &[("a.rs", "pub fn a() {}\n\npub fn keep() {}\n"), ("b.rs", &b)],
        "file \"a.rs\" { move { pub fn is_node … } to file \"b.rs\" { doc fn is_node } }",
    );
    assert!(accepted, "{text}");
}

const SCOPES_OLD: &str = "pub struct C;\n\npub struct K;\n\nimpl K {\n    fn a() {}\n}\n\nfn later() {}\n\nimpl C {\n    /// Old.\n    fn b() {\n        g(1);\n    }\n}\n";
const SCOPES_NEW: &str = "pub struct C;\n\nimpl C {\n    /// New.\n    fn b() {\n        g(2);\n    }\n}\n";

/// A chain of scopes `in A in B {` on the line after a statement starts an `in` entry: it is
/// no scope of the statement before it.
#[test]
fn a_chain_of_scopes_on_a_later_line_starts_an_entry() {
    for first in [
        "remove impl { K }\nremove struct K",
        "remove struct K\nremove impl { K }",
        "remove fn later\ndoc fn b in impl { C }",
    ] {
        let rest = ["remove struct K", "remove impl { K }", "remove fn later", "doc fn b in impl { C }"]
            .into_iter()
            .filter(|stmt| !first.contains(stmt))
            .collect::<Vec<_>>()
            .join("\n");
        let intent = format!("{first}\nin fn b in impl {{ C }} {{\n    replace {{ 1 }} => {{ 2 }}\n}}\n{rest}\n");
        Case {
            old: SCOPES_OLD,
            new: SCOPES_NEW,
            intent: Box::leak(intent.into_boxed_str()),
        }
        .equal();
    }
    // Control: a scope chain with no `{` on the next line is a scope of the statement.
    Case {
        old: SCOPES_OLD,
        new: SCOPES_NEW,
        intent: "remove struct K\nremove impl { K }\nremove fn later\ndoc fn b\n    in impl { C }\nin fn b in impl { C } {\n    replace { 1 } => { 2 }\n}\n",
    }
    .equal();
}

/// Code that a `remove` takes away whole is no site and no use of a different statement.
#[test]
fn removed_code_is_no_site_of_a_different_statement() {
    let old = "enum C {\n    A { x: bool },\n    B { x: bool },\n}\n";
    let new = "enum C {\n    B {},\n}\n";
    Case {
        old,
        new,
        intent: "remove { A { … } }\nin enum C { remove { x: bool } }",
    }
    .equal();
    let old = "fn f(c: bool) -> Result<u8, ()> {\n    let mut t = h();\n    if c {\n        g(&t);\n    }\n    Ok(t)\n}\n";
    let new = "fn f(c: bool) -> Result<u8, ()> {\n    Ok(h())\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { remove { if c { … } } inline let t }",
    }
    .equal();
    // Control: with no `remove`, the two sites stay and the statement is false.
    let (text, accepted) = Case {
        old: "enum C {\n    A { x: bool },\n    B { x: bool },\n}\n",
        new: "enum C {\n    A { x: bool },\n    B {},\n}\n",
        intent: "in enum C { remove { x: bool } }",
    }
    .check();
    assert!(!accepted && text.contains("fits 2 sites"), "{text}");
}

const GAP_OLD: &str = "fn f() {\n    let a = 1;\n    let next = g(h(2));\n}\n";

/// The new nodes that two statements put at one point go in the order of the new tree.
#[test]
fn two_new_nodes_in_one_gap_go_in_the_order_of_the_new_tree() {
    let intent = "in fn f {\n    move { h(2) } => { p } to let p before { let next … }\n    add { w(); } before { let next … }\n}\n";
    for new in [
        "fn f() {\n    let a = 1;\n    let p = h(2);\n    w();\n    let next = g(p);\n}\n",
        "fn f() {\n    let a = 1;\n    w();\n    let p = h(2);\n    let next = g(p);\n}\n",
    ] {
        Case { old: GAP_OLD, new, intent }.equal();
    }
    let old = "fn f() {\n    let reach = 1;\n    z(1 + 2);\n    q();\n}\n";
    let intent = "in fn f {\n    move { q(); } to after { let reach … }\n    move { 1 + 2 } => { p } to let p after { let reach … }\n}\n";
    for new in [
        "fn f() {\n    let reach = 1;\n    q();\n    let p = 1 + 2;\n    z(p);\n}\n",
        "fn f() {\n    let reach = 1;\n    let p = 1 + 2;\n    q();\n    z(p);\n}\n",
    ] {
        Case { old, new, intent }.equal();
    }
}

/// The new `let` of a move into a new local goes where an `add` goes: under the plain comment
/// that the new tree keeps above it, and next to its anchor at the new place of the anchor.
#[test]
fn a_new_let_goes_where_an_add_goes() {
    Case {
        old: "fn f() {\n    // c\n    let (a, b) = g(1).h()?;\n}\n",
        new: "fn f() {\n    // c\n    let p = g(1);\n    let (a, b) = p.h()?;\n}\n",
        intent: "in fn f { move { g(1) } => { p } to let p }",
    }
    .equal();
    // Control: the new tree has the comment above the old statement.
    Case {
        old: "fn f() {\n    // c\n    let (a, b) = g(1).h()?;\n}\n",
        new: "fn f() {\n    let p = g(1);\n    // c\n    let (a, b) = p.h()?;\n}\n",
        intent: "in fn f { move { g(1) } => { p } to let p }",
    }
    .equal();
    Case {
        old: "fn f() {\n    let s = 1;\n    w();\n    z(g(1));\n}\n",
        new: "fn f() {\n    w();\n    let s = 1;\n    let p = g(1);\n    z(p);\n}\n",
        intent: "in fn f { move { let s = 1; } to after { w(); } move { g(1) } => { p } to let p after { let s … } }",
    }
    .equal();
}

/// A pattern of an expression fits no declaration: a site that starts at the name of an item
/// and runs past it is no site.
#[test]
fn a_call_pattern_fits_no_function_head() {
    let old = "fn run(a: u8, b: u8, c: u8, d: u8) {}\n\nfn f() {\n    run(1, 2, 3, 4);\n}\n";
    let (text, accepted) = Case {
        old,
        new: "fn run(a: u8, b: u8, c: u8) {}\n\nfn f() {\n    run(1, 2, 3);\n}\n",
        intent: "rewrite { run($a, $b, $c, $d) } => { run($a, $b, $c) }",
    }
    .check();
    assert!(!accepted && text.contains("DIFFERS"), "{text}");
    Case {
        old,
        new: "fn run(a: u8, b: u8, c: u8, d: u8) {}\n\nfn f() {\n    run(1, 2, 3);\n}\n",
        intent: "rewrite { run($a, $b, $c, $d) } => { run($a, $b, $c) }",
    }
    .equal();
    // Control: a pattern from the keyword fits the head; a name alone fits the name.
    Case {
        old,
        new: "fn run(a: u8, b: u8, c: u8) {}\n\nfn f() {\n    run(1, 2, 3, 4);\n}\n",
        intent: "rewrite { fn run($a, $b, $c, $d) } => { fn run($a, $b, $c) }",
    }
    .equal();
    Case {
        old,
        new: "fn go(a: u8, b: u8, c: u8, d: u8) {}\n\nfn f() {\n    go(1, 2, 3, 4);\n}\n",
        intent: "rewrite { run } => { go }",
    }
    .equal();
}

/// A shorthand field of a struct expression and a field of a struct pattern are elements: a
/// statement that pairs equal ones is coarse.
#[test]
fn shorthand_fields_and_pattern_fields_are_elements() {
    let old = "fn f() -> S {\n    S { notes, templates, causes }\n}\n";
    let new = "fn f() -> S {\n    S { notes, causes }\n}\n";
    let (text, accepted) = Case {
        old,
        new,
        intent: "in fn f { replace { notes, templates, causes } => { notes, causes } }",
    }
    .check();
    assert!(!accepted && text.contains("COARSE: it pairs"), "{text}");
    Case {
        old,
        new,
        intent: "in fn f { remove { templates } }",
    }
    .equal();
    let old = "fn f(v: V) {\n    let Virtuals { texts, names, parsed } = v;\n}\n";
    let new = "fn f(v: V) {\n    let Virtuals { texts, names } = v;\n}\n";
    let (text, accepted) = Case {
        old,
        new,
        intent: "in fn f { replace { Virtuals { texts, names, parsed } } => { Virtuals { texts, names } } }",
    }
    .check();
    assert!(!accepted && text.contains("COARSE: it pairs"), "{text}");
    // Control: a field with a value is a part of its expression.
    Case {
        old: "fn f() -> S {\n    S { a: g(1), b: h(2) }\n}\n",
        new: "fn f() -> S {\n    S { a: g(1), b: h(3) }\n}\n",
        intent: "in fn f { replace { a: g(1), b: h(2) } => { a: g(1), b: h(3) } }",
    }
    .equal();
}
