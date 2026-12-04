//! The tests of old code inside the new code of a statement, of a module file that becomes an
//! inline module, and of the forms of a removed comment, a removed variant, and a visibility.

use crate::tests_map::Tree;

/// One file in each tree, with an intent file.
fn tree(old: &str, new: &str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(vec![("src/lib.rs", &*Box::leak(old.into()))].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", &*Box::leak(new.into()))].into_boxed_slice()),
        intent,
    }
}

const LET: &str = "fn f(t: bool, x: u8) -> u8 {\n    let y = g(x, |v| v + 1);\n    y\n}\n";
const WRAPPED: &str =
    "fn f(t: bool, x: u8) -> u8 {\n    let y = if t {\n        h(g(x, |v| v + 1))\n    } else {\n        g(x, |v| v + 1)\n    };\n    y\n}\n";

#[test]
fn old_code_inside_the_new_code_of_a_wrap_is_the_old_node() {
    let pairs = tree(LET, WRAPPED, "wrap { g(x, |v| v + 1) } => { if t { h(g(x, |v| v + 1)) } else { … } }").pairs();
    assert!(
        pairs.contains(
            "moved src/lib.rs:2 fn f > stmt `let y = g(x …` > expr `g(x, |v …` -> src/lib.rs:5 fn f > stmt `let y = if t { …` > expr `g(x, |v …` by 1"
        ),
        "{pairs}"
    );
    // The written copy is new code.
    assert!(
        pairs.contains("added - -> src/lib.rs:3 fn f > stmt `let y = if t { …` > expr `h(g(x, …` by 1"),
        "{pairs}"
    );
}

#[test]
fn old_code_that_is_a_list_element_keeps_its_pair() {
    // Control: the old code is the tail of the body, an element of its own.
    let old = "fn f(t: bool, x: u8) -> u8 {\n    g(x)\n}\n";
    let new = "fn f(t: bool, x: u8) -> u8 {\n    if t {\n        h(g(x))\n    } else {\n        g(x)\n    }\n}\n";
    let pairs = tree(old, new, "wrap { g(x) } => { if t { h(g(x)) } else { … } }").pairs();
    assert!(pairs.contains("moved src/lib.rs:2 fn f > expr `g(x)` -> src/lib.rs:5"), "{pairs}");
    // Control: a hole whose new element has a written token is a part of a changed pair.
    let new = "fn f(t: bool, x: u8) -> u8 {\n    g(x, |v| v + 1);\n    0\n}\n";
    let pairs = tree(LET, new, "replace { let y = $e; y } => { $e; 0 }").pairs();
    assert!(
        pairs.contains("changed src/lib.rs:2 fn f > stmt `let y = g(x …` -> src/lib.rs:2 fn f > stmt `g(x, |v …` by 1"),
        "{pairs}"
    );
    assert!(!pairs.contains("moved src"), "{pairs}");
}

#[test]
fn the_statement_of_held_old_code_does_not_depend_on_the_order() {
    // Two statements write the new parent: the hole of the `wrap` holds the old code.
    let new = WRAPPED.replace("let y", "let z").replace("    y\n}", "    z\n}");
    let first = Box::leak(new.clone().into_boxed_str());
    for intent in [
        "rename y => z\nwrap { g(x, |v| v + 1) } => { if t { h(g(x, |v| v + 1)) } else { … } }",
        "wrap { g(x, |v| v + 1) } => { if t { h(g(x, |v| v + 1)) } else { … } }\nrename y => z",
    ] {
        let pairs = tree(LET, first, intent).pairs();
        let wrap = if intent.starts_with("wrap") { "by 1" } else { "by 2" };
        assert!(pairs.contains(&format!("> expr `g(x, |v …` {wrap}")), "{pairs}");
    }
}

const ROOT: &str = "//! The crate.\n\nmod a;\n\npub fn top() -> u8 {\n    a::x()\n}\n";
const FILE_A: &str = "//! The module a.\n\n/// The x.\npub fn x() -> u8 {\n    1\n}\n\n// The y.\nfn y() {}\n";
const INLINE: &str = "//! The crate.\n\nmod a {\n    //! The module a.\n\n    /// The x.\n    pub fn x() -> u8 {\n        1\n    }\n\n    // The y.\n    fn y() {}\n}\n\npub fn top() -> u8 {\n    a::x()\n}\n";

