//! The tests of a new node under the comment of an old node, and of the separator of a
//! removed list element with docs and attributes.

use crate::tests_map::Tree;

/// One file in each tree, with an intent file.
fn tree(old: &str, new: &str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(vec![("src/lib.rs", &*Box::leak(old.into()))].into_boxed_slice()),
        new: Box::leak(vec![("src/lib.rs", &*Box::leak(new.into()))].into_boxed_slice()),
        intent,
    }
}

const NAMES: &str = "mod inner {\n    // The names.\n    pub fn f() {}\n}\n";

#[test]
fn an_added_node_takes_the_comment_of_the_old_node_at_its_place() {
    let new = "mod inner {\n    // The names.\n    use std::fmt;\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }").equal();
    tree(NAMES, new, "add { use std::fmt; } before { pub fn f() {} }").equal();
    // The comment is one comment: a statement that removes it makes the result differ.
    tree(NAMES, new, "add { use std::fmt; }\ncomment \"The names.\" => \"\"").not_equal("DIFFERS");
}

#[test]
fn an_added_node_with_its_own_comment_leaves_the_old_comment() {
    // Control: the new tree has the comment above the old node too, so it is a new comment.
    let new = "mod inner {\n    // The names.\n    use std::fmt;\n    // The names.\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }").equal();
    // Control: a different comment above the added node.
    let new = "mod inner {\n    // The format.\n    use std::fmt;\n    // The names.\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }").equal();
    // Control: the node goes above the comment, which stays with the old node.
    let new = "mod inner {\n    use std::fmt;\n    // The names.\n    pub fn f() {}\n}\n";
    tree(NAMES, new, "add { use std::fmt; }").equal();
    // Control: a removed owner takes its comment, and the added node has its own.
    let new = "mod inner {\n    // The names.\n    pub fn g() {}\n}\n";
    tree(NAMES, new, "remove fn f\nadd fn g").equal();
}

const TOOLS: &str = "mod tools;\n\npub fn g() {}\n";

#[test]
fn a_visibility_is_named_by_its_item() {
    let new = "pub mod tools;\n\npub fn g() {}\n";
    tree(TOOLS, new, "add { pub } before { mod tools; }").equal();
    tree(TOOLS, new, "in mod tools { add { pub } }").equal();
    // An equal visibility of an other item is no site.
    tree(TOOLS, new, "add { pub }").equal();
    // Control: the whole element is a coarser form, still true.
    tree(TOOLS, new, "replace { mod tools; } => { pub mod tools; }").equal();
    // A removed and a changed visibility are named by the scope of their item.
    tree(new, TOOLS, "in mod tools { remove { pub } }").equal();
    let changed = "pub(crate) mod tools;\n\npub fn g() {}\n";
    tree(new, changed, "in mod tools { replace { pub } => { pub(crate) } }").equal();
    // Control: with no scope, the old `pub` fits two sites.
    tree(new, TOOLS, "remove { pub }").not_equal("fits 2 sites");
}

const METHODS: &str = "pub struct S;\n\nimpl S {\n    pub(crate) fn a() {}\n\n    /// Doc.\n    #[inline]\n    fn statements() -> u8 {\n        1\n    }\n\n    pub(crate) fn b() {}\n}\n";

#[test]
fn a_visibility_goes_after_the_docs_and_attributes_of_its_item() {
    let new = METHODS.replace("    fn statements", "    pub(crate) fn statements");
    tree(METHODS, &new, "add { pub(crate) } before { fn statements … }").equal();
    tree(METHODS, &new, "in fn statements { add { pub(crate) } }").equal();
    tree(METHODS, &new, "in impl { S } { add { pub(crate) } }").equal();
    // Control: an item whose visibility is new code too is a site of its own.
    let both = new.replace("    pub(crate) fn a()", "    pub fn a()");
    tree(
        METHODS,
        &both,
        "add { pub(crate) } before { fn statements … }\nin fn a { replace { pub(crate) } => { pub } }",
    )
    .equal();
}

const KINDS: &str = "pub enum K {\n    A,\n    Other,\n}\n";

