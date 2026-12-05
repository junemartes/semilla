//! The tests of part 41: each entry of an intent file has an answer, and a true statement
//! gives the right file.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;

/// Trees of `(path, text)` files.
struct Trees {
    old: Files,
    new: Files,
}

impl Trees {
    fn lib(old: &str, new: &str) -> Trees {
        Trees::of(&[("src/lib.rs", old)], &[("src/lib.rs", new)])
    }

    fn of(old: &[(&str, &str)], new: &[(&str, &str)]) -> Trees {
        let files = |texts: &[(&str, &str)]| {
            Files::from_texts(
                texts
                    .iter()
                    .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                    .collect::<BTreeMap<_, _>>(),
            )
        };
        Trees {
            old: files(old),
            new: files(new),
        }
    }

    /// The report of the check of an intent file, and true when the file is accepted.
    fn check(&self, text: &str) -> (bool, String) {
        let verdict = Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check();
        (verdict.accepted(), verdict.report().to_string())
    }
}

/// An error names the place where the check reads on: a second statement on the line of an
/// entry that does not parse is in the range that the error names.
#[test]
fn an_error_names_the_range_that_has_no_answer() {
    let trees = Trees::lib("fn q() {}\n\nfn r() {}\n", "fn r() {}\n");
    let (accepted, report) = trees.check("move fn q to file \"src/x.rs\"   remove fn q\nremove fn r\n");
    assert!(!accepted, "{report}");
    assert!(
        report.contains("no statement is checked from there to the `remove` at line 2"),
        "{report}"
    );
    let (accepted, report) = trees.check("remove fn q\nmove fn q to file \"src/x.rs\"   remove fn r\n");
    assert!(!accepted, "{report}");
    assert!(report.contains("no statement is checked from there to the end of its block"), "{report}");
}

/// `in let mut NAME` names the `let` of the binding NAME, as `in let NAME` does.
#[test]
fn a_let_scope_names_a_mutable_binding() {
    let trees = Trees::lib("fn a() {\n    let mut run = f(input, 2);\n}\n", "fn a() {\n    let mut run = f(2);\n}\n");
    for text in ["in let mut run { remove { input } }\n", "in let run { remove { input } }\n"] {
        let (accepted, report) = trees.check(text);
        assert!(accepted, "{report}");
    }
    let (accepted, report) = trees.check("in let mut other { remove { input } }\n");
    assert!(!accepted && report.contains("no let `other`"), "{report}");
}

/// A start word between the parts of an entry that does not parse is a part of it: its block
/// is no entry of its own, and the error is the one answer of the entry.
#[test]
fn an_entry_that_does_not_parse_keeps_its_blocks() {
    let trees = Trees::of(
        &[
            ("src/lib.rs", "mod b;\npub(crate) const N: u8 = 1;\n"),
            ("src/b.rs", "pub const X: u8 = 0;\n"),
        ],
        &[("src/lib.rs", "mod b;\n"), ("src/b.rs", "pub const X: u8 = 0;\nconst N: u8 = 1;\n")],
    );
    let (accepted, report) = trees.check("move const N in file \"src/lib.rs\" to file \"src/b.rs\" { remove { pub(crate) } }\n");
    assert!(!accepted, "{report}");
    assert!(report.contains("ERROR intent line 1: a move of an item by its kind and name"), "{report}");
    assert!(report.contains("0 statements") && !report.contains("statement 1 "), "{report}");
    // The control: the pattern form of the move.
    let (accepted, report) =
        trees.check("file \"src/lib.rs\" {\n    move { pub(crate) const N: u8 = 1; } to file \"src/b.rs\" { remove { pub(crate) } }\n}\n");
    assert!(accepted, "{report}");
    // The control: a second statement after a `}` on the line of the error still parses.
    let (_, report) = trees.check("remove { zz } { } remove fn q\n");
    assert!(report.contains("statement 1 (intent line 1) remove"), "{report}");
}

/// An error in the body of a statement that does not apply is an answer of the file too.
#[test]
fn an_error_in_a_body_that_does_not_apply_is_reported() {
    let trees = Trees::lib("fn a() {}\n", "fn a() {}\n");
    let (accepted, report) = trees.check("add file \"src/x.rs\" {\n    in let mut { remove { input } }\n}\n");
    assert!(!accepted, "{report}");
    assert!(report.contains("ERROR intent line 2: a name expected"), "{report}");
    assert!(report.contains("1 errors of the intent file"), "{report}");
    // The control: the same error at the top level is one error, not two.
    let (_, report) = trees.check("in let mut { remove { input } }\n");
    assert!(report.contains("1 errors of the intent file"), "{report}");
}

/// A scope names old code: a statement that changes the head of an impl block does not hide
/// the block from a `doc` or an `in` scope.
#[test]
fn a_scope_names_the_old_head_of_a_block() {
    let trees = Trees::lib(
        "struct F<'s>(&'s u8);\nimpl F<'_> {\n    /// a\n    fn f() {}\n}\n",
        "struct F;\nimpl F {\n    /// b\n    fn f() {}\n}\n",
    );
    let heads = "replace { struct F<'s>(&'s u8); } => { struct F; }\nreplace { impl F<'_> } => { impl F }\n";
    for scoped in ["doc fn f in impl { F<'_> }\n", "in impl { F<'_> } { doc fn f }\n"] {
        let (accepted, report) = trees.check(&format!("{heads}{scoped}"));
        assert!(accepted, "{report}");
    }
    // The control: a scope that names no old block names the scope, not a file.
    let (accepted, report) = trees.check(&format!("{heads}doc fn f in impl {{ G }}\n"));
    assert!(
        !accepted && report.contains("no impl `G`") && !report.contains("no such file"),
        "{report}"
    );
}

