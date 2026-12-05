//! The tests of part 5j: the COARSE answer, code that a hole carries to a different depth, a
//! move out of code that a different statement removes.

use crate::tests::Case;
use crate::tests_map::Tree;

const BLOCK_OLD: &str = "pub fn f(x: u8) -> u8 {\n    {\n        let g = x + 1;\n        let h = g * 2 + 3 + 4;\n        h + g\n    }\n}\n\npub fn k(x: u8) -> u8 {\n    if x > 2 {\n        let a = x + 1 + 2 + 3;\n        a * 2\n    } else {\n        0\n    }\n}\n";
const BLOCK_NEW: &str = "pub fn f(x: u8) -> u8 {\n    let g = x + 1;\n    let h = g * 2 + 3 + 4;\n    h + g\n}\n\npub fn k(x: u8) -> u8 {\n    let a = x + 1 + 2 + 3;\n    if x > 2 {\n        a * 2\n    } else {\n        0\n    }\n}\n";

fn tree(old: &'static str, new: &'static str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(Box::new([("src/lib.rs", old)])),
        new: Box::leak(Box::new([("src/lib.rs", new)])),
        intent,
    }
}

/// Code that leaves its block is one statement with a hole: the tokens of the hole are a
/// stated pair, moved by the statement element by element, and never a reason for COARSE.
/// The top node of a `move` is moved by its statement, not "added by 0".
#[test]
fn code_that_leaves_a_block_is_moved_by_the_statement_of_its_hole() {
    let holes = "rewrite { { let g = $e; $..b } } => { let g = $e; $..b }\nin fn k { move { let a = x + 1 + 2 + 3; } to before { if x > 2 … } }";
    let case = tree(BLOCK_OLD, BLOCK_NEW, holes);
    case.equal();
    let pairs = case.pairs();
    assert!(
        pairs.contains("removed src/lib.rs:2-6 fn f > expr `{ let g = x + …` -> - by 1"),
        "{pairs}"
    );
    assert!(
        pairs
            .contains("moved src/lib.rs:4 fn f > expr `{ let g = x + …` > stmt `let h = g * 2 …` -> src/lib.rs:3 fn f > stmt `let h = g * 2 …` by 1"),
        "{pairs}"
    );
    assert!(pairs.contains("fn k > stmt `let a = x + 1 …` by 2"), "{pairs}");
    assert!(!pairs.contains("by 0"), "{pairs}");
    // Control: the equal statements written out on the two sides, with no hole, are coarse.
    let written = "in fn f { replace { { let g = x + 1; let h = g * 2 + 3 + 4; h + g } } => { let g = x + 1; let h = g * 2 + 3 + 4; h + g } }\nin fn k { move { let a = x + 1 + 2 + 3; } to before { if x > 2 … } }";
    tree(BLOCK_OLD, BLOCK_NEW, written).not_equal("the equal elements leave their block");
    // Control: a hole whose code changes by a different statement stays a pair of the hole.
    let changed = Box::leak(BLOCK_NEW.replace("g * 2 + 3 + 4", "g * 9 + 3 + 4").into_boxed_str());
    let inner = "rewrite { { let g = $e; $..b } } => { let g = $e; $..b }\nin fn f { replace { g * 2 } => { g * 9 } }\nin fn k { move { let a = x + 1 + 2 + 3; } to before { if x > 2 … } }";
    let case = tree(BLOCK_OLD, changed, inner);
    case.equal();
    assert!(case.pairs().contains("by 1,2"), "{}", case.pairs());
}

const WRAP_OLD: &str = "fn f(c: bool) {\n    a();\n    let x = g(1, 2);\n    h(x);\n}\n";
const WRAP_NEW: &str = "fn f(c: bool) {\n    a();\n    if c {\n        let x = g(1, 2);\n        h(x);\n    }\n}\n";

