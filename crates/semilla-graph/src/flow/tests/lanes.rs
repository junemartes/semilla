//! The lanes of the decisions and of the loops.

use super::Fixture;

#[test]
fn each_branch_of_an_if_is_a_lane() {
    let fixture = Fixture::new("fn a() {\n    if b {\n        one();\n    } else if c {\n        two();\n    } else {\n        three();\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "If: if b {",
            "  [yes]",
            "    Run: one();",
            "  [else if] } else if c {",
            "    Run: two();",
            "  [else]",
            "    Run: three();"
        ]
    );
}

#[test]
fn an_if_with_a_block_on_one_line_has_no_box() {
    let fixture = Fixture::new("fn a() {\n    let d = if b { 1 } else {\n        2\n    };\n}\n");
    assert_eq!(fixture.boxes(), ["Run: let d = if b { 1 } else { 2 };"]);
}

#[test]
fn a_let_with_an_else_has_one_lane() {
    let fixture = Fixture::new("fn a() {\n    let Some(b) = c else {\n        return;\n    };\n    one(b);\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "If: let Some(b) = c else {",
            "  [no match] -> ends",
            "    Run: return; -> Return",
            "Run: one(b);"
        ]
    );
}

#[test]
fn a_comment_above_a_case_and_one_after_it_are_in_its_lane() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        // One.\n        1 => c, // First.\n        // Two.\n        _ => d,\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Match: match b {", "  [] // One. 1 => c, // First.", "  [] // Two. _ => d,"]
    );
}

#[test]
fn a_case_with_a_block_has_the_boxes_of_the_block() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        1 if c => {\n            one();\n        }\n        _ => {}\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["Match: match b {", "  [] 1 if c => {", "    Run: one();", "  [] _ => {}"]
    );
}

#[test]
fn a_comment_after_the_last_case_has_its_own_lane() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        _ => c,\n        // The end.\n    }\n}\n");
    assert_eq!(fixture.boxes(), ["Match: match b {", "  [] _ => c,", "  [] // The end."]);
}

#[test]
fn a_match_on_one_line_has_no_box() {
    let fixture = Fixture::new("fn a() {\n    match b { _ => c }\n}\n");
    assert_eq!(fixture.boxes(), ["Run: match b { _ => c }"]);
}

#[test]
fn each_kind_of_loop_has_one_lane() {
    let fixture = Fixture::new("fn a() {\n    for b in c {\n        one();\n    }\n    'd: while e {\n        two();\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "Loop: for b in c {",
            "  []",
            "    Run: one();",
            "Loop: 'd: while e {",
            "  []",
            "    Run: two();"
        ]
    );
}

#[test]
fn a_control_expression_in_a_block_is_a_box_in_the_lane() {
    let fixture = Fixture::new("fn a() {\n    if b {\n        for c in d {\n            one();\n        }\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        ["If: if b {", "  [yes]", "    Loop: for c in d {", "      []", "        Run: one();"]
    );
}

#[test]
fn a_block_with_code_on_the_line_of_a_brace_has_no_box() {
    let boxes = |text| Fixture::new(text).boxes();
    assert_eq!(
        boxes("fn a() {\n    if b { one();\n        two();\n    }\n}\n"),
        ["Run: if b { one(); two(); }"]
    );
    assert_eq!(
        boxes("fn a() {\n    if b {\n        one();\n        two(); }\n}\n"),
        ["Run: if b { one(); two(); }"]
    );
    assert_eq!(boxes("fn a() {\n    if b {\n    }\n}\n"), ["Run: if b { }"]);
}

#[test]
fn a_case_with_a_control_expression_has_its_box() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        1 => match c {\n            _ => 2,\n        },\n        _ => 3,\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "Match: match b {",
            "  [] 1 =>",
            "    Match: match c {",
            "      [] _ => 2,",
            "  [] _ => 3,"
        ]
    );
}

#[test]
fn a_block_in_a_condition_is_a_part_of_the_head() {
    let fixture = Fixture::new(
        "fn a() {\n    if unsafe { b() } {\n        one();\n    } else if const { c() } {\n        two();\n    } else {\n        three();\n    }\n}\n",
    );
    assert_eq!(
        fixture.boxes(),
        [
            "If: if unsafe { b() } {",
            "  [yes]",
            "    Run: one();",
            "  [else if] } else if const { c() } {",
            "    Run: two();",
            "  [else]",
            "    Run: three();"
        ]
    );
}

#[test]
fn a_block_before_the_body_of_a_loop_is_a_part_of_the_head() {
    let fixture = Fixture::new("fn a() {\n    while unsafe { b() } {\n        one();\n    }\n    for c in { d() } {\n        two();\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "Loop: while unsafe { b() } {",
            "  []",
            "    Run: one();",
            "Loop: for c in { d() } {",
            "  []",
            "    Run: two();"
        ]
    );
}

#[test]
fn an_if_in_a_condition_is_not_a_branch() {
    let fixture = Fixture::new("fn a() {\n    if if b { c } else { d } {\n        one();\n    }\n}\n");
    assert_eq!(fixture.boxes(), ["If: if if b { c } else { d } {", "  [yes]", "    Run: one();"]);
}
