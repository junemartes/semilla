//! The tests of part 5c: the check says "true" and accepts a file only where it is right.
//! Each test has the minimal pair of a wrong answer and the controls that stay accepted.

use crate::tests::Case;
use crate::tests_map::Tree;

/// One file in each tree, with an intent file: the pairs text.
fn pairs(old: &'static str, new: &'static str, intent: &'static str) -> String {
    Tree {
        old: Box::leak(vec![("src/lib.rs", old)].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", new)].into_boxed_slice()),
        intent,
    }
    .pairs()
}

const COPY_OLD: &str = "fn a() -> u8 {\n    g(1);\n    h(2)\n}\n";
const COPY_NEW: &str = "fn a() -> u8 {\n    g(5);\n    h(2)\n}\n\nfn b() -> u8 {\n    g(1);\n    h(3)\n}\n";

#[test]
fn an_inner_statement_of_a_copy_changes_the_copy_also_when_a_different_statement_changes_the_old_item() {
    let case = |intent| Case {
        old: COPY_OLD,
        new: COPY_NEW,
        intent,
    };
    case("replace { fn a() -> u8 { g(1); $..r } } => { fn a() -> u8 { g(5); $..r } }\ncopy fn a to b { replace { h(2) } => { h(3) } }").equal();
    case("replace { g(1); } => { g(5); }\ncopy fn a to b { replace { h(2) } => { h(3) } }").equal();
    case("in fn a { replace { g(1); } => { g(5); } }\ncopy fn a to b { replace { -> u8 { $..r h(2) } } => { -> u8 { $..r h(3) } } }").equal();
    case("in fn a { replace { g(1); } => { g(5); } }\ncopy fn a to b { replace { fn a() -> u8 { $..r h(2) } } => { fn a() -> u8 { $..r h(3) } } }")
        .not_equal("an inner statement replaces the name of the copy, so its new side must write the new name `b`");
    // Part 5m: a head replace with the new name on its new side is a form of the copy.
    case("in fn a { replace { g(1); } => { g(5); } }\ncopy fn a to b { replace { fn a() -> u8 { $..r h(2) } } => { fn b() -> u8 { $..r h(3) } } }")
        .equal();
}

#[test]
fn the_pairs_of_a_copy_pair_each_copied_child_with_its_old_child() {
    let text = pairs(
        COPY_OLD,
        COPY_NEW,
        "replace { g(1); } => { g(5); }\ncopy fn a to b { replace { h(2) } => { h(3) } }",
    );
    assert!(
        text.contains("changed src/lib.rs:2 fn a > stmt `g(1);` -> src/lib.rs:2 fn a > stmt `g(5);` by 1"),
        "{text}"
    );
    assert!(
        text.contains("copied src/lib.rs:2 fn a > stmt `g(1);` -> src/lib.rs:7 fn b > stmt `g(1);` by 2"),
        "{text}"
    );
    assert!(
        text.contains("changed src/lib.rs:3 fn a > expr `h(2)` -> src/lib.rs:8 fn b > expr `h(3)` by 3"),
        "{text}"
    );
    assert!(!text.lines().any(|line| line.trim_start().starts_with("moved")), "{text}");
}

#[test]
fn a_move_out_of_a_replaced_item_with_a_copy_of_that_item_puts_the_node_at_the_target() {
    let case = |intent| Case {
        old: "fn a() {\n    x();\n    y();\n}\n\nfn z() {\n    w();\n}\n",
        new: "fn a() {\n    q();\n}\n\nfn b() {\n    x();\n}\n\nfn z() {\n    w();\n    y();\n}\n",
        intent,
    };
    let (text, equal) = case("replace fn a\ncopy fn a to b { remove { y(); } }\nmove { y(); } to after { w(); }").check();
    assert!(equal, "{text}");
    assert!(
        // Part 5m: a move in one file takes its code out first, as a move to a different file.
        text.contains("move: true at \"src/lib.rs\" lines 3, 7\n"),
        "{text}"
    );
    case("replace { x(); y(); } => { q(); }\ncopy fn a to b { remove { y(); } }\nmove { y(); } to after { w(); }").equal();
    case("in fn a { replace { x(); } => { q(); } }\ncopy fn a to b { remove { y(); } }\nmove { y(); } to after { w(); }").equal();
}

const DOCS_OLD: &str = "/// A.\n/// B.\n/// C.\nfn a() {}\n";
const DOCS_NEW: &str = "/// A.\n/// B.\n/// C.\nfn a() {}\n\n/// A.\n/// B.\n/// D.\nfn b() {}\n";

#[test]
fn an_inner_replace_of_the_doc_of_a_copy_with_equal_lines_is_coarse() {
    let case = |intent| Case {
        old: DOCS_OLD,
        new: DOCS_NEW,
        intent,
    };
    case("copy fn a to b {\n    replace { /// A.\n    /// B.\n    /// C.\n    } => { /// A.\n    /// B.\n    /// D.\n    }\n}")
        .not_equal("COARSE: it pairs 3 old element(s)");
    case("copy fn a to b {\n    replace { /// C.\n    } => { /// D.\n    }\n}").equal();
    case("copy fn a to b { text \"C.\" => \"D.\" }").equal();
    let text = pairs(DOCS_OLD, DOCS_NEW, "copy fn a to b { text \"C.\" => \"D.\" }");
    assert!(
        text.contains("copied src/lib.rs:1 fn a > doc `/// A.` -> src/lib.rs:6 fn b > doc `/// A.` by 1"),
        "{text}"
    );
    assert!(
        text.contains("changed src/lib.rs:3 fn a > doc `/// C.` -> src/lib.rs:8 fn b > doc `/// D.` by 2"),
        "{text}"
    );
}

#[test]
fn a_text_edit_that_writes_an_equal_line_again_is_coarse_and_adds_no_empty_line() {
    let case = |intent| Case {
        old: "/// A.\nfn a() {}\n",
        new: "/// A.\n///\n/// B.\nfn a() {}\n",
        intent,
    };
    let (text, equal) = case("text \"A.\" => \"A.\\n///\\n/// B.\"").check();
    assert!(!equal, "{text}");
    assert!(
        text.contains("COARSE") && text.contains("keep: old line 1 = new line 1: `/// A.`") && text.contains("doc fn a"),
        "{text}"
    );
    assert!(!text.contains("DIFFERS"), "{text}");
    case("doc fn a").equal();
    case("add { ///\n/// B.\n} after { /// A.\n}").equal();
    Case {
        old: "/// A.\nfn a() {}\n",
        new: "/// C.\nfn a() {}\n",
        intent: "text \"A.\" => \"C.\"",
    }
    .equal();
}

const RUNS_OLD: &str = "/// A.\n///\n/// B.\n/// C.\n/// D.\nfn f() {}\n";
const RUNS_NEW: &str = "/// A.\n/// B.\n/// C.\n///\n/// E.\nfn f() {}\n";

#[test]
fn a_unit_of_one_statement_never_crosses_a_kept_element() {
    let case = |intent| Case {
        old: RUNS_OLD,
        new: RUNS_NEW,
        intent,
    };
    case("doc fn f").equal();
    case("in fn f {\n    remove { ///\n    }\n    replace { /// D.\n    } => { ///\n    /// E.\n    }\n}").equal();
    case("replace { /// C.\n/// D.\n} => { /// C.\n///\n/// E.\n}\nreplace { /// A.\n///\n} => { /// A.\n}")
        .not_equal("keep: old line 4 = new line 3: `/// C.`");
}

#[test]
fn a_site_that_a_different_statement_replaces_is_no_site_of_a_rewrite() {
    let case = |intent| Case {
        old: "fn a() {\n    g(1);\n}\n\nfn b() {\n    g(1);\n}\n\nfn c() {\n    g(1);\n}\n",
        new: "fn a() {\n    g(2);\n}\n\nfn b() {\n    h();\n}\n\nfn c() {\n    g(2);\n}\n",
        intent,
    };
    let (text, equal) = case("rewrite { g(1) } => { g(2) }\nreplace fn b").check();
    assert!(equal, "{text}");
    assert!(
        text.contains("rewrite: true at \"src/lib.rs\" lines 2, 10\n    note: no effect at \"src/lib.rs\" line 6: the code there is removed or replaced by statement 2"),
        "{text}"
    );
    case("rewrite { g(1) } => { g(2) } except in fn b\nreplace fn b").equal();
    case("replace fn b\nin fn b { rewrite { g(1) } => { g(2) } }\nrewrite { g(1) } => { g(2) } except in fn b")
        .not_equal("rewrite: FALSE: no site has an effect");
}

#[test]
fn a_result_that_does_not_parse_names_each_statement_that_meets_there() {
    let case = |intent| Case {
        old: "fn f() {\n    g();\n}\n",
        new: "fn f() {\n    g();\n    h();\n}\n",
        intent,
    };
    case("add { h(); }\nreplace { g(); } => { g() }").not_equal("replace: FALSE: its result does not parse at result line 2: expected SEMICOLON; the result line is `g()   h();`; the edits of statement 1 meet there too");
    case("add { h(); }").equal();
    case("add { h(); } after { g(); }").equal();
}

#[test]
fn an_added_attribute_of_an_item_with_no_attribute_goes_above_the_item_head() {
    let case = |old, new, intent| Case { old, new, intent };
    case("fn f() {}\n\nfn g() {}\n", "#[cold]\nfn f() {}\n\nfn g() {}\n", "add { #[cold] }").equal();
    case("/// A.\nfn f() {}\n", "/// B.\n#[inline]\nfn f() {}\n", "doc fn f\nadd { #[inline] }").equal();
    case("/// A.\nfn f() {}\n", "#[inline]\n/// A.\nfn f() {}\n", "add { #[inline] }").equal();
    case("#[inline]\nfn f() {}\n", "#[inline]\n#[cold]\nfn f() {}\n", "add { #[cold] }").equal();
    case(
        "impl A {\n    fn two() {}\n}\n\nfn four() {}\n",
        "impl B {\n    #[cold]\n    fn two() {}\n}\n\nfn five() {}\n",
        "add { #[cold] }\nreplace { impl A } => { impl B }\nreplace { fn four } => { fn five }",
    )
    .equal();
}

#[test]
fn an_inner_rewrite_of_a_move_that_writes_the_old_element_again_is_coarse() {
    let case = |intent| Case {
        old: "fn a() {\n    x();\n    y();\n}\n",
        new: "fn a() {\n    y();\n    w();\n    v();\n    x();\n}\n",
        intent,
    };
    case("move { x(); } to after { y(); } { rewrite { x(); } => { w(); v(); x(); } }").not_equal("keep: old line 2 = new line 5: `x();`");
    case("move { x(); } to after { y(); } { replace { x(); } => { w(); v(); x(); } }").not_equal("keep: old line 2 = new line 5: `x();`");
    case("move { x(); } to after { y(); }\nadd { w(); v(); }").equal();
}

#[test]
fn an_inner_add_of_a_move_finds_its_place_in_the_new_node_of_the_move() {
    Case {
        old: "fn a() {\n    x();\n}\n\nfn z() {}\n",
        new: "fn z() {}\n\nfn a() {\n    w();\n    v();\n    x();\n}\n",
        intent: "move { fn a … } to after { fn z() {} } { add { w(); v(); } }",
    }
    .equal();
    let tree = |intent| Tree {
        old: &[(
            "src/lib.rs",
            "impl A {\n    fn i(&self) -> usize { 0 }\n}\n\nimpl B {\n    fn i(&self) -> usize { 0 }\n}\n",
        )],
        new: &[
            ("src/lib.rs", "impl A {\n    fn i(&self) -> usize { 0 }\n}\n"),
            (
                "src/b.rs",
                "impl B {\n    fn i(&self) -> usize { 0 }\n\n    fn j(&self) -> usize { 1 }\n}\n",
            ),
        ],
        intent,
    };
    let (text, equal) = tree("move { impl B … } to file \"src/b.rs\" at end { add fn j }").check();
    assert!(equal, "{text}");
    let (text, equal) = tree("move { impl B … } to file \"src/b.rs\" at end { add { fn j … } }").check();
    assert!(equal, "{text}");
    let (text, equal) = tree("move { impl B … } to file \"src/b.rs\" at end { add fn k }").check();
    assert!(!equal && text.contains("add: FALSE"), "{text}");
}

#[test]
fn a_removed_and_an_added_item_with_equal_tokens_are_a_move_only_where_a_form_says_it() {
    let case = |intent| Case {
        old: "trait A {\n    fn f();\n    fn g(&self, x: u8) -> u8;\n}\n",
        new: "trait A {\n    fn f();\n}\n\ntrait B {\n    fn g(&self, x: u8) -> u8;\n}\n",
        intent,
    };
    case("add trait B\nin trait A { remove fn g }")
        .not_equal("a finer form (the check accepts it in place of statement 2):\n        move fn g to trait B");
    case("add trait B\nin trait A { move fn g to trait B }").equal();
    // Part 5l: an item of fewer than `MOVED_RUN_TOKENS` tokens under a different parent occurs
    // by chance; a writer can still say its move.
    let small = |intent| Case {
        old: "trait A {\n    fn f();\n    fn g();\n}\n",
        new: "trait A {\n    fn f();\n}\n\ntrait B {\n    fn g();\n}\n",
        intent,
    };
    small("add trait B\nin trait A { remove fn g }").equal();
    small("add trait B\nin trait A { move fn g to trait B }").equal();
    Case {
        old: "trait A {\n    fn f();\n    fn g();\n}\n",
        new: "trait A {\n    fn f();\n}\n\ntrait B {\n    fn h();\n}\n",
        intent: "add trait B\nin trait A { remove fn g }",
    }
    .equal();
    // A `use` line of 10 tokens or more: a shorter one occurs by chance (part 5l).
    let tree = |intent| Tree {
        old: &[("src/lib.rs", "use core::fmt::{Debug, Display};\n\nfn a() {}\n\nstruct Gauge;\n")],
        new: &[
            ("src/lib.rs", "mod depot;\n\nstruct Gauge;\n"),
            ("src/depot.rs", "use crate::Gauge;\nuse core::fmt::{Debug, Display};\n\nfn a() {}\n"),
        ],
        intent,
    };
    let (text, equal) = tree(
        "file \"src/lib.rs\" { add { mod depot; } move { use core::fmt::{Debug, Display}; fn a() {} } to file \"src/depot.rs\" at end { rewrite { use core::fmt::{Debug, Display}; } => { use crate::Gauge; use core::fmt::{Debug, Display}; } } }",
    )
    .check();
    assert!(
        !equal && text.contains("keep: old line 1 = new line 2: `use core::fmt::{Debug, …`"),
        "{text}"
    );
    let (text, equal) = tree(
        "file \"src/lib.rs\" { add { mod depot; } move { use core::fmt::{Debug, Display}; fn a() {} } to file \"src/depot.rs\" at end }\nfile \"src/depot.rs\" { add { use crate::Gauge; } }",
    )
    .check();
    assert!(equal, "{text}");
}
