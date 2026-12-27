//! The words in place of the bars of a closure.

use super::{Fixture, NONE};

/// The texts in place of the two bars.
fn words(text: &'static str) -> Vec<String> {
    Fixture::new(text).id("map", "core/Iterator#map().").signs("W")
}

#[test]
fn a_closure_in_a_run_shows_its_arguments_and_an_arrow() {
    assert_eq!(words("fn a() {\n    b(|| 1);\n}\n"), ["W | = →", "W | ="]);
    assert_eq!(words("fn a() {\n    b(|c| 1);\n}\n"), ["W | =", "W | = →"]);
    assert_eq!(words("fn a() {\n    b(|c, d| 1);\n}\n"), ["W | = (", "W | = ) →"]);
}

#[test]
fn a_closure_of_an_iterator_says_each() {
    let words = words("fn a() {\n    names.of(second_name).map(|name| name.length)\n}\n");
    assert_eq!(words, ["W | = each", "W | = →"]);
}

#[test]
fn a_closure_of_a_different_call_says_with() {
    let words = words("fn a() {\n    names.of(second_name).then(|name| name.length)\n}\n");
    assert_eq!(words, ["W | = with", "W | = →"]);
}

#[test]
fn a_closure_with_its_body_below_has_no_arrow() {
    let words = words("fn a() {\n    names.then(|name| {\n        one();\n    })\n}\n");
    assert_eq!(words, ["W | = with", "W | ="]);
}

#[test]
fn the_word_move_and_an_argument_with_no_name_do_not_show() {
    let fixture = Fixture::new("fn a() {\n    b(move |_| 1);\n}\n");
    assert_eq!(fixture.signs("Wq"), ["W move =", "W | = →", "q _", "W | ="]);
}

#[test]
fn a_closure_with_a_name_keeps_its_bars() {
    assert_eq!(words("fn a() {\n    let b = |c| 1;\n}\n"), NONE);
}
