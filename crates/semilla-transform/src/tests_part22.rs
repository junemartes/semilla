//! The tests of new code before a hole, of the blame of a parse error, and of the comment of an
//! added node.

use crate::tests::Case;

const LOOP_OLD: &str = "fn f() {\n    let again = |x: u8| {\n        g(x);\n        h(x);\n    };\n    again(1);\n    again(2);\n}\n";

/// The NEW text of a `replace` with new code `…` directly before a hole of the old side.
const LOOP_INTENT: &str = "in fn f { replace { let again = |x: u8| { $..undo }; … again(2); } => { let cases = …; for x in cases { … $..undo } } }";

#[test]
fn new_code_before_a_hole_takes_the_new_code_up_to_the_image_of_the_hole() {
    let new = "fn f() {\n    let cases = [1, 2];\n    for x in cases {\n        w(x);\n        v(x);\n        g(x);\n        h(x);\n    }\n}\n";
    Case {
        old: LOOP_OLD,
        new,
        intent: LOOP_INTENT,
    }
    .refused("HOLE: a hole of the statement holds code that changes");
    // Control: the new code before the hole is empty.
    let new = "fn f() {\n    let cases = [1, 2];\n    for x in cases {\n        g(x);\n        h(x);\n    }\n}\n";
    Case {
        old: LOOP_OLD,
        new,
        intent: LOOP_INTENT,
    }
    .refused("HOLE: a hole of the statement holds code that changes");
    // Control: new code after the hole.
    let new = "fn f() {\n    let cases = [1, 2];\n    for x in cases {\n        g(x);\n        h(x);\n        w(x);\n    }\n}\n";
    let intent = "in fn f { replace { let again = |x: u8| { $..undo }; … again(2); } => { let cases = …; for x in cases { $..undo … } } }";
    Case { old: LOOP_OLD, new, intent }.refused("HOLE: a hole of the statement holds code that changes");
}

const FILES_OLD: &str = "pub struct Files;\n\npub fn run(n: u8) -> Vec<u8> {\n    let a = n + 1;\n    let v = { vec![a] };\n    v\n}\n";
const FILES_NEW: &str = "pub struct Files;\n\nimpl Files {\n    fn list(a: u8) -> Vec<u8> {\n        let v = {\n            let mut files = vec![a];\n            files\n        };\n        v\n    }\n}\n\npub fn run(n: u8) -> Vec<u8> {\n    let a = n + 1;\n    Files::list(a)\n}\n";

/// An extract into an added impl with an inner statement whose NEW text is `inner`.
fn extract(inner: &str) -> &'static str {
    let text = format!("add impl {{ Files }}\nmove {{ let v = …; v }} => {{ Files::list(a) }} to fn list in impl {{ Files }} {{\n    {inner}\n}}\n");
    Box::leak(text.into_boxed_str())
}

#[test]
fn a_parse_error_in_moved_code_blames_the_statement_whose_text_makes_it() {
    let intent = extract("replace { { $e } } => { { let mut files = $e; files + } }");
    let (text, accepted) = Case {
        old: FILES_OLD,
        new: FILES_NEW,
        intent,
    }
    .check();
    assert!(!accepted, "{text}");
    assert!(
        text.contains("statement 3 (intent line 3) replace: FALSE: its result does not parse"),
        "{text}"
    );
    assert!(text.contains("statement 1 (intent line 1) add: true"), "{text}");
    // Control: the right inner statement.
    Case {
        old: FILES_OLD,
        new: FILES_NEW,
        intent: extract("replace { { $e } } => { { let mut files = $e; files } }"),
    }
    .equal();
    // Control: an error in the text of the statement that takes the code in blames it.
    let intent = "add impl { Files }\nmove { let v = …; v } => { Files::list(a) + } to fn list in impl { Files } {\n    replace { { $e } } => { { let mut files = $e; files } }\n}\n";
    Case {
        old: FILES_OLD,
        new: FILES_NEW,
        intent,
    }
    .not_equal("statement 2 (intent line 2) move: FALSE: its result does not parse");
}

