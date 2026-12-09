//! The tests of an `add` whose new node equals a neighbor that stays, of a scope that names
//! the impl block of a renamed type, of the inner statements of a copy, of the comment above
//! the new `let` of a move, and of a doc line that moves to the next item.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::{Mapping, Verdict};

/// Two trees with one file `src/lib.rs`.
struct Lib {
    old: Files,
    new: Files,
}

impl Lib {
    fn of(old: &str, new: &str) -> Lib {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    fn verdict<'a>(&'a self, text: &'a str) -> Verdict<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
        .check()
    }

    /// The report of a file that the check must accept.
    fn accepted(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.accepted(), "{}", verdict.report());
        verdict.report().to_string()
    }

    /// The text of the pairs of a file that the check must accept.
    fn pairs(&self, text: &str) -> String {
        let verdict = self.verdict(text);
        assert!(verdict.accepted(), "{}", verdict.report());
        verdict.pairs_text().unwrap_or_default()
    }

    /// The report of a check.
    fn report(&self, text: &str) -> String {
        self.verdict(text).report().to_string()
    }
}

const TUPLE_OLD: &str = "fn f() -> (u8, u8, u8, u8) {
    (1, 2, 3, 4)
}

fn x() {
    let (mut a, b, _) = f();
    a += b;
}
";

#[test]
fn an_add_whose_node_equals_a_neighbor_that_stays_names_its_place() {
    let lib = Lib::of(TUPLE_OLD, &TUPLE_OLD.replace("(mut a, b, _)", "(mut a, b, _, _)"));
    let report = lib.report("in fn x { add { _ } }");
    assert!(
        report.contains("fits 2 elements of one list at new line 6, and only 1 of them is new"),
        "{report}"
    );
    assert!(!report.contains("add: true"), "{report}");
    lib.accepted("in fn x { add { _ } after { _ } }");
}

#[test]
fn an_add_of_two_equal_nodes_that_are_both_new_takes_each_site() {
    let old = "fn f() -> (u8, u8, u8, u8) {\n    (1, 2, 3, 4)\n}\n\nfn x() {\n    let (a, b) = (1, 2);\n    let c = a + b;\n}\n";
    let lib = Lib::of(old, &old.replace("let (a, b) = (1, 2);", "let (a, b, _, _) = f();"));
    let report = lib.accepted("in fn x { replace { (1, 2) } => { f() } add { _ } }");
    assert!(report.contains("add: true at \"src/lib.rs\" lines 6, 6"), "{report}");
}

#[test]
fn an_add_of_one_node_in_two_lists_takes_each_site() {
    let lib = Lib::of(
        "fn g(a: u8, b: u8) {}\nfn x() {\n    g(1);\n    g(2);\n}\n",
        "fn g(a: u8, b: u8) {}\nfn x() {\n    g(1, 0);\n    g(2, 0);\n}\n",
    );
    let report = lib.accepted("in fn x { add { 0 } }");
    assert!(report.contains("add: true at \"src/lib.rs\" lines 3, 4"), "{report}");
}

const RENAMED_OLD: &str = "pub struct StepDiff<'a> {
    a: &'a u8,
}

impl StepDiff<'_> {
    fn old_one(&self) -> u8 {
        1
    }

    fn pair_calls(&self, x: u8) -> u8 {
        x + *self.a
    }
}
";

const RENAMED_NEW: &str = "pub struct CallMap<'a> {
    a: &'a u8,
}

impl CallMap<'_> {
    /// The calls.
    fn pair_calls(&self, x: u8) -> u8 {
        x + *self.a
    }

    fn placeless(x: u8) -> u8 {
        x + 1
    }

    fn partner(&self) -> u8 {
        2
    }
}
";

