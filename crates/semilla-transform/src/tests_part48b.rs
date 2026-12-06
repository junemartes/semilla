//! The tests of the forms that state a move into a new file, a copy of a thing with no name,
//! and a function that is split in two (see "The parts of a new file" in `README.md`).

use crate::tests_map::Tree;

/// An edited test function goes from `src/t1.rs` into the new test file `src/t2.rs`, which
/// also has a file doc, a `use` item, and a new test.
const T_OLD: &[(&str, &str)] = &[
    ("src/lib.rs", "mod t1;\n"),
    (
        "src/t1.rs",
        "fn keep() {}\n\n#[test]\nfn old_test() {\n    let lib = setup(\"a\");\n    assert_eq!(lib.count(), 42);\n}\n",
    ),
];
const T_NEW: &[(&str, &str)] = &[
    ("src/lib.rs", "mod t1;\nmod t2;\n"),
    ("src/t1.rs", "fn keep() {}\n"),
    (
        "src/t2.rs",
        "//! The tests of the count.\n\nuse crate::t1::keep;\n\n#[test]\nfn new_test() {\n    let lib = setup(\"a\");\n    assert_eq!(lib.count(), 43);\n}\n\n#[test]\nfn other() {\n    keep();\n}\n",
    ),
];

#[test]
fn add_file_adds_the_parts_of_a_new_test_file_that_a_move_does_not_fill() {
    let tree = Tree {
        old: T_OLD,
        new: T_NEW,
        intent: "add file \"src/t2.rs\"\nfile \"src/lib.rs\" { add mod t2 }\nmove { fn old_test … } to file \"src/t2.rs\" {\n    rename fn old_test => new_test\n    replace { 42 } => { 43 }\n}\n",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(
        pairs.contains("moved and changed src/t1.rs:3-7 fn old_test -> src/t2.rs:5-9 fn new_test by 3,4,5"),
        "{pairs}"
    );
    assert!(pairs.contains("added - -> src/t2.rs:11-14 fn other by 1"), "{pairs}");
}

#[test]
fn add_file_does_not_hide_a_missing_edit_of_a_moved_function() {
    let (text, accepted) = Tree {
        old: T_OLD,
        new: T_NEW,
        intent: "add file \"src/t2.rs\"\nfile \"src/lib.rs\" { add mod t2 }\nmove { fn old_test … } to file \"src/t2.rs\" {\n    rename fn old_test => new_test\n}\n",
    }
    .check();
    assert!(!accepted, "{text}");
    assert!(text.contains("file \"src/t2.rs\" DIFFERS"), "{text}");
}

/// A function moves out of a file that goes; `remove file` takes the rest.
#[test]
fn remove_file_takes_the_rest_of_a_file_that_a_move_leaves() {
    let tree = Tree {
        old: &[
            ("src/lib.rs", "mod a;\nmod b;\n"),
            ("src/a.rs", "fn f() {\n    g(1);\n}\n\nfn h() {}\n"),
            ("src/b.rs", "fn k() {}\n"),
        ],
        new: &[("src/lib.rs", "mod b;\n"), ("src/b.rs", "fn k() {}\n\nfn f() {\n    g(2);\n}\n")],
        intent: "remove file \"src/a.rs\"\nfile \"src/lib.rs\" { remove mod a }\nfile \"src/a.rs\" { move { fn f … } to file \"src/b.rs\" { replace { 1 } => { 2 } } }\n",
    };
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(
        pairs.contains("moved and changed src/a.rs:1-3 fn f -> src/b.rs:3-5 fn f by 3,4"),
        "{pairs}"
    );
}

/// The arm `"check"` and its copy with a new name and a new argument.
const ARM_OLD: &str = "fn run(name: &str) -> u8 {\n    match name {\n        \"check\" => go(1),\n        _ => 0,\n    }\n}\n";
const ARM_NEW: &str =
    "fn run(name: &str) -> u8 {\n    match name {\n        \"check\" => go(1),\n        \"similar\" => go(2),\n        _ => 0,\n    }\n}\n";

fn lib(old: &'static str, new: &'static str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(Box::new([("src/lib.rs", old)])),
        new: Box::leak(Box::new([("src/lib.rs", new)])),
        intent,
    }
}