/// A `wrap` and the same edit by holes give the same pairs; written out, it is coarse.
#[test]
fn a_wrap_and_the_same_edit_by_holes_give_the_same_pairs() {
    let wrap = tree(WRAP_OLD, WRAP_NEW, "wrap { let x = g(1, 2); h(x); } => { if c { … } }").pairs();
    let holes = tree(WRAP_OLD, WRAP_NEW, "replace { let x = $e; $s:stmt } => { if c { let x = $e; $s } }").pairs();
    let lines = |text: &str| {
        text.lines()
            .filter(|line| !line.starts_with("measure") && !line.starts_with("changed lines"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(lines(&wrap), lines(&holes));
    tree(
        WRAP_OLD,
        WRAP_NEW,
        "replace { let x = g(1, 2); $s:stmt } => { if c { let x = g(1, 2); $s } }",
    )
    .not_equal("go unchanged into new code");
}

/// A shared tail that goes out of the two branches of an `if`: the holes state the code, so
/// the statement is not coarse; the code of `$..a` stays in its block.
#[test]
fn a_shared_tail_by_holes_is_not_coarse() {
    let old = "pub fn f(c: bool) -> u8 {\n    let mut s = 0;\n    if c {\n        s += 1;\n        s += 7;\n        g(s);\n    } else {\n        s += 2;\n        g(s);\n    }\n    s\n}\n";
    let new = "pub fn f(c: bool) -> u8 {\n    let mut s = 0;\n    if c {\n        s += 1;\n        s += 7;\n    } else {\n        s += 2;\n    }\n    g(s);\n    s\n}\n";
    let case = tree(
        old,
        new,
        "replace { if c { $..a $t } else { $..b $t } } => { if c { $..a } else { $..b } $t }",
    );
    case.equal();
    assert!(case.pairs().contains("moved src/lib.rs:6"), "{}", case.pairs());
}

const C1_OLD: &str = "pub fn f(x: u8) -> u8 {\n    let a = x + 1 + 2 + 3;\n    let b = a * 2;\n    b + 1\n}\n";
const C1_NEW: &str = "pub fn f(x: u8) -> u8 {\n    let a = x + 1 + 2 + 3;\n    let b = a * 5;\n    b + 1\n}\n";

/// The COARSE answer shows also when a different file differs, with no form that the check
/// did not accept; the count is the count of messages.
#[test]
fn a_coarse_statement_shows_when_a_different_file_differs() {
    let tree = Tree {
        old: &[("src/lib.rs", C1_OLD), ("src/b.rs", "pub fn z() -> u8 {\n    1\n}\n")],
        new: &[("src/lib.rs", C1_NEW), ("src/b.rs", "pub fn z() -> u8 {\n    2\n}\n")],
        intent: "file \"src/lib.rs\" { replace fn f }",
    };
    let (text, accepted) = tree.check();
    assert!(!accepted, "{text}");
    assert!(text.contains("result: NOT EQUAL: 1 statements, 0 false, 1 coarse;"), "{text}");
    assert_eq!(text.matches("COARSE: it pairs").count(), 1, "{text}");
    assert!(text.contains("keep: old line 2 = new line 2"), "{text}");
    // The units are in a file whose result is equal: the trials of the forms run there too.
    assert!(text.contains("a finer form (the check accepts it in place of this statement)"), "{text}");
    assert!(!text.contains("not checked") && !text.contains("nearest one"), "{text}");
    // Control: with the file equal, the check tries forms and shows the one that it accepts.
    Case {
        old: C1_OLD,
        new: C1_NEW,
        intent: "replace fn f",
    }
    .not_equal("a finer form (the check accepts it in place of this statement)");
}

const EXIT_OLD: &str = "pub trait T {\n    fn g(&self);\n}\n\npub struct K;\n\npub fn f(c: bool) {\n    if c {\n        a(1, 2, 3);\n        b(4, 5, 6);\n    } else {\n        d();\n    }\n}\n";
const EXIT_NEW: &str = "pub trait T {\n    fn g(&self);\n}\n\npub struct K;\n\npub fn f(c: bool) {\n    d();\n}\n\nimpl T for K {\n    fn g(&self) {\n        a(1, 2, 3);\n        b(4, 5, 6);\n    }\n}\n";

/// A move out of code that a different statement removes takes its code first.
#[test]
fn a_move_out_of_removed_code_is_true() {
    tree(
        EXIT_OLD,
        EXIT_NEW,
        "add impl { T for K }\nmove { a(1, 2, 3); b(4, 5, 6); } to fn g in impl { T for K };\nin fn f { replace { if c { … } else { $d } } => { $d } }",
    )
    .equal();
    // The code that leaves its block is a hole: the replace that writes `d();` again is coarse.
    tree(
        EXIT_OLD,
        EXIT_NEW,
        "add impl { T for K }\nmove { a(1, 2, 3); b(4, 5, 6); } to fn g in impl { T for K };\nin fn f { replace { if c { … } else { d(); } } => { d(); } }",
    )
    .not_equal("the equal elements leave their block");
    // Control: with no move, the `add` writes the code again: a note with its two places.
    let (text, accepted) = tree(
        EXIT_OLD,
        EXIT_NEW,
        "add impl { T for K }\nin fn f { replace { if c { … } else { d(); } } => { d(); } }",
    )
    .measured();
    assert!(!accepted && text.contains("possibly moved: old src/lib.rs:"), "{text}");
    // A move into an item takes no anchor: the error says what to write.
    tree(EXIT_OLD, EXIT_NEW, "move { a(1, 2, 3); } to trait T after { fn g … }").not_equal("a move into an item takes its place");
}