#[test]
fn a_scope_names_the_impl_block_of_a_renamed_type_by_its_old_header() {
    let lib = Lib::of(RENAMED_OLD, RENAMED_NEW);
    lib.accepted(
        "rename struct StepDiff => CallMap
        in impl { StepDiff<'_> } {
            remove fn old_one
            add fn partner
            doc fn pair_calls
            copy fn pair_calls to placeless { remove { &self } replace { *self.a } => { 1 } }
        }",
    );
    let report = lib.report(
        "rename struct StepDiff => CallMap
        in impl { CallMap<'_> } { remove fn old_one }",
    );
    assert!(
        report.contains("a scope names the old impl block by its old header, `impl { StepDiff<'_> }`"),
        "{report}"
    );
}

#[test]
fn the_inner_statements_of_a_copy_with_a_target_scope_change_the_copy() {
    let lib = Lib::of(RENAMED_OLD, RENAMED_NEW);
    lib.accepted(
        "rename struct StepDiff => CallMap
        remove fn old_one in impl { StepDiff<'_> }
        add fn partner
        doc fn pair_calls in impl { StepDiff<'_> }
        copy fn pair_calls in impl { StepDiff<'_> } to placeless in impl { CallMap<'_> } { remove { &self } replace { *self.a } => { 1 } }",
    );
    let report = lib.report(
        "rename struct StepDiff => CallMap
        copy fn pair_calls in impl { StepDiff<'_> } to placeless in impl { StepDiff<'_> } { remove { &self } }",
    );
    assert!(
        report.contains("a target scope names the new tree: `impl { StepDiff<'_> }` is the old name, write `in impl { CallMap<'_> }`"),
        "{report}"
    );
}

#[test]
fn a_scope_names_a_trait_impl_of_a_renamed_type() {
    let lib = Lib::of(
        "pub struct Gauge;\n\nimpl Clone for Gauge {\n    fn clone(&self) -> Self {\n        Gauge\n    }\n}\n",
        "pub struct Meter;\n\nimpl Clone for Meter {\n    fn clone(&self) -> Self {\n        Meter\n    }\n\n    fn clone_from(&mut self, _s: &Self) {}\n}\n",
    );
    lib.accepted(
        "rename struct Gauge => Meter
        in impl { Clone for Gauge } { add fn clone_from }",
    );
}

#[test]
fn an_in_entry_on_the_line_after_a_copy_is_no_scope_of_its_target() {
    let lib = Lib::of(
        "fn a() -> u8 {\n    1\n}\n\nfn x() -> u8 {\n    2\n}\n",
        "fn a() -> u8 {\n    1\n}\n\nfn b() -> u8 {\n    1\n}\n\nfn x() -> u8 {\n    3\n}\n",
    );
    lib.accepted(
        "copy fn a to b
        in fn x { replace { 2 } => { 3 } }",
    );
}

const LET_OLD: &str = "fn g(x: u8) -> u8 {
    x
}

fn f(a: u8) -> u8 {
    let b = 1;
    g(a + 1) + b
}
";

const LET_NEW: &str = "fn g(x: u8) -> u8 {
    x
}

fn f(a: u8) -> u8 {
    let b = 1;
    // The next value.
    let c = a + 1;
    g(c) + b
}
";

#[test]
fn the_new_let_of_a_move_takes_the_plain_comment_above_it() {
    let lib = Lib::of(LET_OLD, LET_NEW);
    lib.accepted("in fn f { move { a + 1 } => { c } to let c }");
    lib.accepted("in fn f { move { a + 1 } => { c } to let c before { g(a + 1) + b } }");
    lib.accepted("in fn f { move { a + 1 } => { c } to let c after { let b = 1; } }");
}

#[test]
fn the_new_let_of_a_move_goes_under_the_comment_of_the_old_statement_that_the_new_tree_keeps() {
    let old = LET_OLD.replace("    g(a + 1) + b", "    // The sum.\n    g(a + 1) + b");
    let new = LET_NEW.replace("    // The next value.\n", "    // The sum.\n");
    let lib = Lib::of(&old, &new);
    lib.accepted("in fn f { move { a + 1 } => { c } to let c }");
}

#[test]
fn a_file_that_differs_only_in_a_plain_comment_names_the_nearest_statement() {
    let lib = Lib::of(
        "fn f() {\n    a();\n}\n\nfn h() {\n    a();\n}\n",
        "fn f() {\n    // Note.\n    a();\n    b();\n}\n\nfn h() {\n    a();\n}\n",
    );
    let report = lib.report("in fn f { add { b(); } }");
    assert!(report.contains("a plain comment differs"), "{report}");
    assert!(
        report.contains("(the nearest statement that writes or carries code there: statement 1)"),
        "{report}"
    );
}

#[test]
fn a_doc_line_that_moves_to_the_next_item_is_a_moved_comment() {
    let lib = Lib::of(
        "/// The note.\npub fn a() {}\n\npub fn b() {}\n",
        "pub fn a() {}\n\n/// The note.\npub fn b() {}\n",
    );
    let pairs = lib.pairs("move comment \"The note.\" to before { pub fn b() {} }");
    assert!(
        pairs.contains("moved src/lib.rs:1 fn a > doc `/// The note.` -> src/lib.rs:3 fn b > doc `/// The note.` by 1"),
        "{pairs}"
    );
    let lib = Lib::of(
        "/// The note.\npub fn a() {}\n\npub fn b() {}\n",
        "pub fn a() {}\n\n/// The remark.\npub fn b() {}\n",
    );
    lib.accepted("move comment \"The note.\" to before { pub fn b() {} } { text \"note\" => \"remark\" }");
}

#[test]
fn a_move_comment_whose_text_two_docs_hold_names_the_count() {
    let lib = Lib::of(
        "/// The note.\npub fn a() {}\n\n/// The note.\npub fn c() {}\n\npub fn b() {}\n",
        "pub fn a() {}\n\n/// The note.\npub fn c() {}\n\n/// The note.\npub fn b() {}\n",
    );
    let report = lib.report("move comment \"The note.\" to before { pub fn b() {} }");
    assert!(
        report.contains(
            "2 plain comments or runs of doc lines hold the text \"The note.\" at \"src/lib.rs\" line 1, \"src/lib.rs\" line 4; one is needed"
        ),
        "{report}"
    );
}

#[test]
fn an_add_with_no_anchor_whose_result_does_not_parse_names_its_place() {
    let lib = Lib::of(
        "fn f(a: Option<u8>) -> Result<(), String> {\n    let z = 0;\n    a.map_or(Ok(()), |_| Err(String::new()))\n}\n",
        "fn f(a: Option<u8>) -> Result<(), String> {\n    let z = 0;\n    a.map_or(Ok(()), |_| Err(String::new()))?;\n    let b = z + 1;\n    (b > 0).then_some(()).ok_or_else(String::new)\n}\n",
    );
    let report = lib.report(
        "in fn f {
            rewrite { $e.map_or($a, $f) } => { $e.map_or($a, $f)?; }
            add { let b = z + 1; … (b > 0).then_some(()).ok_or_else(String::new) }
        }",
    );
    assert!(
        report.contains("its result does not parse") && report.contains("with no anchor, the node goes after the old partner of its neighbor"),
        "{report}"
    );
    lib.accepted(
        "in fn f {
            rewrite { $e.map_or($a, $f) } => { $e.map_or($a, $f)?; }
            add { let b = z + 1; … (b > 0).then_some(()).ok_or_else(String::new) } after { a.map_or(Ok(()), |_| Err(String::new())) }
        }",
    );
}

