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

#[test]
fn a_declaration_takes_a_body_only_from_a_move_and_only_in_a_trait() {
    // Control: the remove alone leaves the declaration with no body.
    decl(DECL_STAYS, "remove fn a in impl { S for u8 }").not_equal("DIFFERS");
    // Control: a `replace` of the declaration writes the old statements again: coarse.
    decl(DECL_STAYS, "replace fn a in trait S\nremove fn a in impl { S for u8 }").not_equal("COARSE");
    // Control: a fn of an impl with the head of a trait declaration is no declaration.
    let old = "pub trait T {\n    fn g(&self);\n}\n\npub struct K;\n\nfn f() {\n    a(1, 2, 3);\n}\n";
    let new =
        "pub trait T {\n    fn g(&self);\n}\n\npub struct K;\n\nfn f() {}\n\nimpl T for K {\n    fn g(&self) {\n        a(1, 2, 3);\n    }\n}\n";
    Case {
        old,
        new,
        intent: "add impl { T for K }\nmove { a(1, 2, 3); } to fn g in impl { T for K }",
    }
    .equal();
}

const COPY_OLD: &str = "pub struct K;\n\nimpl K {\n    /// Gets the level.\n    pub fn level<'a>(&self, x: &'a u8) -> u8 {\n        let y = g(x);\n        y + 1\n    }\n}\n";
const COPY_NEW: &str = "pub struct K;\n\nimpl K {\n    /// Gets the level.\n    pub fn level<'a>(&self, x: &'a u8) -> u8 {\n        let y = g(x);\n        y + 1\n    }\n\n    /// Gets the raw level.\n    pub fn raw_level<'a, 'b>(&self, x: &'a u8, _z: &'b u8) -> u8 {\n        let y = h(x);\n        y + 1\n    }\n}\n";

fn copy(intent: &'static str) -> Case {
    Case {
        old: COPY_OLD,
        new: COPY_NEW,
        intent,
    }
}

#[test]
fn the_inner_statements_of_a_copy_change_the_copy() {
    copy("copy fn level to raw_level {\n    doc fn raw_level\n    add { 'b }\n    add { _z: &'b u8 }\n    rename g => h\n}").equal();
    copy("copy fn level to raw_level {\n    doc fn level\n    add { 'b }\n    add { _z: &'b u8 }\n    rewrite { g(x) } => { h(x) }\n}").equal();
    // A replace of the head writes the new name; it is coarse, as each replace with equal parts.
    copy("copy fn level to raw_level {\n    doc fn raw_level\n    replace { pub fn level<'a>(&self, x: &'a u8) -> u8 } => { pub fn raw_level<'a, 'b>(&self, x: &'a u8, _z: &'b u8) -> u8 }\n    rename g => h\n}")
        .not_equal("COARSE");
    // Controls: a doc of a different item, and an edit that is missing.
    copy("copy fn level to raw_level {\n    doc fn other\n    add { 'b }\n    add { _z: &'b u8 }\n    rename g => h\n}")
        .not_equal("the old tree has no fn `other` in the scope");
    copy("copy fn level to raw_level {\n    doc fn raw_level\n    add { 'b }\n    add { _z: &'b u8 }\n}").not_equal("DIFFERS");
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
