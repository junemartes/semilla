//! The tests of part 5i: an edit of the old item does not change its copy, the targets of a
//! move, and the forms that stopped a real file.

use crate::tests::Case;
use crate::tests_map::Tree;

const COPY_OLD: &str = "pub struct S;\n\nimpl S {\n    pub fn a(&self) -> u8 {\n        let x = 1 + 2 + 3;\n        x * 2\n    }\n\n    pub fn c(&self) -> u8 {\n        0\n    }\n}\n";
const COPY_NEW: &str = "pub struct S;\n\nimpl S {\n    #[inline]\n    pub fn a(&self) -> u8 {\n        let x = 1 + 2 + 3;\n        x * 2\n    }\n\n    #[inline]\n    pub fn b(&self) -> u8 {\n        let x = 1 + 2 + 3;\n        x * 3\n    }\n\n    pub fn c(&self) -> u8 {\n        0\n    }\n}\n";

/// A copy is made from the old item. An `add` outside the copy changes only the old item, so
/// the file differs at the copy, and the file line names the statement that must also be
/// inside the `copy`.
#[test]
fn an_edit_outside_a_copy_is_named_where_the_copy_differs() {
    Case {
        old: COPY_OLD,
        new: COPY_NEW,
        intent: "copy fn a to b { replace { x * 2 } => { x * 3 } }\nin fn a { add { #[inline] } before { pub fn a … } }",
    }
    .not_equal("statement 3 changes the old item at this place, and a statement outside a copy does not change the copy");
    // Control: the attribute of the copy is stated inside the copy.
    Case {
        old: COPY_OLD,
        new: COPY_NEW,
        intent: "copy fn a to b { replace { x * 2 } => { x * 3 } add { #[inline] } }\nin fn a { add { #[inline] } before { pub fn a … } }",
    }
    .equal();
    // Control: the copy goes before the old item, and the two attributes are inside and
    // outside the copy.
    Case {
        old: COPY_OLD,
        new: "pub struct S;\n\nimpl S {\n    #[inline]\n    pub fn b(&self) -> u8 {\n        let x = 1 + 2 + 3;\n        x * 3\n    }\n\n    #[inline]\n    pub fn a(&self) -> u8 {\n        let x = 1 + 2 + 3;\n        x * 2\n    }\n\n    pub fn c(&self) -> u8 {\n        0\n    }\n}\n",
        intent: "copy fn a to b { replace { x * 2 } => { x * 3 } add { #[inline] } }\nadd { #[inline] } before { pub fn a … }",
    }
    .equal();
}

const TWO_OLD: &[(&str, &str)] = &[
    ("src/lib.rs", "pub mod a;\npub mod b;\npub struct S;\n"),
    (
        "src/a.rs",
        "use crate::S;\n\nimpl S {\n    pub fn f(&self) -> u8 {\n        let k = 1 + 2 + 3;\n        k * 2\n    }\n\n    pub fn g(&self) {}\n}\n",
    ),
    ("src/b.rs", "use crate::S;\n\nimpl S {\n    pub fn h(&self) {}\n}\n"),
];
const TWO_NEW: &[(&str, &str)] = &[
    ("src/lib.rs", "pub mod a;\npub mod b;\npub struct S;\n"),
    ("src/a.rs", "use crate::S;\n\nimpl S {\n    pub fn g(&self) {}\n}\n"),
    (
        "src/b.rs",
        "use crate::S;\n\nimpl S {\n    pub fn h(&self) {}\n\n    pub fn f(&self) -> u8 {\n        let k = 1 + 2 + 3;\n        k * 2\n    }\n}\n",
    ),
];

/// A target is a place in the new tree, named with the same scopes as a site: `in file "P"`
/// narrows an impl that two files have.
#[test]
fn the_target_of_a_move_takes_a_file_scope() {
    let tree = |intent| Tree {
        old: TWO_OLD,
        new: TWO_NEW,
        intent,
    };
    tree("move fn f to impl { S } in file \"src/b.rs\"").equal();
    tree("move fn f in file \"src/a.rs\" to impl { S } in file \"src/b.rs\"").equal();
    tree("move fn f to impl { S }").not_equal("the new tree has 2 items `impl { S }`");
    tree("move fn f to impl { S } in file \"src/a.rs\"").not_equal("move: FALSE");
    tree("move fn f to impl { S } in file \"src/c.rs\"").not_equal("move: FALSE");
}