#[test]
fn a_copy_of_a_match_arm_with_edits_goes_after_the_arm() {
    let tree = lib(
        ARM_OLD,
        ARM_NEW,
        "copy { \"check\" => go(1) } {\n    replace { \"check\" } => { \"similar\" }\n    replace { 1 } => { 2 }\n}\n",
    );
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
    let pairs = tree.pairs();
    assert!(pairs.contains("copied"), "{pairs}");
}

#[test]
fn a_copy_with_a_missing_inner_edit_differs() {
    let (text, accepted) = lib(
        ARM_OLD,
        ARM_NEW,
        "copy { \"check\" => go(1) } { replace { \"check\" } => { \"similar\" } }\n",
    )
    .check();
    assert!(!accepted, "{text}");
}

#[test]
fn a_copy_of_a_field_takes_its_attributes() {
    let (text, accepted) = lib(
        "struct S {\n    #[serde(default)]\n    a: u8,\n    b: u16,\n}\n",
        "struct S {\n    #[serde(default)]\n    a: u8,\n    b: u16,\n    #[serde(default)]\n    c: u8,\n}\n",
        "copy { a: u8 } to after { b: u16 } { rename a => c }\n",
    )
    .check();
    assert!(accepted, "{text}");
}

#[test]
fn a_copy_of_a_run_of_statements_goes_before_its_anchor() {
    let (text, accepted) = lib(
        "fn f() {\n    let a = x(1);\n    a.go();\n    z();\n}\n",
        "fn f() {\n    let a = x(1);\n    a.go();\n    let b = x(2);\n    b.go();\n    z();\n}\n",
        "copy { let a = x(1); a.go(); } to before { z(); } {\n    rename a => b\n    replace { 1 } => { 2 }\n}\n",
    )
    .check();
    assert!(accepted, "{text}");
}

#[test]
fn a_copy_with_no_name_takes_whole_elements() {
    let (text, accepted) = lib("fn f() {\n    g(1 + 2);\n}\n", "fn f() {\n    g(1 + 2);\n}\n", "copy { 2 }\n").check();
    assert!(!accepted && text.contains("a copy with no name takes whole list elements"), "{text}");
    let (text, accepted) = lib(
        "fn f() {\n    g(1 + 2);\n}\n",
        "fn f() {\n    g(1 + 2, 3 + 2);\n}\n",
        "copy { 1 + 2 } { replace { 1 } => { 3 } }\n",
    )
    .check();
    assert!(accepted, "{text}");
    let (text, accepted) = lib("fn f() {\n    g(1, 2);\n}\n", "fn f() {\n    g(1, 1, 2);\n}\n", "copy { 1 }\n").check();
    assert!(accepted, "{text}");
}

/// `compare` becomes `check` and `verdict`: the first part stays under the new name, and the
/// rest goes into a new function, whose call takes its place.
const SPLIT_OLD: &str = "struct C;\n\nimpl C {\n    fn compare(&self) -> u8 {\n        let a = self.load();\n        let b = a + 1;\n        say(b);\n        b * 2\n    }\n}\n";
const SPLIT_NEW: &str = "struct C;\n\nimpl C {\n    fn check(&self) -> u8 {\n        let a = self.load();\n        self.verdict(a)\n    }\n\n    fn verdict(&self, a: u8) -> u8 {\n        let b = a + 1;\n        b * 2\n    }\n}\n";

#[test]
fn a_function_split_in_two_is_a_rename_and_an_extract() {
    let tree = lib(
        SPLIT_OLD,
        SPLIT_NEW,
        "rename fn compare => check\nin fn compare {\n    move { let b = a + 1; say(b); b * 2 } => { self.verdict(a) } to fn verdict in impl { C } { remove { say(b); } }\n}\n",
    );
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
}