/// The new node of a scope whose head changes, when the new place has a different count of
/// blocks of its kind: the one block between the twins of its old neighbors.
#[test]
fn a_changed_head_among_other_blocks_takes_its_new_node_between_twins() {
    let trees = Trees::lib(
        "struct F<'s>(&'s u8);\nimpl A {}\nimpl F<'_> {\n    /// a\n    fn f() {}\n}\nimpl B {}\n",
        "struct F;\nimpl A {}\nimpl F {\n    /// b\n    fn f() {}\n}\nimpl C {}\nimpl B {}\n",
    );
    let text =
        "replace { struct F<'s>(&'s u8); } => { struct F; }\nreplace { impl F<'_> } => { impl F }\ndoc fn f in impl { F<'_> }\nadd impl { C }\n";
    let (accepted, report) = trees.check(text);
    assert!(accepted, "{report}");
}

/// The alternatives of a pattern are list elements with the separator `|`: an `add` writes the
/// `|`, and a `remove` takes one `|` with the alternative.
#[test]
fn an_alternative_of_a_pattern_is_a_list_element() {
    let arm = |pat: &str| format!("fn a(x: (Option<u8>, u8)) -> u8 {{\n    match x {{\n        {pat} => 1,\n        _ => 0,\n    }}\n}}\n");
    let both = arm("(Some(7), _) | (None, 3)");
    let cases = [
        (arm("(None, 3)"), "remove { (Some(7), _) }\n"),
        (arm("(Some(7), _)"), "remove { (None, 3) }\n"),
        (arm("(Some(7), _) | (None, 3) | (None, 4)"), "add { (None, 4) } after { (None, 3) }\n"),
        (arm("(None, 4) | (Some(7), _) | (None, 3)"), "add { (None, 4) } before { (Some(7), _) }\n"),
        (arm("(Some(7), _) | (None, 4) | (None, 3)"), "add { (None, 4) } before { (None, 3) }\n"),
    ];
    for (new, text) in cases {
        let (accepted, report) = Trees::lib(&both, &new).check(text);
        assert!(accepted, "{text}{report}");
    }
    // The control: a pattern of one alternative gets its first `|`, inside a group too.
    let one = |pat: &str| format!("fn b(x: Option<u8>) {{\n    if let Some({pat}) = x {{}}\n}}\n");
    let (accepted, report) = Trees::lib(&one("4"), &one("5 | 4")).check("add { 5 } before { 4 }\n");
    assert!(accepted, "{report}");
    // The control: an element of a comma list keeps its `,`.
    let call = |args: &str| format!("fn c() {{\n    g({args});\n}}\n");
    let (accepted, report) = Trees::lib(&call("1, 2"), &call("2")).check("remove { 1 }\n");
    assert!(accepted, "{report}");
}

/// The braces of a `use` group follow the count of the leaves of the result of its scope,
/// after each statement of the scope.
#[test]
fn the_braces_of_a_use_group_follow_the_leaves_of_the_result() {
    let lib = |head: &str| format!("{head}\nfn f(_: W) {{}}\n");
    let cases = [
        ("use a::{E, K, W};", "use a::W;", "in use a { remove { E } remove { K } }\n"),
        (
            "use a::{M, R, W};",
            "use a::{F, M, W};",
            "in use a { remove { R } add { F } before { M } }\n",
        ),
        (
            "use a::{M, R};",
            "use a::{F, M};",
            "in use { a::{M, R} } { remove { R } add { F } before { M } }\n",
        ),
        ("use a::{E, W};", "use a::W;", "in use a { remove { E } }\n"),
    ];
    for (old, new, text) in cases {
        let (accepted, report) = Trees::lib(&lib(old), &lib(new)).check(text);
        assert!(accepted, "{text}{report}");
    }
    // The control: a leaf that stays and is no plain path keeps the braces.
    let (accepted, report) = Trees::lib(&lib("use a::{E, b::*};"), &lib("use a::{b::*};")).check("in use a { remove { E } }\n");
    assert!(accepted, "{report}");
}

/// An added alternative whose text writes its own `|` takes no other one, and an anchor on an
/// alternative names the alternative with no `|`.
#[test]
fn an_alternative_that_writes_its_bar_takes_no_other() {
    let arm = |pats: &str| format!("fn a(o: Op) -> u8 {{\n    match o {{\n        {pats} => x,\n    }}\n}}\n");
    let trees = Trees::lib(
        &arm("Op::A { x, .. }\n        | Op::B { x, .. }"),
        &arm("Op::A { x, .. }\n        | Op::C { x, .. }\n        | Op::B { x, .. }"),
    );
    for text in [
        "add { | Op::C { x, .. } } after { Op::A { x, .. } }\n",
        "add { Op::C { x, .. } } after { Op::A { x, .. } }\n",
        "add { Op::C { x, .. } | } before { Op::B { x, .. } }\n",
        "add { Op::C { x, .. } } before { Op::B { x, .. } }\n",
    ] {
        let (accepted, report) = trees.check(text);
        assert!(accepted, "{text}{report}");
    }
}

/// The removed last leaf of a `use` group takes the `,` before it only when no other removed
/// leaf takes that `,`.
#[test]
fn the_removed_last_leaves_of_a_use_group_take_one_comma() {
    let lib = |head: &str| format!("{head}\nfn f(_: B) {{}}\n");
    let trees = Trees::lib(&lib("use a::{B, H, S};"), &lib("use a::B;"));
    let (accepted, report) = trees.check("in use a { remove { H } remove { S } }\n");
    assert!(accepted, "{report}");
    let trees = Trees::lib(&lib("use a::{B, C, H, S};"), &lib("use a::{B, C};"));
    let (accepted, report) = trees.check("in use a { remove { H } remove { S } }\n");
    assert!(accepted, "{report}");
}
