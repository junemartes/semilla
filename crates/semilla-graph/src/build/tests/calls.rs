//! The calls that a change adds.

use serde_json::{Value, json};

use super::change::{CART, Change, LIB};
use super::{LIB_PATH, TOTAL};

/// The new calls of the function `total` after a change of its body to one line.
fn new_calls(old: &str, new: &str, intent: &str) -> Value {
    let [old, new] = [old, new].map(|body| LIB.replacen("cart.sum()", body, 1));
    let intent = format!("file \"src/lib.rs\" {{ in fn total {{ {intent} }} }}");
    let change = Change::of(
        &[(LIB_PATH, &old), ("src/cart.rs", CART)],
        &[(LIB_PATH, &new), ("src/cart.rs", CART)],
        &intent,
    );
    change.with_facts().member(TOTAL)[9].clone()
}

#[test]
fn a_call_in_the_changed_part_of_a_line_is_new() {
    assert_eq!(new_calls("0", "cart.sum()", "rewrite { 0 } => { cart.sum() }"), json!([1]));
}

#[test]
fn a_call_in_the_kept_part_of_a_changed_line_is_not_new() {
    let intent = "rewrite { cart.sum() } => { cart.sum() + 1 }";
    assert_eq!(new_calls("cart.sum()", "cart.sum() + 1", intent), json!([]));
}

#[test]
fn a_call_that_a_deleted_line_has_is_not_new() {
    let intent = "remove { let all = cart.sum(); } rewrite { all } => { 1 + cart.sum() }";
    assert_eq!(new_calls("let all = cart.sum();\n    all", "1 + cart.sum()", intent), json!([]));
}