#[test]
fn a_parse_error_in_code_moved_from_a_different_file_blames_its_statement() {
    let tree = |intent: &'static str| crate::tests_map::Tree {
        old: Box::leak(
            vec![
                ("src/a.rs", "pub fn a() -> u8 {\n    let x = { 1 };\n    x\n}\n"),
                ("src/b.rs", "pub fn b() {}\n"),
            ]
            .into_boxed_slice(),
        ),
        new: Box::leak(
            vec![
                ("src/a.rs", ""),
                ("src/b.rs", "pub fn b() {}\n\npub fn a() -> u8 {\n    let x = { 2 };\n    x\n}\n"),
            ]
            .into_boxed_slice(),
        ),
        intent,
    };
    let (text, accepted) =
        tree("move { pub fn a … } to file \"src/b.rs\" after { pub fn b() {} } {\n    replace { { 1 } } => { { 2 + } }\n}\n").check();
    assert!(
        !accepted && text.contains("statement 2 (intent line 2) replace: FALSE: its result does not parse"),
        "{text}"
    );
    assert!(text.contains("statement 1 (intent line 1) move: true"), "{text}");
    // Control: the right inner statement.
    tree("move { pub fn a … } to file \"src/b.rs\" after { pub fn b() {} } {\n    replace { { 1 } } => { { 2 } }\n}\n").equal();
}

#[test]
fn a_documented_macro_entry_needs_its_docs_and_position() {
    let old = "codes! {\n    /// A.\n    (1, A);\n    /// B.\n    (3, B);\n}\nfn after() {}\n";
    let new = "codes! {\n    /// A.\n    (1, A);\n    /// C.\n    (2, C);\n    /// B.\n    (3, B);\n}\nfn after() {}\n";
    Case {
        old,
        new,
        intent: "add { (2, C); }",
    }
    .not_equal("give it with");
    Case {
        old,
        new,
        intent: "add { /// C.\n (2, C); } before { /// B.\n (3, B); }",
    }
    .equal();
}

#[test]
fn an_added_node_under_the_end_comment_of_the_element_before_takes_no_copy_of_it() {
    let old = "fn f() {\n    a(); // C\n    b();\n}\n";
    let new = "fn f() {\n    a();\n    // C\n    x();\n    b();\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { add { x(); } }",
    }
    .equal();
    // Control: the element before goes away with its comment, so the added node takes its own.
    let new = "fn f() {\n    // C\n    wide_call(7, 8);\n    b();\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { remove { a(); } add { wide_call(7, 8); } }",
    }
    .equal();
    // Control: the new tree has the comment two times.
    let new = "fn f() {\n    a(); // C\n    // C\n    x();\n    b();\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { add { x(); } }",
    }
    .equal();
    // Control: the comment above the next old node (part 18).
    let old = "fn f() {\n    a();\n    // C\n    b();\n}\n";
    Case {
        old,
        new: "fn f() {\n    a();\n    // C\n    x();\n    b();\n}\n",
        intent: "in fn f { add { x(); } }",
    }
    .equal();
}

const CHAIN_OLD: &str = "fn f(a: &str, b: bool) -> bool {\n    a.contains(\"x\") && b && a.len() > 2\n}\n";

#[test]
fn a_pattern_with_an_end_run_fits_the_whole_chain_of_its_operator() {
    let new = "fn f(a: &str, b: bool) -> bool {\n    (a.contains(\"y\") && b && a.len() > 2)\n}\n";
    Case {
        old: CHAIN_OLD,
        new,
        intent: "replace { a.contains(\"x\") && … } => { (a.contains(\"y\") && …) }",
    }
    .equal();
    // Control: a pattern with no run names the part of the chain.
    let new = "fn f(a: &str, b: bool) -> bool {\n    c && a.len() > 2\n}\n";
    Case {
        old: CHAIN_OLD,
        new,
        intent: "replace { a.contains(\"x\") && b } => { c }",
    }
    .equal();
    // Control: a chain of a different operator around it is no chain of `&&`.
    let old = "fn f(a: &str, b: bool) -> bool {\n    b || a.contains(\"x\") && b\n}\n";
    let new = "fn f(a: &str, b: bool) -> bool {\n    b || (a.is_empty() && b)\n}\n";
    Case {
        old,
        new,
        intent: "replace { a.contains(\"x\") && … } => { (a.is_empty() && …) }",
    }
    .equal();
}

