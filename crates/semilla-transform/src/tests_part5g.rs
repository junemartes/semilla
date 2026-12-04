//! The tests of part 5g: no input makes the tool panic, a true statement has its effect at
//! the place that it names, and the targets of a move.

use crate::tests::Case;
use crate::tests_map::Tree;

/// A coarse unit whose equal elements lie in two files: the new block of `fn f` holds a run
/// that `fn f` kept and a run that `fn g` of a different file removed. Part 5f panicked in
/// the text of the old side (an index of the second file in the list of the first file).
#[test]
fn a_coarse_unit_over_two_files_names_each_file() {
    let (text, accepted) = Tree {
        old: &[
            ("src/a.rs", "fn f(c: bool) {\n    {\n        let p = compute(1, 2, 3);\n    }\n}\n"),
            (
                "src/b.rs",
                "fn a1() {}\nfn a2() {}\nfn a3() {}\nfn a4() {}\nfn a5() {}\nfn a6() {}\nfn g() {\n    let q = other(4, 5, 6);\n    let r = 1;\n}\n",
            ),
        ],
        new: &[
            (
                "src/a.rs",
                "fn f(c: bool) {\n    if c {\n        let p = compute(1, 2, 3);\n    }\n    if c {\n        let q = other(4, 5, 6);\n    }\n}\n",
            ),
            (
                "src/b.rs",
                "fn a1() {}\nfn a2() {}\nfn a3() {}\nfn a4() {}\nfn a5() {}\nfn a6() {}\nfn g() {\n    let r = 1;\n}\n",
            ),
        ],
        intent: "in fn f { replace { { let p = compute(1, 2, 3); } } => { if c { let p = compute(1, 2, 3); } if c { let q = other(4, 5, 6); } } }\nin fn g { remove { let q = other(4, 5, 6); } }\n",
    }
    .measured();
    assert!(!accepted, "{text}");
    // The run of `fn g` is under two statements: a note with its two places.
    assert!(text.contains("src/a.rs:3 fn f > expr"), "{text}");
    assert!(text.contains("possibly moved: old src/b.rs:8 = new src/a.rs:6"), "{text}");
}

const T1_OLD: &str = "trait T {\n    fn a();\n    fn b();\n}\n\nimpl T for S {\n    fn a() {}\n    fn b() {}\n}\n";

/// T1: methods go into an existing trait as default bodies. Part 5f put `b` before `a`: the
/// place of `a` was before the removed declaration of `b`, and the place of `b` after the
/// removed declaration of `a`. Now the two places are one byte, and the new tree orders them.
#[test]
fn methods_go_into_an_existing_trait_as_default_bodies_in_the_order_of_the_new_tree() {
    Case {
        old: T1_OLD,
        new: "trait T {\n    fn a() {}\n    fn b() {}\n}\n\nimpl T for S {}\n",
        intent: "in trait T { remove { fn a(); } remove { fn b(); } }\nin impl { T for S } { move fn a to trait T  move fn b to trait T }",
    }
    .equal();
    // Controls: one method only, and a method that the trait did not declare.
    Case {
        old: T1_OLD,
        new: "trait T {\n    fn a() {}\n    fn b();\n}\n\nimpl T for S {\n    fn b() {}\n}\n",
        intent: "in trait T { remove { fn a(); } }\nin impl { T for S } { move fn a to trait T }",
    }
    .equal();
    Case {
        old: "trait T {\n    fn a();\n}\n\nimpl T for S {\n    fn a() {}\n    fn c() {}\n}\n",
        new: "trait T {\n    fn a();\n\n    fn c() {}\n}\n\nimpl T for S {\n    fn a() {}\n}\n",
        intent: "in impl { T for S } { move fn c to trait T }",
    }
    .equal();
}

const T2_OLD: &str = "trait A {\n    fn a(&self);\n}\n\nfn f() -> u8 {\n    1\n}\n";
const T2_NEW: &str = "trait A {\n    fn a(&self);\n}\n\ntrait B {\n    fn a(&self);\n\n    fn f() -> u8 {\n        1\n    }\n}\n";

/// T2: a move into an item that a `copy` makes. Part 5f said true and lost `f`; now the move
/// fills the copy at the place of the new tree.
#[test]
fn a_move_into_an_item_that_a_copy_makes_is_in_the_copy() {
    Case {
        old: T2_OLD,
        new: T2_NEW,
        intent: "copy trait A to B\nmove fn f to trait B",
    }
    .equal();
    // Controls: the same move into an item that `add` makes, and a copy with no move.
    Case {
        old: T2_OLD,
        new: T2_NEW,
        intent: "add trait B\nmove fn f to trait B",
    }
    .equal();
    Case {
        old: T2_OLD,
        new: "trait A {\n    fn a(&self);\n}\n\ntrait B {\n    fn a(&self);\n}\n\nfn f() -> u8 {\n    1\n}\n",
        intent: "copy trait A to B",
    }
    .equal();
}

