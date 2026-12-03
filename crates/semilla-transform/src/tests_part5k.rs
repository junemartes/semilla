//! The tests of part 5k: the last points that stop real files.

use crate::tests::Case;

/// A `,` at the end of a list never counts in the compare: a `where` clause, the parameters
/// of a fn, the arguments of a call. It counts in a tuple of one element.
#[test]
fn a_comma_at_the_end_of_each_list_does_not_count() {
    let old = "pub trait T {\n    fn a(&self) where Self: Sized;\n    fn b(x: u8, y: u8);\n}\n";
    let new = "pub trait T {\n    fn a(&self)\n    where\n        Self: Sized,\n    {\n        g(1,)\n    }\n    fn b(\n        x: u8,\n        y: u16,\n    );\n    fn c(\n        x: u8,\n    );\n}\n";
    Case {
        old,
        new,
        intent: "in fn a { add { { g(1,) } } }\nreplace { y: u8 } => { y: u16 }\nadd fn c",
    }
    .equal();
    Case {
        old,
        new,
        intent: "in fn a { add { { g(1) } } }\nreplace { y: u8 } => { y: u16 }\nadd fn c",
    }
    .equal();
    // Control: in a tuple of one element, the `,` counts.
    Case {
        old: "pub fn f() -> (u8,) {\n    (1,)\n}\n",
        new: "pub fn f() -> (u8,) {\n    (2,)\n}\n",
        intent: "replace { (1,) } => { (2) }",
    }
    .not_equal("DIFFERS");
}

/// Nodes that several statements put into one gap come out in the order of the new tree; a
/// new comment is a node of that order. Two statements that write one comment are false.
#[test]
fn a_new_comment_and_a_new_item_in_one_gap_take_the_order_of_the_new_tree() {
    let old = "pub fn a() {}\n\n////\n\npub fn z() {}\n";
    let new = "pub fn a() {}\n\n////\n\npub fn b() {}\n\n////\n\npub fn z() {}\n";
    Case {
        old,
        new,
        intent: "add fn b\nadd comment \"////\" after { pub fn a() {} }",
    }
    .equal();
    let run = "pub fn a() {}\n\n////\n\npub fn b() {}\n\n////\n\npub fn c() {}\n\n////\n\npub fn z() {}\n";
    Case {
        old,
        new: run,
        intent: "add { pub fn b … pub fn c }\nadd comment \"////\" after { pub fn a() {} }",
    }
    .equal();
    // Control: the comment above `fn z` is old; a new comment before `fn z` is at a wrong place.
    Case {
        old,
        new,
        intent: "add fn b\nadd comment \"////\" before { pub fn z() {} }",
    }
    .not_equal("a plain comment differs");
    // Control: two statements write the same comment.
    Case {
        old,
        new,
        intent: "add fn b\nadd comment \"////\" after { pub fn a() {} }\nin fn a { add comment \"////\" after { pub fn a() {} } }",
    }
    .not_equal("changes the same tokens");
}

/// A move into a fn of a different file finds its node in the new tree after the edits of
/// its inner statements.
#[test]
fn a_move_into_a_fn_of_a_different_file_is_found_after_its_inner_statements() {
    let case = |intent: &'static str| crate::tests_map::Tree {
        old: &[
            ("src/a.rs", "pub fn s() {\n    g(A(1));\n    h();\n}\n"),
            ("src/b.rs", "pub fn t() {\n    k();\n}\n"),
        ],
        new: &[
            ("src/a.rs", "pub fn s() {\n    h();\n}\n"),
            ("src/b.rs", "pub fn t() {\n    k();\n    g(B(1));\n}\n"),
        ],
        intent,
    };
    case("move { g(A(1)); } to fn t in file \"src/b.rs\" { rename A => B }").equal();
    case("move { g(…); } to fn t in file \"src/b.rs\" { rename A => B }").equal();
    // Control: with no inner statement, the moved code is not in fn t.
    case("move { g(A(1)); } to fn t in file \"src/b.rs\"").not_equal("the moved code with the edits of its inner statements must be one node there");
    // Control: an inner statement that makes different code.
    case("move { g(A(1)); } to fn t in file \"src/b.rs\" { rename A => C }").not_equal("FALSE");
}