#[test]
fn a_line_of_the_new_text_of_a_text_statement_is_the_text_of_the_comment_line() {
    let lib = Lib::of(
        "//! The crate.\n//! One line.\n\npub fn a() {}\n",
        "//! The crate.\n//! One line.\n//!   diff\n\npub fn a() {}\n",
    );
    for intent in [
        "text \"One line.\" => \"One line.\\n//!   diff\"",
        "text \"One line.\" => \"One line.\\n  diff\"",
        "text \"The crate.\\nOne line.\" => \"The crate.\\nOne line.\\n//!   diff\"",
    ] {
        let report = lib.report(intent);
        assert!(report.contains("1 statements, 0 false") && !report.contains("DIFFERS"), "{report}");
    }
}

#[test]
fn a_copy_into_another_file_keeps_its_source_and_carries_only_its_inner_edits() {
    let tree = crate::tests_map::Tree {
        old: &[("a.rs", "mod tests { fn scale(x: usize) -> usize { x * 2 } }")],
        new: &[
            ("a.rs", "mod tests { fn scale(x: usize) -> usize { x * 3 } }"),
            ("b.rs", "fn triple(x: usize) -> usize { x + 4 }\nfn other() {}"),
        ],
        intent: "add file \"b.rs\"\nfile \"a.rs\" {\ncopy fn scale in mod tests to triple in file \"b.rs\" { replace { x * 2 } => { x + 4 } }\nin fn scale { replace { 2 } => { 3 } }\n}",
    };
    tree.equal();
    let pairs = tree.pairs();
    assert!(
        pairs.contains("copied and changed a.rs:1 mod tests > fn scale -> b.rs:1 fn triple"),
        "{pairs}"
    );
}