#[test]
fn a_variant_that_gets_fields_is_a_changed_element() {
    let new = "pub enum K {\n    A,\n    Other(char),\n}\n";
    tree(KINDS, new, "replace { Other } => { Other(char) }").equal();
    tree(KINDS, new, "add { (char) }").not_equal("say the change of the element with `replace { Other } => { Other(char) }`");
    // Control: a record variant.
    let new = "pub enum K {\n    A,\n    Other { c: char },\n}\n";
    tree(KINDS, new, "replace { Other } => { Other { c: char } }").equal();
    tree(KINDS, new, "add { { c: char } }").not_equal("`replace { Other } => { Other { c: char } }`");
    // Control: a long element is shown cut, and its old side is `OLD`.
    let new = "pub enum K {\n    A,\n    Other(char, u8, u16, u32, u64),\n}\n";
    tree(KINDS, new, "add { (char, u8, u16, u32, u64) }").not_equal("`replace { OLD } => {");
}

#[test]
fn a_removed_variant_with_docs_and_an_attribute_takes_its_separator() {
    let old = "pub enum M {\n    A,\n    /// d\n    #[cfg(all())]\n    B,\n    C,\n}\n";
    let new = "pub enum M {\n    A,\n    C,\n}\n";
    tree(old, new, "remove { B }").equal();
    tree(old, new, "remove { B, }").equal();
    // Control: the last element with no `,` after it.
    let old = "pub enum M {\n    A,\n    /// d\n    #[cfg(all())]\n    B\n}\n";
    tree(old, "pub enum M {\n    A,\n}\n", "remove { B }").equal();
    // Control: on one line, with a comment at the end of its line.
    let old = "pub enum M {\n    A,\n    /// d\n    #[cfg(all())] B, // b\n    C,\n}\n";
    tree(old, new, "remove { B }").equal();
}

const SIZE: &str = "pub fn size(n: usize) -> usize {\n    n\n}\n";

#[test]
fn an_anchor_names_a_list_element_before_a_node() {
    let new = "pub fn size(n: usize) -> usize {\n    let m = n + 1;\n    n\n}\n";
    tree(SIZE, new, "add { let m = n + 1; } before { n }").equal();
    tree(SIZE, new, "add { let m = n + 1; } before { $e:expr }").equal();
    // Control: a parameter is a list element too; its anchor names the parameter.
    let new = "pub fn size(k: u8, n: usize) -> usize {\n    n\n}\n";
    tree(SIZE, new, "add { k: u8 } before { n: usize }").equal();
    // Control: a hole with no kind fits the whole item, an element of the file.
    let new = "pub fn size(n: usize) -> usize {\n    let m = n + 1;\n    n\n}\n";
    tree(SIZE, new, "add { let m = n + 1; } before { $e }").not_equal("FALSE");
}

const DOCS: &str = "/// The first line.\n/// The second line.\npub fn f() {}\n";

#[test]
fn a_text_that_ends_with_a_line_end_fits_the_end_of_a_line() {
    let new = "/// The first line, new.\n/// The second line.\npub fn f() {}\n";
    tree(DOCS, new, "text \"first line.\\n\" => \"first line, new.\\n\"").equal();
    // The end of the last line of a run, with no next doc line.
    let new = "/// The first line.\n/// The second line, new.\npub fn f() {}\n";
    tree(DOCS, new, "text \"second line.\\n\" => \"second line, new.\\n\"").equal();
    // Control: the text fits each end of a line.
    let new = "/// The first line, new.\n/// The second line, new.\npub fn f() {}\n";
    tree(DOCS, new, "text \"line.\\n\" => \"line, new.\\n\"").equal();
    // Control: a text in the middle of a line does not fit with a line end.
    tree(DOCS, new, "text \"The\\n\" => \"A\\n\"").not_equal("holds the text");
}

const TRIM: &str = "pub fn f(a: &str) -> usize {\n    let src = a.trim();\n    let n = src.len();\n    n + 1\n}\n";

