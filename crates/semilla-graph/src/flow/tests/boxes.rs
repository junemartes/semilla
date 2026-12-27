//! The runs of statements and the order of the boxes.

use super::Fixture;
use crate::flow::{FileFlow, FlowInput, Spot};

#[test]
fn an_empty_file_has_no_flow() {
    assert_eq!(FlowInput::default().flow(), FileFlow::default());
}

#[test]
fn statements_that_follow_each_other_are_one_box() {
    let fixture = Fixture::new("fn a() {\n    one();\n    two();\n\n    three()\n}\n");
    assert_eq!(fixture.boxes(), ["Run: one(); two(); three()"]);
}

#[test]
fn a_function_has_the_line_of_its_name_and_the_end_of_its_head() {
    let flow = Fixture::new("/// A note.\nfn a(\n    b: u8,\n) {\n    one();\n}\n").flow();
    let functions: Vec<(u32, Spot)> = flow.functions.iter().map(|(line, function)| (*line, function.body)).collect();
    assert_eq!(functions, [(2, Spot { line: 4, at: 2 })]);
}

#[test]
fn a_function_on_one_line_has_no_boxes() {
    assert!(Fixture::new("fn a() { one() }\nfn b();\n").flow().functions.is_empty());
}

#[test]
fn a_control_expression_divides_the_run() {
    let fixture = Fixture::new("fn a() {\n    one();\n    if b {\n        two();\n    }\n    three();\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Run: one();", "If: if b {", "  [yes]", "    Run: two();", "Run: three();"]
    );
}

#[test]
fn a_comment_above_a_control_expression_is_in_its_head() {
    let fixture = Fixture::new("fn a() {\n    one();\n    // Why.\n    if b {\n        two();\n    }\n}\n");
    assert_eq!(fixture.boxes(), ["Run: one();", "If: // Why. if b {", "  [yes]", "    Run: two();"]);
}

#[test]
fn a_comment_at_the_end_of_a_line_stays_with_its_statement() {
    let fixture = Fixture::new("fn a() {\n    one(); // Why.\n    if b {\n        two();\n    }\n}\n");
    assert_eq!(fixture.boxes(), ["Run: one(); // Why.", "If: if b {", "  [yes]", "    Run: two();"]);
}

#[test]
fn the_text_after_a_control_expression_starts_at_its_brace() {
    let fixture = Fixture::new("fn a() {\n    let c = match b {\n        1 => 2,\n        _ => 3,\n    }.max(4);\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Match: let c = match b {", "  [] 1 => 2,", "  [] _ => 3,", "Run: }.max(4);"]
    );
}

#[test]
fn closing_brackets_after_a_control_expression_have_no_box() {
    let fixture = Fixture::new("fn a() {\n    one(match b {\n        _ => 3,\n    });\n    two();\n}\n");
    assert_eq!(fixture.boxes(), ["Match: one(match b {", "  [] _ => 3,", "Run: two();"]);
}

#[test]
fn a_named_closure_and_an_inner_function_are_definitions() {
    let fixture = Fixture::new("fn a() {\n    let b = |c: u8| c + 1;\n    fn d() {\n        one();\n    }\n    two();\n}\n");
    assert_eq!(
        fixture.boxes()[..5],
        ["Definition: let b = |c: u8|", "  []", "    Run: c + 1", "Definition: fn d() {", "  []"]
    );
}

#[test]
fn a_closure_with_its_own_lines_is_a_box() {
    let fixture = Fixture::new("fn a() {\n    spawn(move || {\n        one();\n    });\n}\n");
    assert_eq!(fixture.boxes(), ["Closure: spawn(move || {", "  [] -> ends", "    Run: one();"]);
}

#[test]
fn a_closure_whose_value_is_a_control_expression_is_a_box() {
    let fixture = Fixture::new("fn a() {\n    spawn(|| match b {\n        _ => 1,\n    });\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Closure: spawn(||", "  [] -> ends", "    Match: match b {", "      [] _ => 1,"]
    );
}
