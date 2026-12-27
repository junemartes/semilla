//! The names in place of the paths.

use super::{Fixture, NONE};

#[test]
fn a_module_before_a_name_does_not_show() {
    let fixture = Fixture::new("fn a() {\n    b::c::D::e();\n}\n");
    assert_eq!(fixture.signs("q"), ["q b", "q ::", "q c", "q ::"]);
    assert_eq!(fixture.signs("P"), ["P D = b::c::D::e", "P e = b::c::D::e"]);
}

#[test]
fn a_type_of_the_language_is_not_a_module() {
    assert_eq!(Fixture::new("fn a() {\n    u8::max();\n}\n").signs("q"), NONE);
}

#[test]
fn the_index_decides_if_a_name_is_a_module() {
    let text = "fn a() {\n    B::c();\n}\n";
    assert_eq!(Fixture::new(text).id("B", "crate/B/").signs("q"), ["q B", "q ::"]);
    assert_eq!(Fixture::new("fn a() {\n    b::c();\n}\n").id("b", "crate/b#").signs("q"), NONE);
}

#[test]
fn the_type_before_a_variant_does_not_show_in_a_pattern() {
    let fixture = Fixture::new("fn a() {\n    match b { C::D(_) => C::E }\n}\n");
    assert_eq!(fixture.signs("qP"), ["q C", "q ::", "P D = C::D"]);
}

#[test]
fn a_type_with_arguments_shows_in_a_pattern() {
    assert_eq!(Fixture::new("fn a() {\n    match b { C::<u8>::D(_) => 1 }\n}\n").signs("q"), NONE);
}

#[test]
fn the_trait_of_a_type_does_not_show() {
    let fixture = Fixture::new("fn a() {\n    <B as C>::d();\n}\n");
    assert_eq!(fixture.signs("q"), ["q <", "q as", "q C", "q >"]);
    assert_eq!(fixture.signs("P"), ["P B = <B as C>::d", "P d = <B as C>::d"]);
}

#[test]
fn a_path_in_the_arguments_of_a_macro_does_not_show() {
    let fixture = Fixture::new("fn a() {\n    b!(c::D, e: f);\n}\n");
    assert_eq!(fixture.signs("qP"), ["q c", "q :", "q :", "P D = c::D"]);
}

#[test]
fn an_import_and_a_visibility_keep_their_paths() {
    assert_eq!(Fixture::new("use a::b::C;\npub(in a::b) struct D;\n").signs("q"), NONE);
}

#[test]
fn the_words_for_a_module_and_for_the_own_type_do_not_show() {
    let fixture = Fixture::new("fn a() {\n    crate::b();\n    super::c();\n    self::d();\n    Self::e();\n}\n");
    assert_eq!(
        fixture.signs("q"),
        ["q crate", "q ::", "q super", "q ::", "q self", "q ::", "q Self", "q ::"]
    );
}

#[test]
fn a_type_with_no_name_or_with_a_comment_keeps_its_trait() {
    let fixture = Fixture::new("fn a() {\n    <[u8] as C>::d();\n    <B as /* e */ C>::d();\n}\n");
    assert_eq!(fixture.signs("q"), NONE);
}

#[test]
fn the_full_path_in_a_macro_starts_after_a_space() {
    let fixture = Fixture::new("fn a() {\n    b!(c in d::e::F);\n}\n");
    assert_eq!(fixture.signs("P"), ["P F = d::e::F"]);
    let with_type = Fixture::new("fn a() {\n    b!(c in D::e::F);\n}\n");
    assert_eq!(with_type.signs("P"), ["P D = D::e::F", "P F = D::e::F"]);
}

#[test]
fn a_name_at_the_start_of_a_line_has_the_column_zero() {
    let text = "fn a() {\nb::c();\n}\n";
    assert_eq!(Fixture::new(text).signs("q"), ["q b", "q ::"]);
    assert_eq!(Fixture::new(text).id("b", "crate/b#").signs("q"), NONE);
}

#[test]
fn one_colon_in_a_macro_is_not_a_path() {
    assert_eq!(Fixture::new("fn a() {\n    b!(c:D E);\n}\n").signs("q"), NONE);
}
