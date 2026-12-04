//! The tests of the rule of one equal statement on real forms: a named hole in a NEW text with
//! a run, the size of equal code under two statements, and the place of a comment above a
//! wrapped node.

use crate::tests::Case;
use crate::tests_map::Tree;

const MATCH_OLD: &str = "fn w(k: Option<u8>) -> u8 {\n    if k.is_none() {\n        0\n    } else {\n        g(1, 2)\n    }\n}\n";
const MATCH_NEW: &str = "fn w(k: Option<u8>) -> u8 {\n    if k.is_none() {\n        0\n    } else {\n        match k {\n            Some(0) => {\n                g(2, 1)\n            }\n            _ => {\n                g(1, 2)\n            }\n        }\n    }\n}\n";

#[test]
fn a_named_hole_in_a_new_text_with_a_run_keeps_its_old_code() {
    // The hole states kept code: it is never the equal element of a coarse answer.
    Case {
        old: MATCH_OLD,
        new: MATCH_NEW,
        intent: "in fn w {\n    replace { else { $w:expr } } => { else { match k { Some(0) => { … } _ => { $w } } } }\n}",
    }
    .equal();
    // Control: the same statement with no run.
    Case {
        old: MATCH_OLD,
        new: MATCH_NEW,
        intent: "in fn w {\n    replace { else { $w:expr } } => { else { match k { Some(0) => { g(2, 1) } _ => { $w } } } }\n}",
    }
    .equal();
    // Control: the statement writes the equal code again with no hole, so it is coarse.
    Case {
        old: MATCH_OLD,
        new: MATCH_NEW,
        intent: "in fn w {\n    replace { else { g(1, 2) } } => { else { match k { Some(0) => { … } _ => { g(1, 2) } } } }\n}",
    }
    .not_equal("COARSE");
    // Negative: a hole whose code differs in the new tree does not fit.
    Case {
        old: MATCH_OLD,
        new: &*MATCH_NEW.replace("g(1, 2)\n            }", "g(1, 3)\n            }").leak(),
        intent: "in fn w {\n    replace { else { $w:expr } } => { else { match k { Some(0) => { … } _ => { $w } } } }\n}",
    }
    .not_equal("");
}

#[test]
fn equal_code_under_two_statements_counts_tokens_of_rust() {
    // `use dep::{A, B};` has 9 tokens of Rust (`::` is one): under two statements it is a note.
    let old: &[(&str, &str)] = &[("src/lib.rs", "use dep::{A, B};\npub fn one() -> u32 { 1 }\n")];
    let new: &[(&str, &str)] = &[
        ("src/lib.rs", "use dep::A;\npub fn one() -> u32 { 1 }\nmod roots;\n"),
        (
            "src/roots.rs",
            "use super::one;\nuse dep::{A, B};\nuse dep::C;\npub fn two() -> u32 { 2 }\n",
        ),
    ];
    let body = "    file \"src/roots.rs\" {\n        add { use super::one; … use dep::C; }\n        add fn two\n    }\n";
    let coarse = format!("file \"src/lib.rs\" {{\n    replace {{ use dep::{{A, B}}; }} => {{ use dep::A; }}\n    add {{ mod roots; }}\n}}\n{body}");
    let finer = format!("file \"src/lib.rs\" {{\n    replace {{ {{A, B}} }} => {{ A }}\n    add {{ mod roots; }}\n}}\n{body}");
    let tree = Tree {
        old,
        new,
        intent: coarse.leak(),
    };
    tree.equal();
    assert!(tree.pairs().contains("under two statements (a note)"), "{}", tree.pairs());
    Tree {
        old,
        new,
        intent: finer.leak(),
    }
    .equal();
    // Control: ten tokens of Rust under two statements are the same code at a different place.
    let old: &[(&str, &str)] = &[("src/lib.rs", "use dep::{A, B, C};\npub fn one() -> u32 { 1 }\n")];
    let new: &[(&str, &str)] = &[
        ("src/lib.rs", "use dep::A;\npub fn one() -> u32 { 1 }\nmod roots;\n"),
        (
            "src/roots.rs",
            "use super::one;\nuse dep::{A, B, C};\nuse dep::C;\npub fn two() -> u32 { 2 }\n",
        ),
    ];
    let coarse =
        format!("file \"src/lib.rs\" {{\n    replace {{ use dep::{{A, B, C}}; }} => {{ use dep::A; }}\n    add {{ mod roots; }}\n}}\n{body}");
    Tree {
        old,
        new,
        intent: coarse.leak(),
    }
    .not_equal("COARSE");
}

