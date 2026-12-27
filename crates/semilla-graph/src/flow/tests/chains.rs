//! The method chains with one lane for each call.

use super::Fixture;
use crate::facts::Symbol;

const MAP: &str = "core/iter/Iterator#map().";

#[test]
fn a_long_chain_with_a_closure_has_a_lane_for_each_call() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(first_name).then(|name| name.length)\n}\n");
    assert_eq!(fixture.boxes(), ["Chain: names.lookup(first_name)", "  [] .then(|name| name.length)"]);
}

#[test]
fn a_short_chain_has_no_box() {
    let fixture = Fixture::new("fn a() {\n    names.then(|n| n.length)\n}\n");
    assert_eq!(fixture.boxes(), ["Run: names.then(|n| n.length)"]);
}

#[test]
fn a_long_chain_with_no_closure_has_no_box() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(first_name).lookup(second_name).length()\n}\n");
    assert_eq!(fixture.boxes(), ["Run: names.lookup(first_name).lookup(second_name).length()"]);
}

#[test]
fn code_after_a_long_chain_keeps_it_in_the_run() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(first_name).then(|name| name.length) + 1\n}\n");
    assert_eq!(fixture.boxes(), ["Run: names.lookup(first_name).then(|name| name.length) + 1"]);
}

#[test]
fn the_calls_of_an_iterator_run_for_each_item() {
    let fixture = Fixture::new("fn a() {\n    names.iter().map(|name| name.length).filter(|size| *size > 1).count_all()\n}\n")
        .id("map", MAP)
        .id("filter", "impl#[Own][Iterator]filter().");
    assert_eq!(
        fixture.boxes(),
        [
            "Chain: names",
            "  [] .iter()",
            "  [each] .map(|name| name.length)",
            "  [each] .filter(|size| *size > 1)",
            "  [] .count_all()"
        ]
    );
}

#[test]
fn a_conversion_to_an_iterator_does_not_run_for_each_item() {
    let text = "fn a() {\n    names.lookup(first_name).then(|name| name.length)\n}\n";
    let label = |id: &str| Fixture::new(text).id("then", id).boxes()[1].contains("[each]");
    assert!(label("core/OwnIterator#then()."));
    assert!(!label("core/IntoIterator#then()."));
    assert!(!label("core/Option#then()."));
}

#[test]
fn the_body_of_a_closure_with_its_own_lines_is_in_the_lane() {
    let fixture = Fixture::new("fn a() {\n    names.each(|name| {\n        one(name);\n    }).two();\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Chain: names", "  [fn] .each(|name| {", "    Run: one(name);", "  [] .two()"]
    );
}

#[test]
fn a_long_closure_is_below_the_name_of_its_call() {
    let fixture = Fixture::new("fn a() {\n    names.then(|name| lookup_the_first(name, second_name))\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Chain: names", "  [fn] .then(|name|", "    Run: lookup_the_first(name, second_name)"]
    );
}

#[test]
fn the_arguments_with_a_control_expression_are_in_the_lane() {
    let fixture = Fixture::new("fn a() {\n    names.map(|n| n).put(b, match c {\n        _ => 1,\n    }, 2)\n}\n").id("map", MAP);
    assert_eq!(
        fixture.boxes(),
        [
            "Chain: names",
            "  [each] .map(|n| n)",
            "  [] .put(",
            "    Run: b",
            "    Match: , match c {",
            "      [] _ => 1,",
            "    Run: , 2"
        ]
    );
}

#[test]
fn a_question_mark_stays_with_its_call() {
    let fixture = Fixture::new("fn a() {\n    names.each(|name| {\n        one(name);\n    })?;\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Chain: names", "  [fn] .each(|name| {", "    Run: one(name);", "  tail })?"]
    );
}

#[test]
fn a_chain_in_a_condition_is_in_the_head() {
    let fixture = Fixture::new("fn a() {\n    if b && names.lookup(first).any(|name| name == second) && c {\n        one();\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "If: if b && names.lookup(first)",
            "  [] .any(|name| name == second)",
            "  after && c {",
            "  [yes]",
            "    Run: one();"
        ]
    );
}

#[test]
fn the_dot_and_the_brackets_of_a_call_have_signs() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(first_name).then::<u8>(|name| name.length)\n}\n");
    assert_eq!(fixture.signs("mc"), ["c .", "m then", "c ::", "c <", "c >", "c (", "c )"]);
}

#[test]
fn a_call_that_makes_a_type_of_choice_shows_the_type() {
    let collect = Symbol {
        id: "core/iter/Iterator#collect().".to_string(),
        signature: "fn collect<B: FromIterator<Self::Item>>(self) -> B\nwhere Self: Sized".to_string(),
        ..Symbol::default()
    };
    let fixture = Fixture::new("fn a() {\n    names.map(|name| name.length).collect::<Result<_, _>>()\n}\n")
        .id("map", MAP)
        .item("collect", collect)
        .value("names.map(|name| name.length).collect::<Result<_, _>>()", "Result<Vec<u8>, Error>");
    assert_eq!(fixture.signs("K"), ["K ( = Result of Vec"]);
}

