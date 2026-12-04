//! The tests of part 5f: the sites of a pattern are its smallest fits, so a run can leave the
//! item or statement where it starts. Each test gives the exact sites.

use crate::tests::Case;

/// A case that the check accepts, and the lines that its text must hold.
struct Sites {
    old: &'static str,
    new: &'static str,
    intent: &'static str,
    wanted: &'static [&'static str],
}

impl Sites {
    fn hold(&self) {
        let (text, accepted) = Case {
            old: self.old,
            new: self.new,
            intent: self.intent,
        }
        .check();
        assert!(accepted, "{text}");
        let missing: Vec<&&str> = self.wanted.iter().filter(|line| !text.contains(**line)).collect();
        assert!(missing.is_empty(), "{missing:?} not in:\n{text}");
    }
}

#[test]
fn a_run_add_goes_from_the_first_tokens_of_one_item_to_the_end_of_a_later_item() {
    Sites {
        old: "fn f() {}\n",
        new: "macro_rules! a {\n    ($x:ident) => {};\n}\n\na!(y);\n\nb!(z);\n\nfn f() {}\n",
        intent: "add { macro_rules! a … b!(z); }",
        wanted: &["add: true at \"src/lib.rs\" line 1\n"],
    }
    .hold();
}

#[test]
fn a_run_add_of_four_items_names_the_last_item_by_its_first_tokens() {
    Sites {
        old: "fn f() {}\n",
        new: "pub fn a() {}\n\npub fn b() {}\n\npub fn c() {}\n\npub fn d() -> u8 {\n    0\n}\n\nfn f() {}\n",
        intent: "add { pub fn a … pub fn d }",
        wanted: &["add: true at \"src/lib.rs\" line 1\n"],
    }
    .hold();
}

const BLOCKS_OLD: &str = "fn a() -> u8 {\n    let x = {\n        let c = 1;\n        c + 1\n    };\n    x\n}\n\nfn b() -> u8 {\n    let y = {\n        let d = 1;\n        d\n    };\n    let z = {\n        let c = 2;\n        c + y\n    };\n    z\n}\n";

#[test]
fn a_run_goes_from_inside_the_first_statement_of_a_block_to_its_end() {
    Sites {
        old: BLOCKS_OLD,
        new: "fn a() -> u8 {\n    let x = 0;\n    x\n}\n\nfn b() -> u8 {\n    let y = {\n        let d = 1;\n        d\n    };\n    let z = 0;\n    z\n}\n",
        intent: "rewrite { { let c = … } } => { 0 }",
        wanted: &["rewrite: true at \"src/lib.rs\" lines 2, 14\n"],
    }
    .hold();
    Sites {
        old: BLOCKS_OLD,
        new: BLOCKS_OLD_Y,
        intent: "replace { { let d = … } } => { { let d = 2; d * 2 } }",
        wanted: &["replace: true at \"src/lib.rs\" line 10\n"],
    }
    .hold();
}

const BLOCKS_OLD_Y: &str = "fn a() -> u8 {\n    let x = {\n        let c = 1;\n        c + 1\n    };\n    x\n}\n\nfn b() -> u8 {\n    let y = { let d = 2; d * 2 };\n    let z = {\n        let c = 2;\n        c + y\n    };\n    z\n}\n";

#[test]
fn a_run_goes_from_the_end_of_one_statement_to_a_later_statement() {
    Sites {
        old: "fn f(x: &Option<u8>) -> u8 {\n    let a = x.as_ref();\n    let n = 1;\n    let b = a.map_or(n, |v| *v);\n    b\n}\n",
        new: "fn f(x: &Option<u8>) -> u8 {\n    let b = x.unwrap_or(1);\n    b\n}\n",
        intent: "in fn f { replace { let a = x.as_ref(); … let b = … } => { let b = x.unwrap_or(1); } }",
        wanted: &["replace: true at \"src/lib.rs\" line 2\n"],
    }
    .hold();
}