#[test]
fn a_second_equal_statement_can_be_added_alone() {
    let new = "pub fn f(a: &str) -> usize {\n    let src = a.trim();\n    let n = src.len();\n    let src = a.trim();\n    n + src.len()\n}\n";
    tree(TRIM, new, "add { let src = a.trim(); }\nreplace { n + 1 } => { n + src.len() }").equal();
    tree(
        TRIM,
        new,
        "add { let src = a.trim(); } after { let n = src.len(); }\nreplace { n + 1 } => { n + src.len() }",
    )
    .equal();
    // Control: the anchor on the other side of the new node.
    tree(
        TRIM,
        new,
        "add { let src = a.trim(); } before { n + 1 }\nreplace { n + 1 } => { n + src.len() }",
    )
    .equal();
    // Control: an anchor that is not next to the new node is false.
    tree(
        TRIM,
        new,
        "add { let src = a.trim(); } after { let src = a.trim(); }\nreplace { n + 1 } => { n + src.len() }",
    )
    .not_equal("FALSE");
}

#[test]
fn the_elements_of_a_tuple_and_the_arguments_of_a_call_are_parts_of_an_expression() {
    // An expression is no list element: the unit is the statement, and it is not coarse.
    let old = "pub fn f(a: std::ops::Range<usize>, j: u8) -> Option<(usize, u8, u8)> {\n    return Some((a.end - a.start, 1, g(j)));\n}\n";
    let new = old.replace(", 1, g", ", 0, g");
    tree(
        old,
        &new,
        "replace { return Some((a.end - a.start, 1, g(j))); } => { return Some((a.end - a.start, 0, g(j))); }",
    )
    .equal();
    // Control: the arguments of a call.
    let old = "pub fn f(x: u8, y: u8) -> u8 {\n    h(x, 1, y)\n}\n";
    tree(old, &old.replace("x, 1, y", "x, 0, y"), "replace { h(x, 1, y) } => { h(x, 0, y) }").equal();
    // Control: the equal parameters of a function are equal list elements.
    tree(
        old,
        &old.replace("y: u8)", "y: u16)"),
        "replace { fn f(x: u8, y: u8) } => { fn f(x: u8, y: u16) }",
    )
    .not_equal("COARSE");
}

const IMPORTS: &str = "use std::collections::{BTreeMap, BTreeSet};\n\npub fn f() -> usize {\n    BTreeMap::<u8, u8>::new().len() + BTreeSet::<u8>::new().len()\n}\n\npub fn g() -> u8 {\n    1\n}\n";

/// The old file `src/a.rs`, and a new `src/a.rs` with a new file `src/b.rs`.
fn split(b: &'static str, intent: &'static str) -> Tree {
    Tree {
        old: Box::leak(vec![("src/lib.rs", "mod a;\n"), ("src/a.rs", IMPORTS)].into_boxed_slice()),
        new: Box::leak(
            vec![
                ("src/lib.rs", "mod a;\nmod b;\n"),
                ("src/a.rs", "pub fn g() -> u8 {\n    1\n}\n"),
                ("src/b.rs", b),
            ]
            .into_boxed_slice(),
        ),
        intent,
    }
}

#[test]
fn an_equal_use_item_in_a_new_scope_is_a_new_declaration() {
    let b = "use std::collections::{BTreeMap, BTreeSet};\n\npub fn h() -> usize {\n    BTreeMap::<u8, u16>::new().len() + BTreeSet::<u16>::new().len()\n}\n";
    let intent = "file \"src/lib.rs\" {\n    add { mod b; }\n}\nfile \"src/a.rs\" {\n    remove { use std::collections::{BTreeMap, BTreeSet}; }\n    remove fn f\n}\nadd file \"src/b.rs\"\n";
    split(b, intent).equal();
    // Control: an equal function in the new file is the same code at a new place.
    let b = "use std::collections::{BTreeMap, BTreeSet};\n\npub fn f() -> usize {\n    BTreeMap::<u8, u8>::new().len() + BTreeSet::<u8>::new().len()\n}\n";
    split(b, intent).not_equal("COARSE");
    // Control: the move of the function says it, and the `use` items stay two declarations.
    let intent = "file \"src/lib.rs\" {\n    add { mod b; }\n}\nfile \"src/a.rs\" {\n    remove { use std::collections::{BTreeMap, BTreeSet}; }\n}\nadd file \"src/b.rs\" {\n    add { use std::collections::{BTreeMap, BTreeSet}; }\n}\nmove { pub fn f … } to file \"src/b.rs\"\n";
    split(b, intent).equal();
}

