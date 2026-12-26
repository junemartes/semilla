//! The string literals in the arguments of a macro.

use super::Fixture;
use crate::flow::{MacroString, StringMoves};

fn only(fixture: &Fixture) -> MacroString {
    let mut strings = fixture.flow().strings;
    let string = strings.remove(0);
    assert_eq!(strings, []);
    string
}

/// The count of the places and the count of the arguments of the string of a macro.
fn counts(text: &'static str) -> (u32, u32) {
    let string = only(&Fixture::new(text));
    (string.places, string.after)
}

fn moves(text: &'static str) -> Option<StringMoves> {
    only(&Fixture::new(text)).moves
}

#[test]
fn a_string_has_the_name_of_its_macro_and_its_number() {
    let fixture = Fixture::new("fn a() {\n    core::write!(b, \"{}\", c);\n}\n");
    let string = only(&fixture);
    assert_eq!((string.name.as_str(), string.argument), ("write", 1));
    assert_eq!(fixture.cut(string.span), "\"{}\", c)");
}

#[test]
fn an_argument_goes_to_its_place_in_the_string() {
    let fixture = Fixture::new("fn a() {\n    b!(\"{}: {:?}\", c, d.e());\n}\n");
    let moves = only(&fixture).moves.expect("two short arguments");
    let places: Vec<(u32, u32, String)> = moves
        .places
        .iter()
        .map(|(spot, size, argument)| (spot.at, *size, fixture.cut(*argument)))
        .collect();
    assert_eq!(places, [(5, 0, "c".to_string()), (8, 0, "d.e()".to_string())]);
    assert_eq!(fixture.cut(moves.gone), ", c, d.e()");
}

#[test]
fn a_place_with_a_name_takes_no_argument() {
    assert_eq!(counts("fn a() {\n    b!(\"{c} {}\", d);\n}\n"), (1, 1));
}

#[test]
fn an_argument_with_a_name_is_not_in_the_count() {
    assert_eq!(counts("fn a() {\n    b!(\"{} {c}\", d, c = 1);\n}\n"), (1, 1));
}

#[test]
fn the_largest_number_gives_the_count_of_the_places() {
    assert_eq!(counts("fn a() {\n    b!(\"{0} {1} {0}\", c, d);\n}\n"), (2, 2));
}

#[test]
fn two_braces_are_text() {
    assert_eq!(counts("fn a() {\n    b!(\"{{}} {}\", c);\n}\n"), (1, 1));
}

#[test]
fn an_argument_stays_when_the_string_does_not_take_each_argument_one_time() {
    assert_eq!(moves("fn a() {\n    b!(\"{}\", c, d);\n}\n"), None);
    assert_eq!(moves("fn a() {\n    b!(\"{0} {0}\", c, d);\n}\n"), None);
    assert_eq!(moves("fn a() {\n    b!(\"{1} {0}\", c, d);\n}\n"), None);
    assert_eq!(moves("fn a() {\n    b!(\"{0} {}\", c, d);\n}\n"), None);
    assert_eq!(moves("fn a() {\n    b!(\"{:1$}\", c);\n}\n"), None);
}

#[test]
fn an_argument_with_more_than_40_characters_or_two_lines_stays() {
    assert!(moves("fn a() {\n    b!(\"{}\", lookup_the_first_name(of_the_list, name));\n}\n").is_some());
    assert_eq!(moves("fn a() {\n    b!(\"{}\", lookup_the_first_name(of_the_list, names));\n}\n"), None);
    assert_eq!(moves("fn a() {\n    b!(\"{}\", c(\n        d));\n}\n"), None);
}

#[test]
fn arguments_go_to_places_with_numbers_in_order() {
    let moves = moves("fn a() {\n    b!(\"{0} {1}\", c, d);\n}\n").expect("two arguments in order");
    let places: Vec<(u32, u32)> = moves.places.iter().map(|(spot, size, _)| (spot.at, *size)).collect();
    assert_eq!(places, [(5, 1), (8, 1)]);
}
