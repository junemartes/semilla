//! The tests of the lines of the review view: a diff never keeps a changed line, a line prints
//! one time, and an extra line is no line of the text diff.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;
use crate::tests_part16::view_lines;

const ASSERTS_OLD: &str = "fn f(out: &str) {\n    let a = 1;\n    assert!(out.contains(\"a\"), \"{out}\");\n    assert!(out.contains(\"b\"), \"{out}\");\n    assert!(\n        out.contains(\"d\"),\n        \"{out}\"\n    );\n    assert!(\n        out.contains(\"e\"),\n        \"{out}\"\n    );\n    let z = 2;\n}\n";
const ASSERTS_NEW: &str = "fn f(out: &str) {\n    let a = 1;\n    assert!(\n        out.contains(\"A\"),\n        \"{out}\"\n    );\n    assert!(\n        out.contains(\"B\"),\n        \"{out}\"\n    );\n    // c\n    assert!(\n        out.contains(\"C\"),\n        \"{out}\"\n    );\n    let z = 3;\n}\n";

/// A line whose tokens a hole keeps stays one line with its old line.
#[test]
fn a_line_of_a_hole_stays_one_line_with_its_old_line() {
    let old = "fn f(out: &str) {\n    assert!(\n        out.contains(\"d\"),\n        \"{out}\"\n    );\n}\n";
    let new = "fn f(out: &str) {\n    assert!(\n        out.contains(\"d\"),\n        \"{out}\"\n    );\n    g();\n}\n";
    let lines = view_lines(old, new, "in fn f { add { g(); } }");
    assert!(lines.contains("view lines: complete (0 old, 1 new)"), "{lines}");
}

/// An inner `remove` of a removed function: the function prints the lines first, and the
/// `remove` prints only the plain comment above the node, which the function leaves out.
#[test]
fn a_removed_node_prints_only_the_lines_that_the_view_does_not_show_already() {
    let old = "struct S;\n\nimpl S {\n    fn b(&self) -> u8 {\n        self.c()\n    }\n\n    fn c(&self) -> u8 {\n        let a = g();\n        x(a);\n        // why\n        if a > 2 {\n            y();\n        }\n        a\n    }\n}\n";
    let new = "struct S;\n\nimpl S {\n    fn b(&self) -> u8 {\n        let a = g();\n        x(a);\n        a\n    }\n}\n";
    let lines = view_lines(old, new, "inline fn c in impl { S } into { self.c() } { remove { if a > 2 { … } } }");
    assert!(lines.contains("view lines: complete (6 old, 0 new)"), "{lines}");
    // Control: with no comment above the node, the `remove` prints nothing again.
    let old = old.replace("        // why\n", "");
    let lines = view_lines(&old, new, "inline fn c in impl { S } into { self.c() } { remove { if a > 2 { … } } }");
    assert!(lines.contains("view lines: complete ("), "{lines}");
}

/// The lines of the command `lines` for two trees of files.
fn lines_of(old: &[(&str, &str)], new: &[(&str, &str)], text: &str) -> String {
    let files = |list: &[(&str, &str)]| {
        Files::from_texts(
            list.iter()
                .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                .collect::<BTreeMap<_, _>>(),
        )
    };
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    verdict.view_lines().map_or_else(String::new, |lines| lines.text())
}

#[test]
fn a_comment_line_of_a_removed_file_is_a_line_of_the_text_diff() {
    let lines = lines_of(
        &[("a.rs", "fn x() {}\n"), ("b.rs", "// Head.\nfn a() {}\n")],
        &[("a.rs", "fn x() {}\n")],
        "remove file \"b.rs\"",
    );
    assert!(
        lines.contains("view lines: complete (1 old, 0 new)") && !lines.contains("extra"),
        "{lines}"
    );
    // Control: a line that a statement writes with the text of a line that the text diff keeps
    // is an extra line: the view follows the statements.
    let lines = view_lines(
        ASSERTS_OLD,
        ASSERTS_NEW,
        "in fn f {\n    replace { assert!(out.contains(\"a\"), \"{out}\"); assert!(out.contains(\"b\"), \"{out}\"); assert!(out.contains(\"d\"), \"{out}\"); assert!(out.contains(\"e\"), \"{out}\"); } => { assert!(out.contains(\"A\"), \"{out}\"); assert!(out.contains(\"B\"), \"{out}\"); // c\n    assert!(out.contains(\"C\"), \"{out}\"); }\n    replace { 2 } => { 3 }\n}",
    );
    assert!(lines.contains("extra new src/lib.rs:"), "{lines}");
}

/// Two files: `a.rs` that a true statement changes, and `b.rs` whose statement is false.
fn part_trees() -> (Files, Files) {
    let files = |list: &[(&str, &str)]| {
        Files::from_texts(
            list.iter()
                .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
                .collect::<BTreeMap<_, _>>(),
        )
    };
    (
        files(&[
            ("a.rs", "struct A {\n    x: u8,\n    y: u8,\n}\n\nfn f() -> u8 {\n    1\n}\n"),
            ("b.rs", "fn g() {}\n"),
        ]),
        files(&[
            ("a.rs", "struct A {\n    x: u8,\n    y:u8\n}\n\nfn f() -> u8 {\n    2\n}\n"),
            ("b.rs", "fn g() { h(); }\n"),
        ]),
    )
}

#[test]
fn the_inventory_compares_tokens_with_no_end_comma() {
    let (old, new) = part_trees();
    let inventory = Mapping {
        old: &old,
        new: &new,
        text: "",
    }
    .inventory("old")
    .text;
    assert!(!inventory.contains("struct A") && inventory.contains("in fn f"), "{inventory}");
    // Control: a new parameter names its first token.
    let new = Files::from_texts(BTreeMap::from([("a.rs".to_string(), "fn k(a: u8, b: u8) {}\n".to_string())]));
    let old = Files::from_texts(BTreeMap::from([("a.rs".to_string(), "fn k(a: u8) {}\n".to_string())]));
    let inventory = Mapping {
        old: &old,
        new: &new,
        text: "",
    }
    .inventory("old")
    .text;
    assert!(
        inventory.contains("the first token that differs: old has `)` (old line 1); new has `,` (new line 1)"),
        "{inventory}"
    );
}