#[test]
fn a_move_into_a_renamed_file_has_one_target_in_either_order() {
    let check = |intent| {
        Tree {
            old: &[("a.rs", "fn source(){ run(); }"), ("before/b.rs", "fn stay(){}")],
            new: &[("a.rs", "fn source(){}"), ("after/b.rs", "fn stay(){} fn target(){ run(); }")],
            intent,
        }
        .equal();
    };
    check(
        r#"file "before/b.rs" => "after/b.rs" { add fn target }
             file "a.rs" { move { run(); } to fn target in file "after/b.rs" }"#,
    );
    check(
        r#"file "a.rs" { move { run(); } to fn target in file "after/b.rs" }
             folder "before" => "after"
             file "after/b.rs" { add fn target }"#,
    );
}

const RUN_OLD: &str = "pub trait D {\n    fn s(&self, c: bool) -> u8;\n}\n\npub struct P;\npub struct K;\n\nimpl D for P {\n    fn s(&self, c: bool) -> u8 {\n        if c {\n            let a = 1 + 2;\n            let b = a * 3;\n            b + 1\n        } else {\n            0\n        }\n    }\n}\n";
const RUN_NEW: &str = "pub trait D {\n    fn s(&self, c: bool) -> u8;\n}\n\npub struct P;\npub struct K;\n\nimpl D for P {\n    fn s(&self, c: bool) -> u8 {\n        if c {\n            K.s(c)\n        } else {\n            0\n        }\n    }\n}\n\nimpl D for K {\n    fn s(&self, _c: bool) -> u8 {\n        let a = 1 + 2;\n        let b = a * 3;\n        b + 1\n    }\n}\n";

/// An extract into a function of a new impl: the impl is an `add` (or text of the extract when
/// it holds only the new function), and the run fills the body of the function in it. The
/// target names its impl with `in`.
#[test]
fn a_run_goes_into_a_function_of_a_new_impl() {
    let case = |intent| Case {
        old: RUN_OLD,
        new: RUN_NEW,
        intent,
    };
    case("add impl { D for K }\nmove { let a = 1 + 2; … b + 1 } => { K.s(c) } to fn s in impl { D for K }").equal();
    // A new impl that holds only the new function and that no statement adds is text of the
    // extract.
    case("move { let a = 1 + 2; … b + 1 } => { K.s(c) } to fn s in impl { D for K }").equal();
    case("add impl { D for K }\nmove { let a = 1 + 2; … b + 1 } => { K.s(c) } to fn s").not_equal("FALSE");
    case("add impl { D for K }\nmove { let a = 1 + 2; … b + 1 } => { K.s(c) } to fn s in impl { D for P }").not_equal("FALSE");
    // A move of the run (with no call) also finds the run in the new function, and the call
    // takes the one gap of the block that the run leaves.
    case("add impl { D for K }\nmove { let a = 1 + 2; … b + 1 } to fn s in impl { D for K }\nadd { K.s(c) }").equal();
}

const NAMES_OLD: &str = "pub struct Core;\npub struct RefMut;\n\nimpl Core {\n    pub fn swap(&mut self, a: usize) {\n        self.other(a);\n    }\n\n    fn other(&mut self, _a: usize) {}\n}\n\nimpl RefMut {\n    pub fn swap(&mut self, a: usize) {\n        let x = a + 1;\n        drop(x);\n    }\n}\n\nfn reserve(n: usize) -> usize {\n    n + 1\n}\n\nimpl RefMut {\n    fn reserve(&self) -> usize {\n        reserve(2)\n    }\n}\n";
const NAMES_NEW: &str = "pub struct Core;\npub struct RefMut;\n\nimpl Core {\n    fn other(&mut self, _a: usize) {}\n\n    pub fn swap(&mut self, a: usize) {\n        let x = a + 1;\n        drop(x);\n    }\n}\n\nimpl RefMut {}\n\nimpl RefMut {\n    fn reserve(&self) -> usize {\n        2 + 1\n    }\n}\n";

/// A name is free again after its item moves away; `remove` and `inline` name an item with
/// twins by its scope; `in file "P"` names the item at the top level of the file.
#[test]
fn an_item_with_twins_is_named_by_its_scope_and_a_moved_name_is_free() {
    let case = |intent| Case {
        old: NAMES_OLD,
        new: NAMES_NEW,
        intent,
    };
    let moves = "remove fn swap in impl { Core }\nmove fn swap in impl { RefMut } to impl { Core }\n";
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    case(leak(format!(
        "{moves}inline fn reserve in file \"src/lib.rs\" into {{ reserve(2) }} {{ rewrite {{ n }} => {{ 2 }} }}"
    )))
    .equal();
    case(leak(format!(
        "{moves}inline fn reserve into {{ reserve(2) }} {{ rewrite {{ n }} => {{ 2 }} }}"
    )))
    .not_equal("or `in file \"P\"` for the item at the top level of the file");
    case(leak(format!("{moves}inline fn reserve in impl {{ RefMut }} into {{ reserve(2) }}"))).not_equal("FALSE");
    // Control: with no move of the other `fn swap`, the new tree still has a `fn swap` there.
    case("remove fn swap in impl { Core }\nin impl { RefMut } { remove fn swap }").not_equal("the new tree still has fn `swap`");
}

