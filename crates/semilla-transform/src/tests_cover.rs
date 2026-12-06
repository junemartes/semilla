//! The cover of the guide: for each form of the guide, one pair where the statement spans two
//! or more units (items, statements, members, doc lines), with the exact sites.

use crate::tests::Case;
use crate::tests_map::Tree;

/// One file in each tree: the check is accepted, and its text holds each wanted line.
fn holds((old, new): (&'static str, &'static str), intent: &'static str, wanted: &[&str]) {
    let (text, accepted) = Case { old, new, intent }.check();
    assert!(accepted, "{intent}\n{text}");
    let missing: Vec<&&str> = wanted.iter().filter(|line| !text.contains(**line)).collect();
    assert!(missing.is_empty(), "{missing:?} not in:\n{text}");
}

const TWO_FNS: &str = "fn a(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n\nfn b(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n";

#[test]
fn the_named_forms_take_items_with_several_units() {
    let new = "fn a(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n\nfn c(v: &mut Vec<u8>) {\n    v.push(3);\n    v.push(4);\n}\n\nfn b(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n";
    holds((TWO_FNS, new), "add fn c", &["add: true at \"src/lib.rs\" line 6\n"]);
    holds((TWO_FNS, new), "add fn c after { fn a … }", &["add: true at \"src/lib.rs\" line 6\n"]);
    holds((new, TWO_FNS), "remove fn c", &["remove: true at \"src/lib.rs\" line 6\n"]);
    // A whole new function: `replace fn a` keeps no code under its holes.
    let changed = TWO_FNS.replacen(
        "fn a(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}",
        "fn a() -> bool {\n    true\n}",
        1,
    );
    holds((TWO_FNS, leak(changed)), "replace fn a", &["replace: true at \"src/lib.rs\" line 1\n"]);
    let gauge = "pub struct Gauge;\n";
    let display = "pub struct Gauge;\n\nimpl Display for Gauge {\n    fn fmt(&self) -> u8 {\n        0\n    }\n\n    fn size(&self) -> u8 {\n        1\n    }\n}\n";
    holds(
        (gauge, display),
        "add impl { Display for Gauge }",
        &["add: true at \"src/lib.rs\" line 3\n"],
    );
}

#[test]
fn the_pattern_forms_take_runs_of_members_and_statements() {
    let old = "pub struct S {\n    a: u8,\n    b: u8,\n    c: u8,\n}\n";
    let new = "pub struct S {\n    a: u8,\n    d: u16,\n    e: u16,\n    c: u8,\n}\n";
    holds(
        (old, new),
        "remove { b: u8 }\nadd { d: u16, e: u16 }",
        &["add: true at \"src/lib.rs\" line 3\n"],
    );
    holds(
        (new, old),
        "remove { d: u16, e: u16 }\nadd { b: u8 }",
        &["remove: true at \"src/lib.rs\" line 3\n"],
    );
    holds(
        (old, new),
        "replace { b: u8 } => { d: u16, e: u16 }",
        &["replace: true at \"src/lib.rs\" line 3\n"],
    );
    let commented =
        "fn a(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n\n// Why.\nfn b(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n";
    holds(
        (TWO_FNS, commented),
        "add comment \"// Why.\" before { fn b … }",
        &["add: true at \"src/lib.rs\" line 6\n"],
    );
}

#[test]
fn a_rewrite_of_a_run_of_two_statements_applies_at_each_site_but_the_named_scopes() {
    let three = "fn a() {\n    x();\n    y();\n}\n\nfn b() {\n    x();\n    y();\n}\n\nfn c() {\n    x();\n    y();\n}\n";
    let new = "fn a() {\n    z();\n}\n\nfn b() {\n    x();\n    y();\n}\n\nfn c() {\n    z();\n}\n";
    holds(
        (three, new),
        "rewrite { x(); y(); } => { z(); } except in fn b",
        &["rewrite: true at \"src/lib.rs\" lines 2, 12\n"],
    );
    let named = "fn a_impl() {\n    x();\n    y();\n}\n\nfn b_impl() {\n    x();\n    y();\n}\n\nfn c_impl() {\n    x();\n    y();\n}\n";
    holds(
        (three, named),
        "rewrite { fn $f:ident() { $..b } } => { fn ${f}_impl() { $..b } }",
        &["rewrite: true at \"src/lib.rs\" lines 1, 6, 11\n"],
    );
}