/// `places` goes into a new function as a block of a match arm: the body moves into a hole of
/// the new code, and the rest of `places` goes.
const INTO_OLD: &str = "fn places(p: &P) -> String {\n    let a = p.x();\n    a.join(\";\")\n}\n\nfn compare(p: &P) -> String {\n    places(p)\n}\n";
const INTO_NEW: &str = "fn reason(k: u8, p: &P) -> String {\n    match k {\n        1 => {\n            let a = p.x();\n            a.join(\"; \")\n        }\n        _ => String::new(),\n    }\n}\n";

#[test]
fn a_function_body_that_goes_into_new_code_is_a_move_into_a_hole() {
    let tree = lib(
        INTO_OLD,
        INTO_NEW,
        "remove fn compare\nremove fn places\nadd { fn reason(k: u8, p: &P) -> String { match k { 1 => $body _ => String::new(), } } } {\n    move { { let a = p.x(); a.join(\";\") } } to $body { replace { \";\" } => { \"; \" } }\n}\n",
    );
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
}

/// `run` becomes `run` and `trees`: the skip logic goes into the new function with edits, and
/// the new `run` calls it in new code.
const RUN_OLD: &str = "struct C;\n\nimpl C {\n    fn run(&self) -> u8 {\n        let n = self.n;\n        let Some(r) = self.missing() else {\n            return self.compare(n);\n        };\n        say(r);\n        0\n    }\n}\n";
const RUN_NEW: &str = "struct C;\n\nimpl C {\n    fn run(&self) -> u8 {\n        let start = now();\n        self.trees().map_or(0, |t| self.check(t, start))\n    }\n\n    fn trees(&self) -> Option<u8> {\n        let Some(r) = self.missing() else {\n            return Some(1);\n        };\n        say(r);\n        None\n    }\n}\n";

#[test]
fn the_rest_of_a_split_function_goes_into_a_new_function_with_edits() {
    let tree = lib(
        RUN_OLD,
        RUN_NEW,
        "in fn run {\n    replace { let n = self.n; } => { let start = now(); }\n    move { let Some(r) = … 0 } => { self.trees().map_or(0, |t| self.check(t, start)) } to fn trees in impl { C } {\n        replace { self.compare(n) } => { Some(1) }\n        replace { 0 } => { None }\n    }\n}\n",
    );
    let (text, accepted) = tree.check();
    assert!(accepted, "{text}");
}

#[test]
fn remove_variant_and_remove_field_name_a_member_as_doc_and_rename_do() {
    let (text, accepted) = lib(
        "enum E {\n    /// One.\n    A,\n    B(u8),\n}\n\nstruct S {\n    f: u8,\n    g: u16,\n}\n",
        "enum E {\n    B(u8),\n}\n\nstruct S {\n    g: u16,\n}\n",
        "remove variant A\nremove field f in struct S\n",
    )
    .check();
    assert!(accepted, "{text}");
    let (text, accepted) = lib("enum E {\n    A,\n    B,\n}\n", "enum E {\n    A,\n    B,\n}\n", "remove variant A\n").check();
    assert!(!accepted && text.contains("the new tree still has variant `A`"), "{text}");
}

/// A scope after the name of `add` names the old impl, also as the last statement of a block.
#[test]
fn add_takes_scopes_after_its_name() {
    let (text, accepted) = lib(
        "struct A;\nstruct B;\n\nimpl A {\n    fn a(&self) {}\n}\n\nimpl B {\n    fn b(&self) {}\n}\n",
        "struct A;\nstruct B;\n\nimpl A {\n    fn a(&self) {}\n}\n\nimpl B {\n    fn b(&self) {}\n\n    fn c(&self) {}\n}\n",
        "step \"A new method.\" {\n    add fn c in impl { B }\n}\n",
    )
    .check();
    assert!(accepted, "{text}");
}