/// A run of items moves into a trait: the run is found in the new trait from the twin of its
/// first item to the twin of its last item.
#[test]
fn a_run_of_items_moves_into_a_trait() {
    let case = |intent| Case {
        old: "pub struct S;\n\npub trait T {\n    fn z(&self);\n}\n\nimpl S {\n    fn a(&self) -> u8 {\n        1 + 2\n    }\n\n    fn b(&self) -> u8 {\n        3 + 4\n    }\n\n    fn c(&self) {}\n}\n",
        new: "pub struct S;\n\npub trait T {\n    fn z(&self);\n\n    fn a(&self) -> u8 {\n        1 + 2\n    }\n\n    fn b(&self) -> u8 {\n        3 + 4\n    }\n}\n\nimpl S {\n    fn c(&self) {}\n}\n",
        intent,
    };
    case("move { fn a … fn b(&self) -> u8 { … } } to trait T").equal();
    case("move { fn a … fn b(&self) -> u8 { … } } to impl { S }").not_equal("move: FALSE");
    case("move { fn a … fn c(&self) {} } to trait T").not_equal("move: FALSE");
}

const DECL_OLD: &str = "pub trait A {\n    fn f(&self) -> u8;\n    fn g(&self);\n}\n\npub struct X;\n\nimpl A for X {\n    fn f(&self) -> u8 {\n        1 + 2 + 3\n    }\n    fn g(&self) {}\n}\n";
const DECL_NEW: &str = "pub trait A {\n    fn f(&self) -> u8 {\n        1 + 2 + 3\n    }\n    fn g(&self);\n}\n\npub struct X;\n\nimpl A for X {\n    fn g(&self) {}\n}\n";

/// A declaration gets a body: an `add` of the body block takes the place of the `;`; a body
/// that moves from an impl is a `move` of the method and a `remove` of the declaration.
#[test]
fn a_declaration_gets_a_body() {
    let case = |intent| Case {
        old: DECL_OLD,
        new: DECL_NEW,
        intent,
    };
    case("in trait A { in fn f { add { { 1 + 2 + 3 } } } }\nin impl { A for X } { remove fn f }").equal();
    case("in trait A { add { { 1 + 2 + 3 } } }\nin impl { A for X } { remove fn f }").equal();
    case("in trait A { remove { fn f(&self) -> u8; } }\nin impl { A for X } { move fn f to trait A }").equal();
    // Controls: the body of `g` is not new, and an anchor gives no place for a body.
    case("in trait A { in fn g { add { { 1 + 2 + 3 } } } }\nin impl { A for X } { remove fn f }").not_equal("FALSE");
    case("in trait A { add { { 1 + 2 + 3 } } after { fn g(&self); } }\nin impl { A for X } { remove fn f }").not_equal("FALSE");
}

/// In a move of a run of items, the inner statements see the run in the new tree: an inner
/// `add fn` and `replace fn` find their place.
#[test]
fn the_inner_statements_of_a_run_move_find_their_place() {
    let case = |intent| Case {
        old: "pub struct A;\n\npub trait T {\n    fn x(&self) -> u8;\n\n    fn y(&self) -> u8 {\n        1\n    }\n}\n\npub fn z() {}\n\npub fn w() {}\n",
        new: "pub fn z() {}\n\npub fn w() {}\n\npub struct A;\n\npub trait T {\n    fn x(&self) -> u8;\n\n    fn n(&self) {}\n\n    fn y(&self) -> u8 {\n        2\n    }\n}\n",
        intent,
    };
    case("move { pub struct A; … pub trait T { … } } to after { pub fn w() {} } { add fn n  replace { 1 } => { 2 } }").equal();
    case("move { pub struct A; … pub trait T { … } } to after { pub fn w() {} } { add fn n  replace fn y }").refused("SIMILAR: the added fn y");
    case("move { pub struct A; … pub trait T { … } } to after { pub fn w() {} } { replace { 1 } => { 2 } }").not_equal("DIFFERS");
}