#[test]
fn a_move_and_a_copy_take_a_run_of_items_or_statements() {
    let old = "fn a() {}\n\nfn b() {\n    x();\n}\n\nfn c() {\n    y();\n}\n\nfn d() {}\n";
    let new = "fn a() {}\n\nfn d() {}\n\nfn b() {\n    x();\n}\n\nfn c() {\n    y();\n}\n";
    holds(
        (old, new),
        "move { fn b() … fn c() { y(); } } to after { fn d() {} }",
        &["move: true at \"src/lib.rs\" lines 3, 11\n"],
    );
    let copied = "fn a(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n\nfn a2(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(3);\n}\n\nfn b(v: &mut Vec<u8>) {\n    v.push(1);\n    v.push(2);\n}\n";
    holds(
        (TWO_FNS, copied),
        "copy fn a to a2 { replace { v.push(2); } => { v.push(3); } }",
        &["copy: true at \"src/lib.rs\" line 6\n", "replace: true at \"src/lib.rs\" line 3\n"],
    );
    let into = "fn a() {}\n\nmod m {\n    fn b() {\n        x();\n    }\n\n    fn c() {\n        y();\n    }\n}\n\nfn d() {}\n";
    holds(
        (old, into),
        "move fn b to mod m\nmove fn c to mod m\nadd mod m",
        &[
            "statement 1 (intent line 1) move: true at \"src/lib.rs\" lines 3, 3\n",
            "statement 2 (intent line 2) move: true at \"src/lib.rs\" lines 7, 3\n",
        ],
    );
}

#[test]
fn a_move_to_a_new_file_takes_a_run_of_two_items() {
    let (text, accepted) = Tree {
        old: &[("src/lib.rs", "fn a() {}\n\nfn b() {\n    x();\n}\n\nfn c() {\n    y();\n}\n")],
        new: &[
            ("src/lib.rs", "fn a() {}\n"),
            ("src/b.rs", "fn b() {\n    x();\n}\n\nfn c() {\n    y();\n}\n"),
        ],
        intent: "move { fn b() … fn c() { y(); } } to file \"src/b.rs\" at end",
    }
    .check();
    assert!(
        accepted && text.contains("move: true at \"src/lib.rs\" line 3; \"src/b.rs\" line 1\n"),
        "{text}"
    );
}

#[test]
fn an_extract_and_an_inline_take_a_run_of_two_statements() {
    let old = "fn f(v: &[u8]) -> u8 {\n    let n = v.len() as u8;\n    let m = n * 2;\n    m + 1\n}\n";
    let new =
        "fn f(v: &[u8]) -> u8 {\n    double(v) + 1\n}\n\nfn double(v: &[u8]) -> u8 {\n    let n = v.len() as u8;\n    let m = n * 2;\n    m\n}\n";
    holds(
        (old, new),
        "move { let n = v.len() as u8; let m = n * 2; } => { } to fn double { add { m } after { let m = n * 2; } }\nreplace { m + 1 } => { double(v) + 1 }",
        &["move: true at \"src/lib.rs\" lines 2, 5\n"],
    );
    let called = "fn f(v: &[u8]) -> u8 {\n    show(v);\n    1\n}\n\nfn show(v: &[u8]) {\n    let n = v.len();\n    print(n);\n}\n";
    let inlined = "fn f(v: &[u8]) -> u8 {\n    let n = v.len();\n    print(n);\n    1\n}\n";
    holds(
        (called, inlined),
        "inline fn show into { show(v); }",
        &["inline: true at \"src/lib.rs\" lines 6, 2\n"],
    );
}

