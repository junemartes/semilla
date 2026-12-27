//! The explicit types, and the variables in a format string.

use super::Fixture;
use crate::flow::{Capture, Spot};

/// The place of the definition of each variable in the text of the strings.
fn homes(text: &'static str) -> Vec<(u32, u32)> {
    Fixture::new(text).flow().captures.iter().map(|capture| capture.home).collect()
}

#[test]
fn an_explicit_type_has_its_names_and_its_place() {
    let fixture = Fixture::new("fn a() {\n    let (b, c): (u8, Vec< u8 >) = d;\n    let e = 1;\n}\n");
    let types = fixture.flow().types;
    let [binding] = types.as_slice() else {
        panic!("one explicit type");
    };
    assert_eq!(binding.names, [(2, 9), (2, 12)]);
    assert_eq!((binding.pattern.as_str(), binding.text.as_str()), ("(b,c)", "(u8,Vec<u8>)"));
    assert_eq!(fixture.cut(binding.span), ": (u8, Vec< u8 >)");
    assert_eq!(binding.equal, Some(Spot { line: 2, at: 21 }));
}

#[test]
fn an_argument_of_a_function_has_an_explicit_type() {
    let types = Fixture::new("fn a(&self, b: u8, c:u16) {}\n").flow().types;
    let texts: Vec<(&str, Option<Spot>)> = types.iter().map(|found| (found.text.as_str(), found.equal)).collect();
    assert_eq!(texts, [("u8", None), ("u16", None)]);
}

#[test]
fn a_variable_in_a_format_string_has_its_definition() {
    let captures = Fixture::new("fn a(b: u8) {\n    c!(\"é {b:?}\");\n}\n").flow().captures;
    let capture = Capture {
        line: 2,
        first: 12,
        last: 13,
        home: (1, 5),
    };
    assert_eq!(captures, [capture]);
}

#[test]
fn two_braces_in_a_format_string_are_text() {
    assert_eq!(homes("fn a(b: u8) {\n    c!(\"{{b}}\");\n}\n"), []);
}

#[test]
fn the_nearest_definition_before_the_string_counts() {
    assert_eq!(
        homes("fn a(b: u8) {\n    let b = 1;\n    let b = 2;\n    c!(\"{b}\");\n    let b = 3;\n}\n"),
        [(3, 8)]
    );
}

#[test]
fn a_pattern_defines_a_variable_only_for_its_own_code() {
    assert_eq!(homes("fn a() {\n    match d {\n        E(b) => c!(\"{b}\"),\n    }\n}\n"), [(3, 10)]);
    assert_eq!(homes("fn a() {\n    for b in d {\n        c!(\"{b}\");\n    }\n}\n"), [(2, 8)]);
    assert_eq!(
        homes("fn a(b: u8) {\n    if let E(b) = d {\n    } else {\n        c!(\"{b}\");\n    }\n}\n"),
        [(1, 5)]
    );
    assert_eq!(homes("fn a() {\n    if let E(b) = d && c!(\"{b}\") {}\n}\n"), [(2, 13)]);
    assert_eq!(homes("fn a() {\n    d(|b| c!(\"{b}\"));\n}\n"), [(2, 7)]);
    assert_eq!(homes("fn a(b: u8) {\n    for b in { c!(\"{b}\") } {}\n}\n"), [(1, 5)]);
}

#[test]
fn a_variable_of_an_outer_function_is_not_visible() {
    assert_eq!(homes("fn a(b: u8) {\n    fn d() {\n        c!(\"{b}\");\n    }\n}\n"), []);
}
