//! The code that does not show: it says only who owns a value, or it has no effect.

use super::{Fixture, NONE};

fn quiet(text: &'static str) -> Vec<String> {
    Fixture::new(text).signs("u")
}

#[test]
fn a_reference_and_its_opposite_do_not_show() {
    assert_eq!(quiet("fn a() {\n    b(&c, *d, -e);\n}\n"), ["u &", "u *"]);
}

#[test]
fn a_pointer_in_unsafe_code_shows() {
    assert_eq!(quiet("fn a() {\n    unsafe { b(*c, &d) };\n    &raw const e;\n}\n"), NONE);
    assert_eq!(quiet("fn a() {\n    unsafe { b!(*c, *(d)) };\n}\n"), NONE);
}

#[test]
fn a_reference_in_the_arguments_of_a_macro_does_not_show() {
    assert_eq!(quiet("fn a() {\n    b!(&c, d & e, *f);\n}\n"), ["u &", "u *"]);
    assert_eq!(
        quiet("fn a() {\n    b!(&(c), *(d), &[e], &1, &mut f);\n}\n"),
        ["u &", "u *", "u &", "u &", "u &"]
    );
    assert_eq!(quiet("fn a() {\n    b!(*, c);\n    b!(*);\n}\n"), NONE);
    assert_eq!(quiet("macro_rules! a {\n    () => { b!(&c) };\n}\n"), NONE);
}

#[test]
fn a_call_that_keeps_the_value_does_not_show() {
    let fixture = Fixture::new("fn a() {\n    b.clone().c();\n}\n")
        .value("b", "Name")
        .value("b.clone()", "Name");
    assert_eq!(fixture.signs("u"), ["u .", "u clone", "u (", "u )"]);
}

#[test]
fn a_call_with_an_argument_or_a_comment_shows() {
    let with_argument = Fixture::new("fn a() {\n    b.clone(c);\n}\n")
        .value("b", "Name")
        .value("b.clone(c)", "Name");
    assert_eq!(with_argument.signs("u"), NONE);
    let with_comment = Fixture::new("fn a() {\n    b /* c */ .clone();\n}\n")
        .value("b", "Name")
        .value("b /* c */ .clone()", "Name");
    assert_eq!(with_comment.signs("u"), NONE);
}

#[test]
fn an_attribute_with_no_effect_does_not_show() {
    assert_eq!(quiet("#[inline]\nfn a() {}\n"), ["u #", "u [", "u inline", "u ]"]);
    assert_eq!(
        quiet("#[must_use = \"b c\"]\nfn a() {}\n"),
        ["u #", "u [", "u must_use", "u =", "u \"b c\"", "u ]"]
    );
    assert_eq!(quiet("#[b::inline]\nfn a() {}\n"), NONE);
    assert_eq!(quiet("#[cfg(test)]\nfn a() {}\n"), NONE);
}

#[test]
fn an_import_shows_only_out_of_a_function() {
    assert_eq!(quiet("use b;\nfn a() {\n    use c; // Why.\n}\n"), ["u use", "u c", "u ;"]);
}

#[test]
fn a_macro_that_makes_a_text_shows_only_the_text() {
    let fixture = Fixture::new("fn a() {\n    b = format!(\"{c}\");\n}\n").value("format!(\"{c}\")", "String");
    assert_eq!(fixture.signs("u"), NONE);
    let known = fixture
        .coerced("b", "String", Some("str"))
        .coerced("format!(\"{c}\")", "String", Some("str"));
    assert_eq!(known.signs("u"), ["u format", "u !", "u (", "u )"]);
}

#[test]
fn a_short_decision_shows_words_and_no_brace() {
    let fixture = Fixture::new("fn a() {\n    let b = if c { 1 } else { 2 };\n}\n");
    assert_eq!(fixture.signs("uw"), ["w { = then", "u }", "u {", "u }"]);
}

#[test]
fn a_short_else_of_a_let_shows_only_its_code() {
    let fixture = Fixture::new("fn a() {\n    let Some(b) = c else { return };\n}\n");
    assert_eq!(fixture.signs("u"), ["u else", "u {", "u }"]);
}

#[test]
fn a_field_with_the_value_of_the_same_name_shows_one_time() {
    let fixture = Fixture::new("fn a() {\n    A { b: &b, c: d };\n}\n");
    assert_eq!(fixture.signs("u"), ["u b", "u :", "u &"]);
}

#[test]
fn a_short_decision_keeps_the_braces_of_its_condition() {
    let fixture = Fixture::new("fn a() {\n    let b = if unsafe { c } { 1 } else { 2 };\n}\n");
    assert_eq!(fixture.signs("uw"), ["w { = then", "u }", "u {", "u }"]);
    let first = fixture.flow().signs[&2].iter().find(|sign| sign.letter == 'w').map(|sign| sign.at);
    assert_eq!(first, Some(16));
}

#[test]
fn a_short_decision_in_a_condition_shows_its_words() {
    let fixture = Fixture::new("fn a() {\n    let b = if if c { d } else { e } { 1 } else { 2 };\n}\n");
    assert_eq!(fixture.signs("w"), ["w { = then", "w { = then"]);
}