#[test]
fn a_chain_is_long_from_27_characters_in_a_row_that_does_not_fit() {
    let has_chain = |text| Fixture::new(text).boxes()[0].starts_with("Chain");
    assert!(!has_chain(
        "fn a() {\n    let a_long_name_of_a_variable = one(names.each(|n| n.length_o));\n}\n"
    ));
    assert!(has_chain(
        "fn a() {\n    let a_long_name_of_a_variable = one(names.each(|n| n.length_of));\n}\n"
    ));
    assert!(!has_chain("fn a() {\n    names.lookup(first).then(|n| n.length)\n}\n"));
}

#[test]
fn a_chain_with_a_box_in_a_closure_is_a_box_also_with_code_after_it() {
    let fixture = Fixture::new("fn a() {\n    names.each(|name| {\n        one(name);\n    }) + 1\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Chain: names", "  [fn] .each(|name| {", "    Run: one(name);", "Run: + 1"]
    );
}

#[test]
fn a_closure_is_below_its_call_from_43_characters_with_the_dot() {
    let is_below = |text| Fixture::new(text).boxes()[1].contains("[fn]");
    assert!(!is_below("fn a() {\n    names.then(|name| lookup_the_first(name, secon))\n}\n"));
    assert!(is_below("fn a() {\n    names.then(|name| lookup_the_first(name, second))\n}\n"));
}

#[test]
fn the_last_closure_of_a_call_is_in_the_lane() {
    let fixture = Fixture::new("fn a() {\n    names.fold(|| 0, |name| {\n        one(name);\n    });\n}\n");
    assert_eq!(fixture.boxes(), ["Chain: names", "  [fn] .fold(|| 0, |name| {", "    Run: one(name);"]);
}

#[test]
fn a_call_with_only_a_control_expression_in_its_arguments_is_not_a_chain() {
    let fixture = Fixture::new("fn a() {\n    names.put(match b {\n        _ => 1,\n    });\n}\n");
    assert_eq!(fixture.boxes(), ["Match: names.put(match b {", "  [] _ => 1,"]);
}

#[test]
fn a_chain_after_a_control_expression_has_no_lanes() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        _ => names,\n    }.then(|name| name.length)\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Match: match b {", "  [] _ => names,", "Run: }.then(|name| name.length)"]
    );
}

#[test]
fn the_lanes_start_at_the_call_that_makes_the_iterator() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(second_name).iter().copied().map(|name| name.length)\n}\n")
        .id("map", MAP)
        .id("copied", "core/iter/Iterator#copied().");
    assert_eq!(
        fixture.boxes(),
        [
            "Chain: names.lookup(second_name)",
            "  [] .iter()",
            "  [each] .copied()",
            "  [each] .map(|name| name.length)"
        ]
    );
}

#[test]
fn a_call_after_the_closure_of_an_iterator_runs_for_each_item() {
    let fixture = Fixture::new("fn a() {\n    names.then(|name| name.list).map(|name| name.length).take(2)\n}\n")
        .id("map", MAP)
        .id("take", "core/iter/Iterator#take().");
    assert_eq!(
        fixture.boxes(),
        [
            "Chain: names",
            "  [] .then(|name| name.list)",
            "  [each] .map(|name| name.length)",
            "  [each] .take(2)"
        ]
    );
}

#[test]
fn an_iterator_with_no_closure_has_lanes_with_no_label() {
    let fixture = Fixture::new("fn a() {\n    names.lookup(second_name).iter().take(100_000_000)\n}\n").id("take", "core/iter/Iterator#take().");
    assert_eq!(
        fixture.boxes(),
        ["Chain: names.lookup(second_name)", "  [] .iter()", "  [] .take(100_000_000)"]
    );
}

#[test]
fn a_chain_in_the_value_of_a_let_or_of_a_loop_is_in_the_head() {
    let binding = Fixture::new("fn a() {\n    let Some(b) = names.lookup(first).find(|name| name == second) else {\n        return;\n    };\n}\n");
    assert_eq!(
        binding.boxes()[..3],
        [
            "If: let Some(b) = names.lookup(first)",
            "  [] .find(|name| name == second)",
            "  after else {"
        ]
    );
    let each = Fixture::new("fn a() {\n    'c: for b in names.lookup(first).filter(|name| name == second) {\n        one();\n    }\n}\n");
    assert_eq!(
        each.boxes()[..3],
        [
            "Loop: 'c: for b in names.lookup(first)",
            "  [] .filter(|name| name == second)",
            "  after {"
        ]
    );
    let repeat = Fixture::new("fn a() {\n    while names.lookup(first).any(|name| name == second) {\n        one();\n    }\n}\n");
    assert_eq!(
        repeat.boxes()[..3],
        ["Loop: while names.lookup(first)", "  [] .any(|name| name == second)", "  after {"]
    );
}
