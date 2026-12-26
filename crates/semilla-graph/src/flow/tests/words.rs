//! The words in place of the operators.

use super::{Fixture, NONE};

const MATCHES: &str =
    "macro_rules! matches {\n    ($e:expr, $p:pat) => {\n        match $e {\n            $p => true,\n            _ => false\n        }\n    };\n}\n";

fn words(text: &'static str) -> Vec<String> {
    Fixture::new(text).library_macro("matches", MATCHES).signs("w")
}

#[test]
fn an_operator_of_a_condition_is_a_word() {
    assert_eq!(
        words("fn a() {\n    b(c && !d || e == f);\n    b(c != d, e <= f, g >= h, i < j);\n}\n"),
        [
            "w && = and",
            "w ! = not",
            "w || = or",
            "w == = is",
            "w != = is not",
            "w <= = ≤",
            "w >= = ≥"
        ]
    );
}

#[test]
fn the_bar_between_two_patterns_is_a_word() {
    assert_eq!(words("fn a() {\n    match b { C | D => 1, _ => 2 | 3 }\n}\n"), ["w | = or"]);
}

#[test]
fn an_operator_in_the_arguments_of_a_macro_is_a_word() {
    assert_eq!(
        words("fn a() {\n    assert!(b == c && !d, \"e\");\n}\n"),
        ["w == = is", "w && = and", "w ! = not"]
    );
}

#[test]
fn an_operator_after_each_kind_of_literal_in_a_macro_is_a_word() {
    assert_eq!(
        words("fn a() {\n    b!(c\"d\" == e, 'f' == g, 1.5 == h);\n}\n"),
        ["w == = is", "w == = is", "w == = is"]
    );
}

#[test]
fn a_macro_in_the_arguments_of_a_macro_keeps_its_sign() {
    assert_eq!(words("fn a() {\n    b!(c!(d), e!{f});\n}\n"), NONE);
}

#[test]
fn an_operator_with_no_space_in_a_macro_is_only_text() {
    assert_eq!(words("fn a() {\n    b!(c==d);\n}\n"), NONE);
}

#[test]
fn the_definition_of_a_macro_keeps_its_operators() {
    assert_eq!(words("macro_rules! a {\n    () => { b == c };\n}\n"), NONE);
}

#[test]
fn a_macro_that_is_a_question_reads_as_a_condition() {
    let fixture = Fixture::new("fn a() {\n    b(matches!(c, D | E if f));\n}\n").library_macro("matches", MATCHES);
    assert_eq!(fixture.signs("w"), ["w , = is", "w | = or", "w if = and"]);
    assert_eq!(fixture.signs("u"), ["u matches", "u !", "u (", "u )"]);
}

#[test]
fn a_negative_question_says_is_not() {
    let fixture = Fixture::new("fn a() {\n    b(!matches!(c, D::E));\n}\n").library_macro("matches", MATCHES);
    assert_eq!(fixture.signs("w"), ["w , = is not"]);
    assert_eq!(fixture.signs("q"), ["q D", "q :", "q :"]);
}

#[test]
fn a_macro_with_a_different_body_is_not_a_question() {
    let other =
        "macro_rules! matches {\n    ($e:expr, $p:pat) => {\n        match $e {\n            $p => 1,\n            _ => 2,\n        }\n    };\n}\n";
    let fixture = Fixture::new("fn a() {\n    b(matches!(c, D | E));\n}\n").library_macro("matches", other);
    assert_eq!(fixture.signs("w"), NONE);
}

#[test]
fn the_last_comma_of_a_question_does_not_show() {
    let fixture = Fixture::new("fn a() {\n    b(matches!(c, D,));\n}\n").library_macro("matches", MATCHES);
    assert_eq!(fixture.signs("w"), ["w , = is"]);
    assert_eq!(fixture.signs("u"), ["u matches", "u !", "u (", "u ,", "u )"]);
}

#[test]
fn a_not_after_a_word_and_a_space_in_a_macro_is_a_word() {
    assert_eq!(words("fn a() {\n    b!(return !c);\n}\n"), ["w ! = not"]);
}