#[test]
fn the_anchor_decides_the_site_of_an_add_that_fits_two_new_statements() {
    let old = "fn f() {\n    a();\n    c();\n}\n";
    let new = "fn f() {\n    let y = g(1);\n    a();\n    let y = g(2);\n    c();\n}\n";
    Case {
        old,
        new,
        intent: "in fn f { add { let y = … } before { c(); } }\nin fn f { add { let y = g(1); } before { a(); } }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "in fn f { add { let y = … } after { a(); } }\nin fn f { add { let y = g(1); } before { a(); } }",
    }
    .equal();
    // Control: with no anchor, an `add` applies at each site.
    Case {
        old,
        new,
        intent: "in fn f { add { let y = … } }",
    }
    .equal();
}

const WORDS_OLD: &str = "fn f(s: &mut S, next: u8) -> Option<()> {\n    let a = s.word(next, \"to\")?;\n    if a {\n        s.scoped(s.word(next, \"to\")?)?;\n    }\n    s.word(next, \"to\")?;\n    Some(())\n}\n";
const WORDS_NEW: &str = "fn f(s: &mut S, next: u8) -> Option<()> {\n    let a = s.word(next, \"to\")?;\n    if a {\n        let to = s.word(next, \"to\")?;\n        s.scoped(to)?;\n    }\n    s.word(next, \"to\")?;\n    Some(())\n}\n";

#[test]
fn a_hole_with_the_name_of_the_new_local_names_one_site_of_a_move_into_a_let() {
    Case {
        old: WORDS_OLD,
        new: WORDS_NEW,
        intent: "in fn f { move { s.scoped($to) } => { s.scoped(to) } to let to }",
    }
    .equal();
    // Control: the bare expression fits each of its three sites.
    Case {
        old: WORDS_OLD,
        new: WORDS_NEW,
        intent: "in fn f { move { s.word(next, \"to\")? } => { to } to let to }",
    }
    .not_equal("DIFFERS");
    // Control: a hole with a different name is a hole of the site, and the whole site moves.
    let new = "fn f(s: &mut S, next: u8) -> Option<()> {\n    let a = s.word(next, \"to\")?;\n    if a {\n        let to = s.scoped(s.word(next, \"to\")?);\n        to?;\n    }\n    s.word(next, \"to\")?;\n    Some(())\n}\n";
    Case {
        old: WORDS_OLD,
        new,
        intent: "in fn f { move { s.scoped($e) } => { to } to let to }",
    }
    .equal();
}

#[test]
fn add_by_name_in_a_scope_of_two_files_adds_the_one_item_of_each_file() {
    let tree = |b_new: &'static str, intent: &'static str| crate::tests_map::Tree {
        old: Box::leak(vec![("src/a.rs", "pub fn a() {}\n"), ("src/b.rs", "pub fn b() {}\n")].into_boxed_slice()),
        new: Box::leak(vec![("src/a.rs", "pub fn a() {}\n\nfn measured() {}\n"), ("src/b.rs", b_new)].into_boxed_slice()),
        intent,
    };
    tree(
        "pub fn b() {}\n\nfn measured() {}\n",
        "file \"src/a.rs\", \"src/b.rs\" { add fn measured }",
    )
    .equal();
    // Control: a file with two items of the name needs a narrower scope.
    let (text, accepted) = tree(
        "pub fn b() {}\n\nfn measured() {}\n\nmod m {\n    fn measured() {}\n}\n",
        "file \"src/a.rs\", \"src/b.rs\" { add fn measured }",
    )
    .check();
    assert!(
        !accepted && text.contains("the new tree has 2 items `fn measured` in the scope"),
        "{text}"
    );
    // Control: one file of the scope with no new item of the name.
    crate::tests_map::Tree {
        old: Box::leak(vec![("src/a.rs", "pub fn a() {}\n"), ("src/b.rs", "pub fn b() {}\n")].into_boxed_slice()),
        new: Box::leak(vec![("src/a.rs", "pub fn a() {}\n\nfn measured() {}\n"), ("src/b.rs", "pub fn b() {}\n")].into_boxed_slice()),
        intent: "file \"src/a.rs\", \"src/b.rs\" { add fn measured }",
    }
    .equal();
}