#[test]
fn two_files_can_copy_the_same_source_under_its_original_name() {
    let tree = crate::tests_map::Tree {
        old: &[("a.rs", "fn one() -> u8 { 1 }"), ("b.rs", "fn two() {}")],
        new: &[
            ("a.rs", "fn one() -> u8 { 1 }"),
            ("b.rs", "fn two() {}\nfn one() -> u8 { 1 }"),
            ("c.rs", "fn one() -> u8 { 1 }"),
        ],
        intent: "file \"a.rs\" {\ncopy fn one to one in file \"b.rs\"\ncopy fn one to one in file \"c.rs\"\n}",
    };
    tree.equal();
    let pairs = tree.pairs();
    for file in ["b.rs:2", "c.rs:1"] {
        assert!(pairs.contains(&format!("copied a.rs:1 fn one -> {file} fn one")), "{pairs}");
    }
}

#[test]
fn a_move_into_a_cross_file_copy_keeps_both_origins() {
    let tree = crate::tests_map::Tree {
        old: &[("a.rs", "trait A { fn a(&self); }\nfn f() -> u8 { 1 }")],
        new: &[
            ("a.rs", "trait A { fn a(&self); }"),
            ("b.rs", "trait B { fn a(&self); fn f() -> u8 { 1 } }"),
        ],
        intent: "file \"a.rs\" {\ncopy trait A to B in file \"b.rs\"\nmove fn f to trait B in file \"b.rs\"\n}",
    };
    tree.equal();
    let pairs = tree.pairs();
    assert!(pairs.contains("copied a.rs:1 trait A > fn a -> b.rs:1 trait B > fn a"), "{pairs}");
    assert!(pairs.contains("moved a.rs:2 fn f -> b.rs:1 trait B > fn f"), "{pairs}");
}

#[test]
fn a_copy_fills_its_method_in_an_impl_of_a_new_file() {
    let tree = crate::tests_map::Tree {
        old: &[("a.rs", "struct A; impl A { fn number(&self) -> u8 { 1 } }")],
        new: &[
            ("a.rs", "struct A; impl A { fn number(&self) -> u8 { 1 } }"),
            ("b.rs", "struct B; impl B { fn number(&self) -> u8 { 2 } fn other() {} }"),
        ],
        intent: r#"add file "b.rs"
            copy fn number in impl { A } in file "a.rs" to number in impl { B } in file "b.rs" { replace { 1 } => { 2 } }"#,
    };
    tree.equal();
    let pairs = tree.pairs();
    assert!(
        pairs
            .lines()
            .any(|line| line.contains("copied") && line.contains("fn number") && line.contains("b.rs")),
        "{pairs}"
    );
}
