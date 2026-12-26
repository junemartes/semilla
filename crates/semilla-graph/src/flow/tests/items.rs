//! The signs in the head of an item, and the places of the signs.

use super::{Fixture, NONE};
use crate::flow::Sign;

#[test]
fn a_place_counts_the_characters_that_are_not_white_space() {
    let flow = Fixture::new("fn a() {\n    é( 1 );  let  b = 2;\n}\n").flow();
    let sign = |at, size, letter| Sign {
        at,
        size,
        letter,
        word: None,
    };
    assert_eq!(flow.signs[&2], [sign(5, 3, 'l'), sign(9, 1, '=')]);
}

#[test]
fn the_title_shows_the_head_of_a_function() {
    let fixture = Fixture::new("/// A note.\npub(crate) const fn a(b: u8) -> u8 {\n    b\n}\n");
    assert_eq!(fixture.signs("np>"), ["n pub(crate)", "n const", "n fn", "n a", "p (", "p )", "> ->"]);
}

#[test]
fn a_function_with_type_parameters_keeps_its_parentheses() {
    assert_eq!(Fixture::new("fn a<T>(b: T) {}\n").signs("p"), NONE);
}

#[test]
fn an_inner_function_with_a_box_keeps_its_word() {
    let fixture = Fixture::new("fn a() {\n    fn b() {\n        one();\n    }\n}\n");
    assert_eq!(fixture.signs("yn"), ["n fn", "n a", "y fn", "n b"]);
}

#[test]
fn a_binding_has_signs_on_its_word_and_on_its_equal_sign() {
    let fixture = Fixture::new("fn a() {\n    let B { c: d } = e;\n    let f;\n}\n");
    assert_eq!(fixture.signs("l=:"), ["l let", ": :", "= ="]);
}

#[test]
fn a_direct_field_shows_its_visibility() {
    let fixture = Fixture::new("pub struct A {\n    pub b: u8,\n    /// A note.\n    c: u8,\n}\n");
    assert_eq!(fixture.signs("vo"), ["v pub", "o c"]);
    assert_eq!(fixture.signs("nFh"), ["n pub", "n struct", "n A", "F :", "h ,", "F :", "h ,"]);
}

#[test]
fn a_field_of_a_variant_has_no_visibility_of_its_own() {
    let fixture = Fixture::new("enum A {\n    B { c: u8 },\n    D(u8),\n}\n");
    assert_eq!(fixture.signs("vo"), NONE);
}

#[test]
fn type_parameters_with_30_characters_do_not_go_in_the_title() {
    let long = Fixture::new("struct A<Key:Clone+Default+PartialEq_>(Key);\n");
    assert_eq!(long.signs("nG"), ["n struct", "n A", "G <", "G >"]);
    let short = Fixture::new("struct A<Key:Clone+Default+PartialEq>(Key);\n");
    assert_eq!(short.signs("nG"), ["n struct", "n A", "n <Key:Clone+Default+PartialEq>"]);
}

#[test]
fn the_body_of_a_method_in_a_trait_has_a_sign() {
    let fixture = Fixture::new("trait A {\n    fn b() {}\n}\nimpl A for C {\n    fn b() { d }\n}\n");
    assert_eq!(fixture.signs("B"), ["B {}"]);
}

#[test]
fn an_attribute_is_a_label_and_a_derive_is_a_list() {
    let fixture = Fixture::new("#[test]\n#[derive(Clone)]\nstruct A;\n");
    assert_eq!(fixture.signs("aD"), ["a #", "a [", "a ]", "a #", "a [", "D derive", "a (", "a )", "a ]"]);
}

#[test]
fn the_last_comma_of_a_list_on_its_own_lines_does_not_show() {
    let fixture = Fixture::new("fn a(\n    b: u8,\n    c: u8,\n) {\n    let (\n        d,\n        e,\n    ) = f;\n    let (g,) = h;\n}\n");
    let signs = fixture.flow().signs;
    let lines: Vec<u32> = signs
        .iter()
        .filter(|(_, signs)| signs.iter().any(|sign| sign.letter == 'h'))
        .map(|(line, _)| *line)
        .collect();
    assert_eq!(lines, [3, 7]);
}

#[test]
fn the_last_comma_of_an_attribute_on_its_own_lines_does_not_show() {
    let signs = Fixture::new("#[derive(\n    B,\n    C,\n)]\n#[derive(D,)]\nstruct A;\n").flow().signs;
    let lines: Vec<u32> = signs
        .iter()
        .filter(|(_, signs)| signs.iter().any(|sign| sign.letter == 'h'))
        .map(|(line, _)| *line)
        .collect();
    assert_eq!(lines, [3]);
}