/// A move into a new file with no stated place takes the place of its code in the new tree,
/// also for a run of items and for an item that a rename outside the move changes; an `add`
/// goes between the moved nodes. The order of the statements does not count.
#[test]
fn moves_into_a_new_file_with_no_stated_place_take_the_order_of_the_new_tree() {
    let old: &'static [(&'static str, &'static str)] = &[(
        "src/a.rs",
        "pub struct A;\n\nimpl P for A {\n    fn p(&self) {}\n}\n\nimpl Q for A {\n    fn q(&self) {}\n}\n\nimpl R for A {\n    fn r(&self) {}\n}\n\npub fn keep() {}\n",
    )];
    let new: &'static [(&'static str, &'static str)] = &[
        ("src/a.rs", "pub fn keep() {}\n"),
        (
            "src/b.rs",
            "use crate::x;\n\npub struct A;\n\nimpl P for A {\n    fn p(&self) {}\n}\n\nimpl Q for A {\n    fn q(&self) {}\n}\n\nimpl R for A {\n    fn r(&self) {}\n}\n",
        ),
    ];
    let case = |intent: &'static str| crate::tests_map::Tree { old, new, intent };
    let moves = "file \"src/b.rs\" { add { use crate::x; } }\nfile \"src/a.rs\" {\n    move { impl P for A { … } impl Q for A { … } } to file \"src/b.rs\"\n    move { impl R for A { … } } to file \"src/b.rs\"\n    move { pub struct A; } to file \"src/b.rs\"\n}";
    case(moves).equal();
    // Control: `at end` keeps the stated place, so the run goes after the item that has a twin.
    let at_end = "file \"src/b.rs\" { add { use crate::x; } }\nfile \"src/a.rs\" {\n    move { impl P for A { … } impl Q for A { … } } to file \"src/b.rs\" at end\n    move { impl R for A { … } } to file \"src/b.rs\" at end\n    move { pub struct A; } to file \"src/b.rs\" at end\n}";
    case(at_end).not_equal("DIFFERS");
    // Control: code that the new tree does not have needs a stated place.
    case("file \"src/b.rs\" { add { use crate::x; } }\nfile \"src/a.rs\" { move { pub fn keep() {} } to file \"src/b.rs\" }")
        .not_equal("the new tree has no node of the moved code in \"src/b.rs\"");
}

/// An extract into a fn of a different file: `in file "P"` after the name is a scope also
/// when the inner statements follow, and the run moves to P with its inner statements.
#[test]
fn an_extract_goes_into_a_fn_of_a_different_file_with_inner_statements() {
    let case = |intent: &'static str| crate::tests_map::Tree {
        old: &[
            ("src/a.rs", "fn t() {\n    let a = A(1) + 2 + 3;\n    g(a, A(4));\n    h();\n}\n"),
            ("src/b.rs", "fn k() {}\n"),
        ],
        new: &[
            ("src/a.rs", "fn t() {\n    h();\n}\n"),
            ("src/b.rs", "fn k() {}\n\nfn t() {\n    let a = B(1) + 2 + 3;\n    g(a, B(4));\n}\n"),
        ],
        intent,
    };
    case("move { let a = A(1) + 2 + 3; g(a, A(4)); } => { } to fn t in file \"src/b.rs\" { rename A => B }").equal();
    // Control: the inner rename is missing.
    case("move { let a = A(1) + 2 + 3; g(a, A(4)); } => { } to fn t in file \"src/b.rs\"").not_equal("DIFFERS");
    // Control: with no file scope, the new fn is in the file of the run, where the name is old.
    case("move { let a = A(1) + 2 + 3; g(a, A(4)); } => { } to fn t { rename A => B }").not_equal("FALSE");
}

