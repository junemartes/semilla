//! The tests of part 30: a scope for one statement and one arm, and more gaps of the coarse
//! rule.

use crate::tests::Case;

/// A fn with two `let` statements of one type; the first one loses its type.
const TWO_LETS: &str = "pub fn f() -> u8 {\n    let a: u8 = 1;\n    let b: u8 = 2;\n    a + b\n}\n";
const ONE_TYPE: &str = "pub fn f() -> u8 {\n    let a = 1;\n    let b: u8 = 2;\n    a + b\n}\n";

#[test]
fn a_let_scope_chooses_one_of_two_equal_types() {
    let case = |intent| Case {
        old: TWO_LETS,
        new: ONE_TYPE,
        intent,
    };
    case("step \"s\" { remove { : u8 } }\n").not_equal("2 sites");
    case("step \"s\" { in fn f { in let a { remove { : u8 } } } }\n").equal();
    case("step \"s\" { in let { a } in fn f { remove { : u8 } } }\n").equal();
    case("step \"s\" { in let c { remove { : u8 } } }\n").not_equal("no let `c`");
}

/// A match whose three arms end with one equal value; the body of one arm goes into a block.
const ARMS: &str = "pub fn g(c: Option<u8>, mut s: u8) -> u8 {\n    let k = match c {\n        Some(1) => {\n            s += 1;\n            7\n        }\n        Some(_) => 7,\n        None => 7,\n    };\n    k + s\n}\n";
const ARM_BLOCK: &str = "pub fn g(c: Option<u8>, mut s: u8) -> u8 {\n    let k = match c {\n        Some(1) => {\n            s += 1;\n            7\n        }\n        Some(_) => 7,\n        None => {\n            s = 0;\n            7\n        }\n    };\n    k + s\n}\n";

#[test]
fn an_arm_scope_chooses_one_arm() {
    let case = |intent| Case {
        old: ARMS,
        new: ARM_BLOCK,
        intent,
    };
    case("step \"s\" { in arm { None } { wrap { 7 } => { { s = 0; … } } } }\n").equal();
    case("step \"s\" { in fn g { wrap { 7 } => { { s = 0; … } } } }\n").not_equal("3 sites");
    case("step \"s\" { in arm { Some(…) } { wrap { 7 } => { { s = 0; … } } } }\n").not_equal("2 sites");
}

/// A statement scope names an expression statement by its first tokens.
#[test]
fn a_stmt_scope_names_a_statement_by_its_first_tokens() {
    let old = "pub fn h(v: &mut Vec<u8>) {\n    v.push(1);\n    v.extend([1]);\n}\n";
    let new = "pub fn h(v: &mut Vec<u8>) {\n    v.push(1);\n    v.extend([2]);\n}\n";
    let case = |intent| Case { old, new, intent };
    case("step \"s\" { replace { 1 } => { 2 } }\n").not_equal("2 sites");
    case("step \"s\" { in stmt { v.extend(…) } { replace { 1 } => { 2 } } }\n").equal();
    case("step \"s\" { in stmt { v } { replace { 1 } => { 2 } } }\n").not_equal("2 sites");
}

/// A tail call whose receiver stays: the call goes, and a new statement comes before it.
const NORMALIZED: &str = "pub struct V {\n    pub data: Vec<u8>,\n}\nimpl V {\n    fn normalized(self) -> V {\n        self\n    }\n}\npub fn f(v: V) -> V {\n    v.normalized()\n}\n";
const SORTED: &str = "pub struct V {\n    pub data: Vec<u8>,\n}\nimpl V {\n    fn normalized(self) -> V {\n        self\n    }\n}\npub fn f(mut v: V) -> V {\n    v.data.sort();\n    v\n}\n";

#[test]
fn the_finer_form_of_a_node_that_leaves_its_element_keeps_the_node_with_a_hole() {
    let case = |intent| Case {
        old: NORMALIZED,
        new: SORTED,
        intent,
    };
    let literal = "replace { v: V } => { mut v: V }\nreplace { v.normalized() } => { v.data.sort(); v }\n";
    case(literal).not_equal("replace { $e.normalized() } => { $e }");
    let finer = "replace { v: V } => { mut v: V }\nin fn f {\n    add { v.data.sort(); } before { v.normalized() }\n    rewrite { $e.normalized() } => { $e }\n}\n";
    case(finer).equal();
    // Control: the old element keeps the old text before the hole.
    let call = "pub fn g(v: Option<u8>) -> u8 {\n    let w = v;\n    w.unwrap_or(0)\n}\n";
    let split = "pub fn g(v: Option<u8>) -> u8 {\n    let w = v;\n    let _ = w.is_some();\n    w.unwrap_or(0)\n}\n";
    Case {
        old: call,
        new: split,
        intent: "add { let _ = w.is_some(); }\n",
    }
    .equal();
}