#[test]
fn the_name_and_text_forms_apply_in_several_items_and_lines() {
    let old = "/// A value of 20 bits.\n/// Up to 20 bits.\nfn a(level: u8) -> u8 {\n    level\n}\n\n/// Uses 20 bits.\nfn b(level: u8) -> u8 {\n    a(level)\n}\n";
    let renamed = old.replace("level", "size");
    holds(
        (old, leak(renamed)),
        "rename level => size",
        &["rename: true at \"src/lib.rs\" lines 3, 4, 8, 9\n"],
    );
    let text = old.replace("20 bits", "26 bits");
    holds(
        (old, leak(text)),
        "text \"20 bits\" => \"26 bits\"",
        &["text: true at \"src/lib.rs\" lines 1, 2, 7\n"],
    );
    let doc = old.replacen(
        "/// A value of 20 bits.\n/// Up to 20 bits.\n",
        "/// A value.\n/// Up to 26 bits.\n/// Never zero.\n",
        1,
    );
    holds((old, leak(doc)), "doc fn a", &["doc: true at \"src/lib.rs\" line 1\n"]);
    let plain = "// Old note,\n// on two lines.\nfn a() {}\n";
    holds(
        (plain, "// New note.\nfn a() {}\n"),
        "comment \"Old note\" => \"// New note.\"",
        &["comment: true at \"src/lib.rs\" line 1\n"],
    );
}

#[test]
fn the_scope_forms_take_runs_of_two_members() {
    let old = "impl Display for Gauge {\n    fn a() {}\n\n    fn b() {}\n\n    fn c() {}\n}\n\nimpl Gauge {\n    fn a() {}\n\n    fn b() {}\n}\n";
    let new = "impl Display for Gauge {\n    fn c() {}\n}\n\nimpl Gauge {\n    fn a() {}\n\n    fn b() {}\n}\n";
    holds(
        (old, new),
        "in impl { Display for Gauge } { remove { fn a() {} fn b() {} } }",
        &["remove: true at \"src/lib.rs\" line 2\n"],
    );
    holds(
        (old, new),
        "in impl { Display for Gauge } { remove { fn a … fn b } }",
        &["remove: true at \"src/lib.rs\" line 2\n"],
    );
    let (text, accepted) = Tree {
        old: &[
            ("src/a.rs", "fn a() {\n    x();\n    y();\n}\n"),
            ("src/b.rs", "fn b() {\n    x();\n    y();\n}\n"),
        ],
        new: &[("src/a.rs", "fn a() {\n    z();\n}\n"), ("src/b.rs", "fn b() {\n    z();\n}\n")],
        intent: "file \"src/a.rs\", \"src/b.rs\" { rewrite { x(); y(); } => { z(); } }",
    }
    .check();
    assert!(
        accepted && text.contains("rewrite: true at \"src/a.rs\" line 2; \"src/b.rs\" line 2\n"),
        "{text}"
    );
}

#[test]
fn the_forms_that_the_guide_adds_in_part_5f_are_true() {
    let old = "pub trait S {\n    fn f(&self);\n}\n\nmacro_rules! m {\n    () => { g(1) };\n}\n\nfn c() {\n    g(1);\n    h();\n}\n";
    let new = "pub trait S: Index<usize> {\n    fn f(&self);\n}\n\nmacro_rules! m {\n    () => { g(2) };\n}\n\nfn c() {\n    g(1);\n}\n";
    holds(
        (old, new),
        "add { : Index<usize> } after { pub trait S }\nin macro m { rewrite { g(1) } => { g(2) } }\nrewrite { h(); } => { }",
        &[
            "add: true at \"src/lib.rs\" line 1\n",
            "statement 2 (intent line 2) rewrite: true at \"src/lib.rs\" line 6\n",
        ],
    );
    let four = "fn a() { g(1); }\nfn b() { g(1); }\nfn c() { g(1); }\nfn d() { g(1); }\n";
    let two = "fn a() { g(2); }\nfn b() { g(1); }\nfn c() { g(1); }\nfn d() { g(2); }\n";
    holds(
        (four, two),
        "rewrite { g(1) } => { g(2) } except in fn b, in fn c",
        &["rewrite: true at \"src/lib.rs\" lines 1, 4\n"],
    );
    holds(
        (four, two),
        "rewrite { g(1) } => { g(2) } except in fn b, fn c",
        &["rewrite: true at \"src/lib.rs\" lines 1, 4\n"],
    );
}

/// A text that lives as long as the test, for a `Case`.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}
