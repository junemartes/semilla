//! The tests of part 31: a changed element that writes an equal child again, a part that
//! stays in a hole, and a list that gets one element where the names of its neighbors repeat.

use crate::tests::Case;

/// A fn with two `let` statements of one type; the first one loses its type.
const TWO_LETS: &str = "pub fn f() -> u8 {\n    let a: u8 = 1;\n    let b: u8 = 2;\n    a + b\n}\n";
const ONE_TYPE: &str = "pub fn f() -> u8 {\n    let a = 1;\n    let b: u8 = 2;\n    a + b\n}\n";

#[test]
fn a_statement_that_removes_a_type_and_writes_the_pattern_again_is_coarse() {
    let case = |intent| Case {
        old: TWO_LETS,
        new: ONE_TYPE,
        intent,
    };
    let finer = "in fn f {\n                in let { a } {\n                        remove { : u8 }";
    case("replace { a: u8 } => { a }\n").not_equal(finer);
    case("in fn f { in let { a } { remove { : u8 } } }\n").equal();
}

#[test]
fn a_statement_that_changes_a_child_and_adds_none_is_not_coarse() {
    let old = "pub fn f(a: u8) -> u8 {\n    let b = 1;\n    a + 1 + b\n}\n";
    let new = "pub fn f(a: u8) -> u8 {\n    let b = 7;\n    a + 2 + b\n}\n";
    Case {
        old,
        new,
        intent: "replace { a + 1 } => { a + 2 }\nreplace { let b = 1; } => { let b = 7; }\n",
    }
    .equal();
    // Control: two operands that change places are no part that the statement adds.
    let old = "pub fn s(i: &mut u8) -> bool {\n    *i < u8::MAX\n}\n";
    let new = "pub fn s(i: &mut u8) -> bool {\n    u8::MAX > *i\n}\n";
    Case {
        old,
        new,
        intent: "replace { *i < u8::MAX } => { u8::MAX > *i }\n",
    }
    .equal();
}

/// The body of one arm goes into a block; a `rewrite` writes the pattern again.
const ARM: &str =
    "pub fn g(c: Option<u8>, mut s: u8) -> u8 {\n    let k = match c {\n        Some(_) => 7,\n        None => s + 1,\n    };\n    k + s\n}\n";
const ARM_BLOCK: &str = "pub fn g(c: Option<u8>, mut s: u8) -> u8 {\n    let k = match c {\n        Some(_) => 7,\n        None => {\n            s = 0;\n            s + 1\n        }\n    };\n    k + s\n}\n";

#[test]
fn an_arm_whose_body_goes_into_a_block_with_its_pattern_written_again_is_coarse() {
    let case = |intent| Case {
        old: ARM,
        new: ARM_BLOCK,
        intent,
    };
    case("rewrite { None => $e, } => { None => { s = 0; $e } }\n").not_equal("wrap { s + 1 } => { { s = 0; … } }");
    case("in arm { None } { wrap { s + 1 } => { { s = 0; … } } }\n").equal();
}

#[test]
fn an_operand_and_a_field_type_written_again_are_coarse_with_a_finer_form() {
    let old = "pub fn h(made: bool, x: bool) -> bool {\n    !made && x\n}\n";
    let new = "pub fn h(made: bool, x: bool) -> bool {\n    x && (made || x)\n}\n";
    let operand = Case {
        old,
        new,
        intent: "replace { !made && x } => { x && (made || x) }\n",
    };
    operand.not_equal("replace { !made && $keep1 } => { $keep1 && (made || x) }");
    let old = "pub struct S {\n    inner: u8,\n    other: u8,\n}\n";
    let new = "pub struct S {\n    pub(crate) inner: u8,\n    other: u8,\n}\n";
    let field = |intent| Case { old, new, intent };
    field("replace { inner: u8, } => { pub(crate) inner: u8, }\n").not_equal("add { pub(crate) } before { inner }");
    field("in struct S { add { pub(crate) } before { inner } }\n").equal();
}

/// A tail call whose receiver a hole keeps: the receiver stays, and a new statement comes.
const NORMALIZED: &str = "pub struct V {\n    pub data: Vec<u8>,\n}\nimpl V {\n    fn normalized(self) -> V {\n        self\n    }\n}\npub fn f(v: V) -> V {\n    v.normalized()\n}\n";
const SORTED: &str = "pub struct V {\n    pub data: Vec<u8>,\n}\nimpl V {\n    fn normalized(self) -> V {\n        self\n    }\n}\npub fn f(mut v: V) -> V {\n    v.data.sort();\n    v\n}\n";

#[test]
fn a_part_that_stays_in_a_hole_next_to_a_new_element_is_coarse() {
    let case = |intent| Case {
        old: NORMALIZED,
        new: SORTED,
        intent,
    };
    let hole = "replace { v: V } => { mut v: V }\nrewrite { $x.normalized() } => { $x.data.sort(); $x }\n";
    case(hole).not_equal("replace { $e.normalized() } => { $e }");
    // Control: a hole that changes the element and adds no element next to it.
    let old = "pub fn g(v: Option<u8>) -> u8 {\n    let w = v;\n    w.unwrap_or(0)\n}\n";
    let new = "pub fn g(v: Option<u8>) -> u8 {\n    let w = v;\n    w.unwrap_or(1)\n}\n";
    Case {
        old,
        new,
        intent: "rewrite { $x.unwrap_or(0) } => { $x.unwrap_or(1) }\n",
    }
    .equal();
}

/// A tuple pattern gets one element; its neighbors have names that repeat in the fn.
const TUPLE: &str =
    "pub fn x(v: (u8, u8, u8, u8)) -> u8 {\n    let (_, _, pairs, origins) = v;\n    let w = (pairs, origins);\n    w.0 + pairs + origins\n}\n";
const TUPLE_MORE: &str =
    "pub fn x(v: (u8, u8, u8, u8)) -> u8 {\n    let (_, _, pairs, _, origins) = v;\n    let w = (pairs, origins);\n    w.0 + pairs + origins\n}\n";

#[test]
fn a_let_scope_whose_pattern_changes_names_its_list() {
    let case = |intent| Case {
        old: TUPLE,
        new: TUPLE_MORE,
        intent,
    };
    case("replace { (_, _, pairs, origins) } => { (_, _, pairs, _, origins) }\n").not_equal("add { _ } before { origins }");
    case("in fn x { add { _ } after { pairs } }\n").not_equal("3 sites");
    case("in fn x { in let { (_, _, pairs, origins) } { add { _ } after { pairs } } }\n").equal();
}