#[test]
fn a_run_goes_over_use_items_and_from_a_doc_line_over_an_attribute_to_the_item() {
    Sites {
        old: "use std::fmt;\nuse std::io;\nuse std::sync::Arc;\n\nfn f() {}\n",
        new: "fn f() {}\n",
        intent: "remove { use std::fmt; … use std::sync::Arc; }",
        wanted: &["remove: true at \"src/lib.rs\" line 1\n"],
    }
    .hold();
    Sites {
        old: "fn keep() {}\n\n/// Old.\n#[inline]\nfn old() -> u8 {\n    1\n}\n",
        new: "fn keep() {}\n",
        intent: "remove {\n/// Old.\n… fn old() -> u8 { 1 }\n}",
        wanted: &["remove: true at \"src/lib.rs\" line 3\n"],
    }
    .hold();
}

#[test]
fn a_pattern_with_two_runs_in_one_block_fits_the_whole_block() {
    Sites {
        old: "fn f() -> u8 {\n    let a = 1;\n    let b = 2;\n    let c = a + b;\n    c\n}\n\nfn g() -> u8 {\n    let a = 5;\n    a\n}\n",
        new: "fn f() -> u8 {\n    3\n}\n\nfn g() -> u8 {\n    let a = 5;\n    a\n}\n",
        intent: "replace { { let a = …; … c } } => { { 3 } }",
        wanted: &["replace: true at \"src/lib.rs\" line 1\n"],
    }
    .hold();
}

const BOUNDS_OLD: &str = "fn a<T>(t: T) -> u8\nwhere\n    T: Copy,\n{\n    0\n}\n\nfn b<T>(t: T) -> u8\nwhere\n    T: Default,\n{\n    1\n}\n\nfn c<T, U>(t: T, u: U) -> u8\nwhere\n    U: Default,\n    T: Copy,\n{\n    2\n}\n\nfn d<T>(t: T) -> u8\nwhere\n    T: Copy,\n{\n    3\n}\n";

#[test]
fn a_rewrite_with_named_runs_fits_three_functions_and_not_the_one_before_a_site() {
    Sites {
        old: BOUNDS_OLD,
        new: BOUNDS_NEW,
        intent: "rewrite { fn $f:ident<$..g>($..p) -> u8 where $..w T: Copy $..x } => { fn $f<$..g>($..p) -> u8 where $..w T: Clone $..x }",
        wanted: &["rewrite: true at \"src/lib.rs\" lines 1, 15, 23\n"],
    }
    .hold();
}

const BOUNDS_NEW: &str = "fn a<T>(t: T) -> u8\nwhere\n    T: Clone,\n{\n    0\n}\n\nfn b<T>(t: T) -> u8\nwhere\n    T: Default,\n{\n    1\n}\n\nfn c<T, U>(t: T, u: U) -> u8\nwhere\n    U: Default,\n    T: Clone,\n{\n    2\n}\n\nfn d<T>(t: T) -> u8\nwhere\n    T: Clone,\n{\n    3\n}\n";

#[test]
fn a_fit_inside_one_hole_of_a_larger_fit_is_code_of_that_hole() {
    Sites {
        old: "fn f() -> u8 {\n    g(g(1))\n}\n",
        new: "fn f() -> u8 {\n    h(g(1))\n}\n",
        intent: "rewrite { g($x) } => { h($x) }",
        wanted: &["rewrite: true at \"src/lib.rs\" line 2\n"],
    }
    .hold();
}

const DOC_REPLACE: &str = "in fn a {\nreplace {\n/// A one.\n…\n/// A three.\n} => {\n/// C one.\n/// C two.\n///\n/// C three.\n}\n}";

#[test]
fn an_equal_doc_line_with_no_text_never_makes_a_unit_coarse() {
    Sites {
        old: "/// A one.\n/// A two.\n///\n/// A three.\nfn a() {}\n",
        new: "/// C one.\n/// C two.\n///\n/// C three.\nfn a() {}\n",
        intent: DOC_REPLACE,
        wanted: &["replace: true at \"src/lib.rs\" line 1\nresult: EQUAL"],
    }
    .hold();
    // Control: an equal doc line with text stays a reason.
    Case {
        old: "/// A one.\n/// A two.\n/// Same.\n/// A three.\nfn a() {}\n",
        new: "/// C one.\n/// C two.\n/// Same.\n/// C three.\nfn a() {}\n",
        intent: leak(DOC_REPLACE.replace("///\n", "/// Same.\n")),
    }
    .not_equal("keep: old line 3 = new line 3: `/// Same.`");
}

