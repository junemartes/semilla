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

/// The page names the script. That is a use of the file, and not of each function in the file.
#[test]
fn a_text_that_names_a_file_uses_no_item_of_the_file() {
    let script = |value: u8| format!("function first() {{}}\nfunction second() {{}}\nrun({value});\n");
    let page = |value: u8| format!("<script src=\"app.js\"></script>\n<p>{value}</p>\n");
    let intent = "file \"app.js\" { replace { run(1) } => { run(2) } } file \"page.html\" changed { replace \"<p>1\" => \"<p>2\" }";
    let change = Change::of(
        &[("app.js", &script(1)), ("page.html", &page(1))],
        &[("app.js", &script(2)), ("page.html", &page(2))],
        intent,
    );
    let names: Vec<String> = change.members().into_iter().map(|(name, _, _)| name).collect();
    let uses: Vec<Value> = (0..names.len()).map(|member| change.member(member)[8].clone()).collect();
    assert_eq!(names, ["first", "second", "changes", "changes"]);
    assert_eq!(uses, [json!([]), json!([]), json!([]), json!([2])]);
}