const PLACES: &str = "#[derive(Default)]\npub struct Places {\n    pub a: u8,\n    pub copy: bool,\n}\n\npub fn f() -> Places {\n    Places {\n        a: 1,\n        copy: false,\n    }\n}\n";

#[test]
fn the_rest_of_a_struct_expression_takes_no_separator_after_it() {
    let new = PLACES.replace("copy: false,\n", "copy: false,\n        ..Places::default()\n");
    tree(PLACES, &new, "add { ..Places::default() }").equal();
    tree(PLACES, &new, "add { ..Places::default() } after { copy: false }").equal();
    // Control: with no `,` after the last field, the rest takes one before it.
    let old = PLACES.replace("copy: false,\n", "copy: false\n");
    tree(&old, &new, "add { ..Places::default() }").equal();
    // Control: the rest of a struct pattern.
    let old = "pub struct P {\n    pub a: u8,\n    pub b: u8,\n}\n\npub fn g(p: P) -> u8 {\n    let P { a, b: _ } = p;\n    a\n}\n";
    let new = old.replace("let P { a, b: _ }", "let P { a, .. }");
    tree(old, &new, "remove { b: _ }\nadd { .. }").equal();
}

const CLOSURE: &str = "pub fn g(x: u8) -> u8 {\n    x\n}\n\npub fn f() -> u8 {\n    let c = |a: u8, b: u8| a + b;\n    c(1, 2) + g(1)\n}\n";

#[test]
fn a_file_that_differs_says_that_its_coarse_check_did_not_run() {
    let new = CLOSURE.replace("a + b", "a * b").replace("g(1)", "g(3)");
    let coarse = "replace { |a: u8, b: u8| a + b } => { |a: u8, b: u8| a * b }\nreplace { g(1) } => { g(3) }";
    tree(CLOSURE, &new, coarse).not_equal("COARSE: it pairs 2 old element(s)");
    let false_one = "replace { |a: u8, b: u8| a + b } => { |a: u8, b: u8| a * b }\nreplace { g(2) } => { g(3) }";
    tree(CLOSURE, &new, false_one).not_equal("file \"src/lib.rs\": the coarse check of this file did not run");
    // Control: a false statement in a file that is still equal keeps the coarse check.
    let other = "replace { |a: u8, b: u8| a + b } => { |a: u8, b: u8| a * b }\nreplace { g(1) } => { g(3) }\nrename zz => yy";
    tree(CLOSURE, &new, other).not_equal("COARSE: it pairs 2 old element(s)");
}

const WRAPPED: &str =
    "pub fn g(x: u8) -> u8 {\n    x\n}\n\npub fn h(x: u8) -> u8 {\n    x\n}\n\npub fn f(x: u8, t: bool) -> u8 {\n    let d = g(x);\n    d\n}\n";

#[test]
fn old_code_in_the_new_code_of_a_wrap_names_the_wrap() {
    // `Tree::check` asserts that each pair that is not kept names a statement.
    let new = WRAPPED.replace("let d = g(x);", "let d = if t { h(g(x)) } else { g(x) };");
    let wrap = "wrap { g(x) } => { if t { h(g(x)) } else { … } }";
    tree(WRAPPED, &new, wrap).equal();
    assert!(tree(WRAPPED, &new, wrap).pairs().contains("expr `g(x)` by 1"));
    // Control: the written copy after the `…`.
    let new = WRAPPED.replace("let d = g(x);", "let d = if t { g(x) } else { h(g(x)) };");
    tree(WRAPPED, &new, "wrap { g(x) } => { if t { … } else { h(g(x)) } }").equal();
    // Control: the written copy in a nested call.
    let new = WRAPPED.replace("let d = g(x);", "let d = if t { h(h(g(x))) } else { g(x) };");
    tree(WRAPPED, &new, "wrap { g(x) } => { if t { h(h(g(x))) } else { … } }").equal();
}