const SAFE_OLD: &str = "fn get(p: u8) -> u8 {\n    // SAFETY: the value is valid.\n    read(p)\n}\n";
const SAFE_OUT: &str = "fn get(p: u8) -> u8 {\n    // SAFETY: the value is valid.\n    unsafe { read(p) }\n}\n";
const SAFE_IN: &str = "fn get(p: u8) -> u8 {\n    unsafe {\n        // SAFETY: the value is valid.\n        read(p)\n    }\n}\n";

#[test]
fn a_comment_above_a_wrapped_node_stays_at_its_place() {
    Case {
        old: SAFE_OLD,
        new: SAFE_OUT,
        intent: "wrap { read(p) } => { unsafe { … } }",
    }
    .equal();
    // The new tree has the comment inside the new node: it goes with the wrapped code.
    Case {
        old: SAFE_OLD,
        new: SAFE_IN,
        intent: "wrap { read(p) } => { unsafe { … } }",
    }
    .equal();
    // The OLD names the comment: it goes with the wrapped code.
    Case {
        old: SAFE_OLD,
        new: SAFE_IN,
        intent: "wrap {\n    // SAFETY: the value is valid.\n    read(p)\n} => { unsafe { … } }",
    }
    .equal();
    // A run of statements with a comment above it: the same rule.
    Case {
        old: "fn f(v: &mut Vec<u8>) {\n    // Fill.\n    v.push(1);\n    v.push(2);\n}\n",
        new: "fn f(v: &mut Vec<u8>) {\n    // Fill.\n    if v.is_empty() {\n        v.push(1);\n        v.push(2);\n    }\n}\n",
        intent: "wrap { v.push(1); v.push(2); } => { if v.is_empty() { … } }",
    }
    .equal();
}

#[test]
fn a_comment_at_a_different_place_names_the_code_after_it() {
    // Negative: a `comment` statement that moves no comment; the answer names the place.
    Case {
        old: "fn f() {\n    // Note.\n    a();\n    b();\n}\n",
        new: "fn f() {\n    a();\n    // Note.\n    b();\n}\n",
        intent: "in fn f { }",
    }
    .not_equal("a plain comment differs by its place: the new tree has `// Note.` (new line 3) before `b();`");
}

#[test]
fn the_file_moves_of_a_step_apply_together() {
    let old: &[(&str, &str)] = &[
        ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ("src/a.rs", "pub fn x() -> u8 { 1 }\n"),
        ("src/b.rs", "pub fn y() -> u8 { 1 }\n"),
        ("src/c.rs", "pub fn z() -> u8 { 1 }\n"),
    ];
    let swap: &[(&str, &str)] = &[
        ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ("src/a.rs", "pub fn y() -> u8 { 1 }\n"),
        ("src/b.rs", "pub fn x() -> u8 { 1 }\n"),
        ("src/c.rs", "pub fn z() -> u8 { 1 }\n"),
    ];
    Tree {
        old,
        new: swap,
        intent: "file \"src/a.rs\" => \"src/b.rs\" { }\nfile \"src/b.rs\" => \"src/a.rs\" { }",
    }
    .equal();
    // A cycle of three paths, with an inner edit.
    let cycle: &[(&str, &str)] = &[
        ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ("src/a.rs", "pub fn z() -> u8 { 1 }\n"),
        ("src/b.rs", "pub fn x() -> u8 { 2 }\n"),
        ("src/c.rs", "pub fn y() -> u8 { 1 }\n"),
    ];
    Tree {
        old,
        new: cycle,
        intent: "file \"src/a.rs\" => \"src/b.rs\" { replace { 1 } => { 2 } }\nfile \"src/b.rs\" => \"src/c.rs\" { }\nfile \"src/c.rs\" => \"src/a.rs\" { }",
    }
    .equal();
    // Negative: one half of the swap leaves the old text of a path in place.
    Tree {
        old,
        new: swap,
        intent: "file \"src/a.rs\" => \"src/b.rs\" { }",
    }
    .not_equal("DIFFERS");
    // Two folders that swap.
    let old: &[(&str, &str)] = &[
        ("src/lib.rs", "mod p;\nmod q;\n"),
        ("src/p/m.rs", "pub fn x() {}\n"),
        ("src/q/m.rs", "pub fn y() {}\n"),
    ];
    let new: &[(&str, &str)] = &[
        ("src/lib.rs", "mod p;\nmod q;\n"),
        ("src/p/m.rs", "pub fn y() {}\n"),
        ("src/q/m.rs", "pub fn x() {}\n"),
    ];
    Tree {
        old,
        new,
        intent: "folder \"src/p\" => \"src/q\"\nfolder \"src/q\" => \"src/p\"",
    }
    .equal();
}