/// T3: a move whose node stays where it is has no effect: it is false.
#[test]
fn a_move_to_the_place_where_its_code_is_already_is_false() {
    let old = "fn a() {}\n\nfn b() {}\n\nfn c() {}\n";
    Case {
        old,
        new: "fn b() {}\n\nfn c() {}\n\nfn a() {}\n",
        intent: "move { fn b … } to after { fn a … }",
    }
    .not_equal("move: FALSE: no effect: the moved code is after { fn a() {} } in the old tree already");
    // Controls: the real move, and a swap of two methods.
    Case {
        old,
        new: "fn b() {}\n\nfn c() {}\n\nfn a() {}\n",
        intent: "move { fn a … } to after { fn c … }",
    }
    .equal();
    Case {
        old: "impl S {\n    fn b() {\n        let x = 1;\n    }\n\n    fn a() {\n        let y = 2;\n    }\n}\n",
        new: "impl S {\n    fn a() {\n        let y = 2;\n    }\n\n    fn b() {\n        let x = 1;\n    }\n}\n",
        intent: "move { fn b … } to after { fn a … }",
    }
    .equal();
}

/// T4: an anchor that a different statement moves takes the node along: a move, an add with
/// an anchor, and an add with no anchor (its place is the partner of its neighbor).
#[test]
fn a_node_follows_its_anchor_when_a_different_statement_moves_the_anchor() {
    Case {
        old: "fn a() {}\n\nfn x() {}\n\nfn b() {}\n\nfn c() {}\n",
        new: "fn b() {}\n\nfn c() {}\n\nfn a() {}\n\nfn x() {}\n",
        intent: "move { fn a … } to after { fn c … }\nmove { fn x … } to after { fn a … }",
    }
    .equal();
    let (old, new) = (
        "fn a() {}\n\nfn b() {}\n\nfn c() {}\n",
        "fn b() {}\n\nfn c() {}\n\nfn a() {}\n\nfn n() {}\n",
    );
    for intent in [
        "move { fn a … } to after { fn c … }\nadd fn n after { fn a … }",
        "move { fn a … } to after { fn c … }\nadd fn n",
    ] {
        Case { old, new, intent }.equal();
    }
    // Controls: an anchor that stays at the gap where the move puts `fn a` (the new tree orders
    // the two insertions), and an anchor that is not next to the node in the result.
    Case {
        old,
        new,
        intent: "move { fn a … } to after { fn c … }\nadd fn n after { fn c … }",
    }
    .equal();
    Case {
        old,
        new,
        intent: "move { fn a … } to after { fn c … }\nadd fn n after { fn b … }",
    }
    .not_equal("add: FALSE: the node of new line 7 is at a wrong place: the result has it between `fn b` and `fn c`");
}

/// T4 over two files: the anchor moves to a different file, and the new tree has the node
/// next to it there.
#[test]
fn a_node_follows_its_anchor_to_a_different_file() {
    let (text, accepted) = Tree {
        old: &[("src/lib.rs", "fn a() {}\n\nfn b() {}\n"), ("src/m.rs", "fn z() {}\n")],
        new: &[("src/lib.rs", "fn b() {}\n"), ("src/m.rs", "fn z() {}\n\nfn a() {}\n\nfn n() {}\n")],
        intent: "move { fn a … } to file \"src/m.rs\" at end\nadd fn n after { fn a … }",
    }
    .check();
    assert!(accepted, "{text}");
}

/// A move takes the comment at the end of the line of its node (the guide says so); part 5f
/// lost it. The comment stays one unit of its own at the new place.
#[test]
fn a_move_takes_the_comment_at_the_end_of_its_line() {
    Case {
        old: "fn f(to: usize) {\n    let h = 1;\n    let _ = e[to]; // explicit bounds check\n\n    // Next.\n    if c {\n        // Then.\n        g();\n    }\n}\n",
        new: "fn f(to: usize) {\n    let h = 1;\n\n    // Next.\n    if c {\n        let _ = e[to]; // explicit bounds check\n\n        // Then.\n        g();\n    }\n}\n",
        intent: "in fn f { move { let _ = e[to]; } to before { // Then.\n g(); } }",
    }
    .equal();
}

/// F9: in a new file that moves fill, the anchor of a move is a pattern of the new file, and
/// the moved node goes next to it in the order of the new tree. Part 5f looked for the anchor
/// in the empty old file.
#[test]
fn a_move_into_a_new_file_takes_an_anchor_of_the_new_file() {
    let (text, accepted) = Tree {
        old: &[(
            "src/lib.rs",
            "mod m;\n\nimpl A for X {\n    fn a() {}\n}\n\nimpl A for Y {\n    fn a() {}\n}\n\nimpl B for X {\n    fn b() {}\n}\n",
        )],
        new: &[
            ("src/lib.rs", "mod m;\nmod n;\n"),
            ("src/n.rs", "impl B for X {\n    fn b() {}\n}\n\nimpl C for Y {\n    fn a() {}\n}\n\nimpl C for X {\n    fn a() {}\n}\n"),
        ],
        intent: "add { mod n; }\nmove { impl B for X { … } } to file \"src/n.rs\" at end\nmove { impl A for Y { … } } to file \"src/n.rs\" after { impl B for X { … } } { replace { impl A for Y } => { impl C for Y } }\nmove { impl A for X { … } } to file \"src/n.rs\" before { impl C for X { … } } { replace { impl A for X } => { impl C for X } }\n",
    }
    .check();
    assert!(accepted, "{text}");
}