/// Two trees of a few files, with an intent file.
fn files(old: &[(&'static str, &str)], new: &[(&'static str, &str)], intent: &'static str) -> Tree {
    let leak = |list: &[(&'static str, &str)]| -> &'static [(&'static str, &'static str)] {
        Box::leak(
            list.iter()
                .map(|(path, text)| (*path, &*Box::leak((*text).into())))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        )
    };
    Tree {
        old: leak(old),
        new: leak(new),
        intent,
    }
}

#[test]
fn a_module_file_becomes_an_inline_module() {
    let tree = files(
        &[("src/lib.rs", ROOT), ("src/a.rs", FILE_A)],
        &[("src/lib.rs", INLINE)],
        "file \"src/a.rs\" => mod a",
    );
    tree.equal();
    let pairs = tree.pairs();
    assert!(pairs.contains("moved src/a.rs:3-6 fn x -> src/lib.rs:6-9 mod a > fn x by 1"), "{pairs}");
    assert!(pairs.contains("changed src/lib.rs:3 mod a -> src/lib.rs:3-13 mod a by 1"), "{pairs}");
    // An inner statement changes the code of the file.
    let changed = INLINE.replace("        1\n", "        2\n");
    let tree = files(
        &[("src/lib.rs", ROOT), ("src/a.rs", FILE_A)],
        &[("src/lib.rs", &changed)],
        "file \"src/a.rs\" => mod a {\n    in fn x { replace { 1 } => { 2 } }\n}",
    );
    tree.equal();
    assert!(
        tree.pairs()
            .contains("moved and changed src/a.rs:5 fn x > expr `1` -> src/lib.rs:8 mod a > fn x > expr `2` by 1,2")
    );
}

#[test]
fn an_inline_module_becomes_a_module_file() {
    let tree = files(
        &[("src/lib.rs", INLINE)],
        &[("src/lib.rs", ROOT), ("src/a.rs", FILE_A)],
        "mod a => file \"src/a.rs\"",
    );
    tree.equal();
    assert!(tree.pairs().contains("moved src/lib.rs:6-9 mod a > fn x -> src/a.rs:3-6 fn x by 1"));
    // Control: the module file of `mod a;` in `src/lib.rs` is `src/a.rs`, not `src/b/a.rs`.
    let tree = files(
        &[("src/lib.rs", INLINE)],
        &[("src/lib.rs", ROOT), ("src/b/a.rs", FILE_A)],
        "mod a => file \"src/b/a.rs\"",
    );
    tree.not_equal("the old tree has no `mod a { … }` whose module file is \"src/b/a.rs\"");
}

#[test]
fn a_module_file_needs_its_declaration() {
    // Control: the file of `mod a;` in `src/x.rs` is `src/x/a.rs`.
    let root = "mod x;\n";
    let x = "mod a;\n";
    let inline = "mod a {\n    //! The module a.\n\n    /// The x.\n    pub fn x() -> u8 {\n        1\n    }\n\n    // The y.\n    fn y() {}\n}\n";
    let old = [("src/lib.rs", root), ("src/x.rs", x), ("src/x/a.rs", FILE_A)];
    files(&old, &[("src/lib.rs", root), ("src/x.rs", inline)], "file \"src/x/a.rs\" => mod a").equal();
    // Control: the new tree keeps the file.
    files(
        &old,
        &[("src/lib.rs", root), ("src/x.rs", inline), ("src/x/a.rs", FILE_A)],
        "file \"src/x/a.rs\" => mod a",
    )
    .not_equal("the new tree still has \"src/x/a.rs\"");
}

const NAMES: &str = "mod inner {\n    // The names.\n    pub fn f() {}\n}\n";

#[test]
fn each_form_of_a_new_node_and_a_removed_comment_has_a_true_answer() {
    // The comment ends above the new node.
    let new = "mod inner {\n    // The names.\n    use std::fmt;\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }").equal();
    tree(NAMES, new, "add { use std::fmt; }\ncomment \"The names.\" => \"\"").equal();
    tree(
        NAMES,
        new,
        "comment \"The names.\" => \"\"\nadd { use std::fmt; } before { pub fn f() {} }",
    )
    .equal();
    // Control: the comment goes away and the new node has none.
    let new = "mod inner {\n    use std::fmt;\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }\ncomment \"The names.\" => \"\"").equal();
    // Control: a changed comment stays, with its new text, and the added node goes under it.
    let new = "mod inner {\n    // The names, new.\n    use std::fmt;\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }\ncomment \"The names.\" => \"// The names, new.\"").equal();
}

const TOOLS: &str = "mod tools;\n\npub fn g() {}\n";

#[test]
fn the_three_edits_of_a_visibility_name_one_that_changes() {
    let public = "pub mod tools;\n\npub fn g() {}\n";
    tree(public, TOOLS, "remove { pub }").equal();
    let changed = "pub(crate) mod tools;\n\npub fn g() {}\n";
    tree(public, changed, "replace { pub } => { pub(crate) }").equal();
    tree(TOOLS, public, "add { pub }").equal();
    // Control: two visibilities that change are two sites.
    let none = "mod tools;\n\nfn g() {}\n";
    tree(public, none, "remove { pub }").not_equal("fits 2 sites");
}
