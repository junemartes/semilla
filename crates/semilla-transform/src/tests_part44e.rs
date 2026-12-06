//! The tests of the list rule: a list of a shape that gets or loses an element is changed by
//! the statement that adds or removes the element, and the pair that holds the list is changed
//! by that statement. The view keeps the rule of the separators (see `tests_part44d.rs`).

use crate::files::Files;
use crate::mapping::Mapping;
use crate::pairlist::Pair;

/// The pairs of an accepted file `src/lib.rs`, and its review view.
fn pairs(old: &str, new: &str, text: &str) -> (Vec<Pair>, String) {
    let files = |text: &str| Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into_iter().collect());
    let (old, new) = (files(old), files(new));
    let verdict = Mapping { old: &old, new: &new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    (verdict.pairs().expect("an accepted file has pairs"), verdict.review().unwrap_or_default())
}

/// The pair with the path `path` on its new side, else on its old side.
fn find<'a>(pairs: &'a [Pair], path: &str) -> &'a Pair {
    let side = |pair: &Pair| pair.new.first().or(pair.old.first()).map(|place| place.path.clone());
    pairs
        .iter()
        .find(|pair| side(pair).as_deref() == Some(path))
        .expect("the pair is in the list")
}

/// True when statement `number` changes the pair itself.
fn changed_by(pair: &Pair, number: usize) -> bool {
    pair.own && pair.statements.iter().any(|statement| statement.number == number)
}

/// A struct that gets a field, and an enum that loses a variant, is changed by the statement.
/// The view still shows a new block and a removed block: the `,` goes with its element.
#[test]
fn a_struct_that_gets_a_field_and_an_enum_that_loses_a_variant_are_changed() {
    let old = "#[derive(Clone)]\npub struct Point {\n    pub x: i32,\n}\npub enum E {\n    A,\n    B,\n}\n";
    let new = "#[derive(Clone)]\npub struct Point {\n    pub x: i32,\n    pub y: i32,\n}\npub enum E {\n    A,\n}\n";
    let (list, view) = pairs(old, new, "add { pub y: i32 }\nremove { B, }\n");
    assert!(changed_by(find(&list, "struct Point"), 1), "{list:#?}");
    assert!(changed_by(find(&list, "enum E"), 2), "{list:#?}");
    assert!(view.contains("(new 1)") && view.contains("(removed 1)"), "{view}");
}

/// The rule reads the elements, not a separator: a trait that gets an item (a list with no
/// separator) is changed by the statement. An impl only groups its items, and a block that gets
/// a statement is a list of code: their holders only hold the changed pairs.
#[test]
fn a_trait_that_gets_an_item_is_changed_and_an_impl_and_a_block_are_not() {
    let old = "pub trait T {\n    fn a(&self);\n}\npub struct S;\nimpl S {\n    pub fn a(&self) {\n        one();\n    }\n}\n";
    let new = "pub trait T {\n    fn a(&self);\n    fn b(&self);\n}\npub struct S;\nimpl S {\n    pub fn a(&self) {\n        one();\n        two();\n    }\n    pub fn b(&self) {}\n}\n";
    let (list, _) = pairs(old, new, "add { fn b(&self); }\nadd { two(); }\nadd { pub fn b(&self) {} }\n");
    assert!(changed_by(find(&list, "trait T"), 1), "{list:#?}");
    assert!(!find(&list, "impl S").own, "{list:#?}");
    assert!(!find(&list, "impl S > fn a").own, "{list:#?}");
}