const ARMS: &str = "fn f(n: u8) -> u8 {\n    match n {\n        0 => 1,\n        1 => 2,\n        _ => 3,\n    }\n}\n";
const ARMS_ATTR: &str = "fn f(n: u8) -> u8 {\n    match n {\n        0 => 1,\n        #[cfg(all())]\n        1 => 2,\n        _ => 3,\n    }\n}\n";

#[test]
fn an_added_attribute_is_a_part_of_the_element_after_it() {
    // A macro input is a token tree: the added attribute takes no separator.
    Case {
        old: "table!(\n    A = 1,\n    B = 2,\n);\n",
        new: "table!(\n    A = 1,\n    #[cfg(windows)]\n    B = 2,\n);\n",
        intent: "add { #[cfg(windows)] } before { B = 2 }",
    }
    .equal();
    Case {
        old: ARMS,
        new: ARMS_ATTR,
        intent: "add { #[cfg(all())] }",
    }
    .equal();
    Case {
        old: ARMS,
        new: ARMS_ATTR,
        intent: "add { #[cfg(all())] } before { 1 => 2 }",
    }
    .equal();
    // Control: a new element of the token tree takes its separator.
    Case {
        old: "table!(\n    A = 1,\n    B = 2,\n);\n",
        new: "table!(\n    A = 1,\n    C = 3,\n    B = 2,\n);\n",
        intent: "add { C = 3 } before { B = 2 }",
    }
    .equal();
}

const MODE: &str = "pub enum Mode {\n    Idle,\n    Done,\n}\n";
const MODE_BUSY: &str = "pub enum Mode {\n    Idle,\n    /// doc\n    #[cfg(all())]\n    Busy,\n    Done,\n}\n";

#[test]
fn the_docs_and_the_attributes_of_a_list_element_belong_to_it() {
    Case {
        old: MODE,
        new: MODE_BUSY,
        intent: "add { Busy }",
    }
    .equal();
    Case {
        old: MODE_BUSY,
        new: MODE,
        intent: "remove { Busy }",
    }
    .equal();
    Case {
        old: MODE_BUSY,
        new: MODE,
        intent: "remove { Busy, }",
    }
    .equal();
    // Control: a field with docs and an attribute.
    Case {
        old: "pub struct P {\n    pub a: u8,\n}\n",
        new: "pub struct P {\n    pub a: u8,\n    /// doc\n    #[cfg(all())]\n    pub mid: u16,\n}\n",
        intent: "add { pub mid: u16 }",
    }
    .equal();
    // Negative: the name of a variant with a payload is no whole element.
    Case {
        old: "pub enum E {\n    A,\n    Other,\n}\n",
        new: "pub enum E {\n    A,\n    Other(char),\n}\n",
        intent: "add { (char) }",
    }
    .not_equal("a part of the list element `Other(char)` (new line 3), not a whole element: say the change of the element with `replace { OLD } => { Other(char) }`");
    Case {
        old: "pub enum E {\n    A,\n    Other,\n}\n",
        new: "pub enum E {\n    A,\n    Other(char),\n}\n",
        intent: "replace { Other } => { Other(char) }",
    }
    .equal();
}

#[test]
fn an_added_comment_before_a_wrapped_node_stays_outside_the_new_node() {
    let old = "fn f(p: *mut u8) {\n    g();\n    *p = 0;\n}\n";
    Case {
        old,
        new: "fn f(p: *mut u8) {\n    g();\n    // SAFETY: p is valid.\n    unsafe {\n        *p = 0;\n    }\n}\n",
        intent: "add comment \"// SAFETY: p is valid.\" before { *p = 0; }\nwrap { *p = 0; } => { unsafe { … } }",
    }
    .equal();
    // Control: as an inner statement of the wrap, the comment goes inside the new node.
    Case {
        old,
        new: "fn f(p: *mut u8) {\n    g();\n    unsafe {\n        // SAFETY: p is valid.\n        *p = 0\n    };\n}\n",
        intent: "wrap { *p = 0 } => { unsafe { … } } {\n    add comment \"// SAFETY: p is valid.\" before { *p = 0 }\n}",
    }
    .equal();
    // A visibility is a part of the item head: an `add` of it before the item works.
    Case {
        old: "mod tools;\nfn f() {}\n",
        new: "pub mod tools;\nfn f() {}\n",
        intent: "add { pub } before { mod tools; }",
    }
    .equal();
    // The visibility goes after the docs and the attributes of the item.
    Case {
        old: "mod a;\n/// Tools.\n#[cfg(all())]\nmod tools;\n",
        new: "mod a;\n/// Tools.\n#[cfg(all())]\npub mod tools;\n",
        intent: "add { pub } before { mod tools; }",
    }
    .equal();
}