/// A text that lives as long as the test, for a `Case`.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

const SPLIT_OLD: &str = "/// A.\npub trait A {\n    fn f(&self) -> u8;\n    /// G.\n    fn g(&self) -> u8;\n    fn h(&self) -> u8;\n}\n";
const SPLIT_NEW: &str =
    "/// A.\npub trait A {\n    fn f(&self) -> u8;\n}\n\n/// B.\npub trait B {\n    /// G.\n    fn g(&self) -> u8;\n    fn h(&self) -> u8;\n}\n";

#[test]
fn the_finer_form_of_items_that_go_to_a_new_parent_is_a_move_for_each() {
    let case = |intent| Case {
        old: SPLIT_OLD,
        new: SPLIT_NEW,
        intent,
    };
    // Part 5e showed `doc trait A`, and the check said that it is false.
    case("in trait A { remove fn g remove fn h }\nadd trait B").not_equal(
        "a finer form (the check accepts it in place of statements 1, 2):\n        for statement 1:\n                move fn g to trait B\n        for statement 2:\n                move fn h to trait B\n",
    );
    case("in trait A { remove { /// G.\n fn g(&self) -> u8; fn h(&self) -> u8; } }\nadd trait B")
        .not_equal("a finer form (the check accepts it in place of statement 1):\n        move fn g to trait B\n        move fn h to trait B\n");
    case("in trait A { move fn g to trait B move fn h to trait B }\nadd trait B").equal();
}

#[test]
fn a_run_of_statements_that_goes_into_a_new_block_is_coarse_with_a_wrap() {
    let case = |intent| Case {
        old: "fn f(c: bool, v: &mut Vec<u8>) {\n    let n = v.len();\n    v.push(1);\n    v.push(2);\n    v.sort();\n    g(n);\n}\n",
        new: "fn f(c: bool, v: &mut Vec<u8>) {\n    let n = v.len();\n    if c {\n        v.push(1);\n        v.push(2);\n        v.sort();\n    }\n    g(n);\n}\n",
        intent,
    };
    case("in fn f { replace { v.push(1); v.push(2); v.sort(); } => { if c { v.push(1); v.push(2); v.sort(); } } }")
        .not_equal("a finer form (the check accepts it in place of this statement):\n        wrap { v.push(1) … v.sort(); } => { if c { … } }\n");
    case("in fn f { wrap { v.push(1); v.push(2); v.sort(); } => { if c { … } } }").equal();
    // A statement of fewer than 10 tokens that the same statement writes again is coarse too.
    Case {
        old: "fn f(c: bool, v: &mut Vec<u8>) {\n    v.sort();\n}\n",
        new: "fn f(c: bool, v: &mut Vec<u8>) {\n    if c {\n        v.sort();\n    }\n}\n",
        intent: "in fn f { replace { v.sort(); } => { if c { v.sort(); } } }",
    }
    .not_equal("wrap { v.sort(); } => { if c { … } }");
}

#[test]
fn a_call_that_takes_the_body_of_a_removed_function_is_coarse_with_an_inline() {
    let case = |intent| Case {
        old: "pub fn depot(g: &mut Gauge) -> u32 {\n    shift(g);\n    g.level\n}\n\nfn shift(g: &mut Gauge) {\n    g.level *= 3;\n    g.level += 4;\n}\n",
        new: "pub fn depot(g: &mut Gauge) -> u32 {\n    g.level *= 3;\n    g.level += 4;\n    g.level\n}\n",
        intent,
    };
    // The statements of the body under two statements are a note; the inline says the move.
    let (text, accepted) = case("replace { shift(g); } => { g.level *= 3; g.level += 4; }\nremove fn shift").measured();
    assert!(accepted && text.contains("possibly moved"), "{text}");
    case("inline fn shift into { shift(g); }").equal();
}
