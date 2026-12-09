//! The tests of part 5m: a provided trait method made from a declaration and an impl body,
//! the inner statements of a copy, `inline let`, and the count of small equal elements.

use crate::tests::Case;
use crate::tests_map::Tree;

const DECL_OLD: &str = "pub trait S {\n    /// Doc of a.\n    fn a(&self) -> u8\n    where\n        Self: Sized;\n    fn b(&self) -> u8;\n}\n\nimpl S for u8 {\n    fn a(&self) -> u8\n    where\n        Self: Sized,\n    {\n        let x = *self + 1;\n        x * 2\n    }\n    fn b(&self) -> u8 {\n        3\n    }\n}\n";
const DECL_NEW: &str = "pub trait S {\n    fn b(&self) -> u8;\n}\n\npub trait I {\n    /// Doc of a.\n    fn a(&self) -> u8\n    where\n        Self: Sized,\n    {\n        let x = *self + 1;\n        x * 2\n    }\n}\n\nimpl S for u8 {\n    fn b(&self) -> u8 {\n        3\n    }\n}\n";
const DECL_STAYS: &str = "pub trait S {\n    /// Doc of a.\n    fn a(&self) -> u8\n    where\n        Self: Sized,\n    {\n        let x = *self + 1;\n        x * 2\n    }\n    fn b(&self) -> u8;\n}\n\nimpl S for u8 {\n    fn b(&self) -> u8 {\n        3\n    }\n}\n";

fn decl(new: &'static str, intent: &'static str) -> Case {
    Case { old: DECL_OLD, new, intent }
}

/// The declaration moves to a new trait, and the body of the impl method moves into it.
#[test]
fn a_declaration_takes_the_body_of_an_impl_method() {
    let intent = "add trait I\nmove fn a in trait S to trait I\nmove { let x = …; x * 2 } to fn a in trait I\nremove fn a in impl { S for u8 }";
    let (text, equal) = decl(DECL_NEW, intent).check();
    assert!(equal, "{text}");
    assert!(
        !text.contains("no effect"),
        "the move takes its code out of the removed method first:\n{text}"
    );
    let pairs = Tree {
        old: &[("src/lib.rs", DECL_OLD)],
        new: &[("src/lib.rs", DECL_NEW)],
        intent,
    }
    .pairs();
    for line in [
        "moved and changed src/lib.rs:2-5 trait S > fn a -> src/lib.rs:6-13 trait I > fn a by 2,3",
        "moved src/lib.rs:14 impl S for u8 > fn a > stmt `let x = *self + …` -> src/lib.rs:11 trait I > fn a > stmt `let x = *self + …`",
        "removed src/lib.rs:10-16 impl S for u8 > fn a -> -",
    ] {
        assert!(pairs.contains(line), "`{line}` is not in:\n{pairs}");
    }
    // The declaration stays in its trait.
    decl(
        DECL_STAYS,
        "move { let x = …; x * 2 } to fn a in trait S\nremove fn a in impl { S for u8 }",
    )
    .equal();
    // `doc fn a` inside the move names the moved declaration.
    let docs = DECL_NEW.replace("Doc of a.", "Doc of a, new.");
    let docs: &'static str = Box::leak(docs.into_boxed_str());
    decl(
        docs,
        "add trait I\nmove fn a in trait S to trait I { doc fn a }\nmove { let x = …; x * 2 } to fn a in trait I\nremove fn a in impl { S for u8 }",
    )
    .equal();
}

const LET_OLD: &str = "#[test]\nfn t() {\n    let a = level(3, 4);\n    let b = other(5);\n    assert_eq!(a, 7);\n    assert!(b > 2);\n}\n";
const LET_NEW: &str = "#[test]\nfn t() {\n    assert_eq!(level(3, 4), 7);\n    assert!(other(5) > 2);\n}\n";

#[test]
fn the_value_of_a_variable_takes_the_place_of_its_one_use() {
    let intent = "in fn t {\n    inline let a\n    inline let b\n}";
    Case {
        old: LET_OLD,
        new: LET_NEW,
        intent,
    }
    .equal();
    let pairs = Tree {
        old: &[("src/lib.rs", LET_OLD)],
        new: &[("src/lib.rs", LET_NEW)],
        intent,
    }
    .pairs();
    assert!(
        pairs.contains("removed src/lib.rs:3 fn t > stmt `let a = level(3 …` -> - by 1"),
        "{pairs}"
    );
    // Controls: no such variable; a variable with two uses.
    Case {
        old: LET_OLD,
        new: LET_NEW,
        intent: "inline let c",
    }
    .not_equal("the scope has 0 `let c`; one is needed");
    Case {
        old: "fn t() {\n    let a = g();\n    f(a);\n    h(a);\n}\n",
        new: "fn t() {\n    f(g());\n    h(g());\n}\n",
        intent: "inline let a",
    }
    .not_equal("`a` has 2 uses after its `let`; one is needed");
}

#[test]
fn inlining_a_local_preserves_the_name_of_a_shorthand_field() {
    Case {
        old: "fn f() { let ranges = collect(); save(S { ranges: other }); save(S { ranges }); }",
        new: "fn f() { save(S { ranges: other }); save(S { ranges: collect() }); }",
        intent: "inline let ranges",
    }
    .equal();
}

/// A small element that moves to a different file is accepted as removed and added, and the
/// check counts it.
#[test]
fn the_check_counts_small_elements_that_are_removed_and_added_with_equal_tokens() {
    let tree = |intent| Tree {
        old: &[
            ("src/a.rs", "m!(a);\n\npub fn f() -> u8 {\n    1\n}\n"),
            ("src/b.rs", "pub fn g() -> u8 {\n    2\n}\n"),
        ],
        new: &[
            ("src/a.rs", "pub fn f() -> u8 {\n    1\n}\n"),
            ("src/b.rs", "m!(a);\n\npub fn g() -> u8 {\n    2\n}\n"),
        ],
        intent,
    };
    let said = "1 elements are removed and added with equal tokens under two statements (a note: code that possibly moved, no definition); say `move` where the code moved, or a statement inside an old element that stays and changes\n  possibly moved: old src/a.rs:1 = new src/b.rs:1: `m!(a);`";
    let (text, accepted) = tree("file \"src/a.rs\" { remove { m!(a); } }\nfile \"src/b.rs\" { add { m!(a); } }").check();
    assert!(accepted, "{text}");
    let pairs = tree("file \"src/a.rs\" { remove { m!(a); } }\nfile \"src/b.rs\" { add { m!(a); } }").pairs();
    assert!(
        pairs.contains("removed src/a.rs:1 item `m!(a);` -> - by 1 (small: equal tokens on the other side)"),
        "{pairs}"
    );
    assert!(pairs.contains(said), "{pairs}");
    let pairs = tree("move { m!(a); } to file \"src/b.rs\"").pairs();
    assert!(!pairs.contains("small"), "{pairs}");
}