/// A `wrap` inside a move that takes the whole moved code: the wrap goes into the hole of
/// the move, so the kept code is in the result inside the new item (it was lost: the two
/// edits held each other).
#[test]
fn a_wrap_of_the_whole_moved_code_keeps_the_code() {
    let case = |intent: &'static str| crate::tests_map::Tree {
        old: &[
            ("src/a.rs", "pub fn a() {\n    let x = 1;\n    g(x);\n    h();\n}\n"),
            ("src/b.rs", "pub fn z() {}\n"),
        ],
        new: &[
            ("src/a.rs", "pub fn a() {\n    h();\n}\n"),
            ("src/b.rs", "pub fn z() {}\n\npub fn r() {\n    let x = 1;\n    g(x);\n}\n"),
        ],
        intent,
    };
    case("move { let x = 1; g(x); } to file \"src/b.rs\" at end { wrap { let x = 1; g(x); } => { pub fn r() { … } } }").equal();
    // Control: a wrap with a different head.
    case("move { let x = 1; g(x); } to file \"src/b.rs\" at end { wrap { let x = 1; g(x); } => { pub fn q() { … } } }").not_equal("DIFFERS");
}

/// A `…` at the end of a pattern binds one token tree or more, so an extract inside a
/// `replace` with a hole takes the code that the writer means, not only the first statement.
#[test]
fn a_trailing_run_of_a_pattern_is_not_empty() {
    let old = "pub fn f(v: &[u8]) {\n    a();\n    let s = 0;\n    for i in v {\n        b(i);\n    }\n}\n";
    let new = "pub fn f(v: &[u8]) {\n    a2();\n    x(v);\n}\n\nfn x(v: &[u8]) {\n    let s = 0;\n    for i in v {\n        b2(i);\n    }\n}\n";
    Case {
        old,
        new,
        intent: "replace { pub fn f($..p) { a(); $..e } } => { pub fn f($..p) { a2(); $..e } } {\n    move { let s = 0; … } => { x(v); } to fn x { replace { for i in v { b(i); } } => { for i in v { b2(i); } } }\n}",
    }
    .equal();
    // Control: with nothing after the first statement, `…` has nothing to bind.
    Case {
        old: "pub fn f() {\n    let s = 0;\n}\n",
        new: "pub fn f() {}\n",
        intent: "remove { let s = 0; … }",
    }
    .not_equal("FALSE");
}

/// An extract into a fn of a different file with a call left behind.
#[test]
fn an_extract_with_a_call_goes_into_a_different_file() {
    crate::tests_map::Tree {
        old: &[("src/a.rs", "fn f() {\n    let x = 1;\n    g(x);\n}\n"), ("src/b.rs", "fn k() {}\n")],
        new: &[
            ("src/a.rs", "fn f() {\n    h();\n}\n"),
            ("src/b.rs", "fn k() {}\n\nfn h() {\n    let x = 1;\n    g(x);\n}\n"),
        ],
        intent: "move { let x = 1; g(x); } => { h(); } to fn h in file \"src/b.rs\"",
    }
    .equal();
}

/// After a move of a run into a fn of a new impl, `pairs` pairs statement with statement:
/// the new fn is added by the statement that adds the impl, and each statement is moved.
#[test]
fn a_run_that_moves_into_a_fn_of_a_new_impl_pairs_each_statement() {
    let old = "pub struct S;\n\npub fn f() {\n    let x = 1 + 2 + 3;\n    if x > 1 {\n        g(x);\n    }\n    h();\n}\n";
    let new = "pub struct S;\n\nimpl S {\n    pub fn m() {\n        let x = 1 + 2 + 3;\n        if x > 1 {\n            g(x);\n        }\n    }\n}\n\npub fn f() {\n    h();\n}\n";
    let case = crate::tests_map::Tree {
        old: Box::leak(Box::new([("src/lib.rs", old)])),
        new: Box::leak(Box::new([("src/lib.rs", new)])),
        intent: "add impl { S }\nmove { let x = 1 + 2 + 3; if x > 1 { g(x); } } to fn m in impl { S }",
    };
    case.equal();
    let pairs = case.pairs();
    assert!(pairs.contains("added - -> src/lib.rs:4-9 impl S > fn m by 1"), "{pairs}");
    assert!(
        pairs.contains("moved src/lib.rs:4 fn f > stmt `let x = 1 + 2 …` -> src/lib.rs:5 impl S > fn m > stmt `let x = 1 + 2 …` by 2"),
        "{pairs}"
    );
    assert!(!pairs.contains("moved and changed"), "{pairs}");
}
