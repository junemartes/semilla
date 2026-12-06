//! The tests of part 5j: the COARSE answer, code that a hole carries to a different depth, a
//! move out of code that a different statement removes.

use crate::tests_map::Tree;

fn tree(old: &'static str, new: &'static str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(Box::new([("src/lib.rs", old)])),
        new: Box::leak(Box::new([("src/lib.rs", new)])),
        intent,
    }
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
