//! How a box and a lane end, and which function a `return` leaves.

use super::Fixture;
use crate::flow::FlowInput;

#[test]
fn a_statement_that_leaves_ends_its_box() {
    let fixture = Fixture::new("fn a() {\n    one();\n    return;\n    two();\n}\n");
    assert_eq!(fixture.boxes(), ["Run: one(); return; -> Return", "Run: two();"]);
}

#[test]
fn a_break_and_a_continue_leave_the_box() {
    let fixture = Fixture::new("fn a() {\n    loop {\n        break;\n        continue;\n    }\n}\n");
    assert_eq!(
        fixture.boxes(),
        [
            "Loop: loop {",
            "  [] -> ends",
            "    Run: break; -> Break",
            "    Run: continue; -> Continue"
        ]
    );
}

#[test]
fn a_macro_that_stops_ends_its_box() {
    let fixture = Fixture::new("fn a() {\n    panic!(\"no\");\n    println!(\"yes\");\n}\n");
    assert_eq!(fixture.boxes(), ["Run: panic!(\"no\"); -> Stop", "Run: println!(\"yes\");"]);
}

#[test]
fn a_chain_after_a_return_leaves_its_box() {
    let fixture = Fixture::new("fn a() {\n    return b.with(|c| {\n        one(c);\n    });\n}\n");
    assert_eq!(fixture.boxes(), ["Chain: return b -> Leaves", "  [fn] .with(|c| {", "    Run: one(c);"]);
}

#[test]
fn a_decision_ends_when_each_of_its_lanes_ends() {
    let fixture = Fixture::new(
        "fn a() {\n    loop {\n        if b {\n            return;\n        } else {\n            break;\n        }\n    }\n    if c {\n        if d {\n            return;\n        }\n    }\n}\n",
    );
    let lanes: Vec<String> = fixture.boxes().into_iter().filter(|row| row.contains('[')).collect();
    assert_eq!(
        lanes,
        [
            "  [] -> ends",
            "      [yes] -> ends",
            "      [else] -> ends",
            "  [yes]",
            "      [yes] -> ends"
        ]
    );
}

#[test]
fn a_short_case_that_leaves_ends_its_lane() {
    let fixture = Fixture::new("fn a() {\n    match b {\n        1 => return,\n        _ => two(),\n    }\n}\n");
    assert_eq!(fixture.boxes(), ["Match: match b {", "  [] 1 => return, -> ends", "  [] _ => two(),"]);
}

#[test]
fn a_return_with_a_value_and_one_with_no_value_have_different_signs() {
    let fixture = Fixture::new("fn a() {\n    return;\n    return 1;\n}\n");
    assert_eq!(fixture.signs("rR"), ["R return", "r return"]);
}

#[test]
fn a_return_in_a_closure_with_no_box_leaves_only_the_closure() {
    let fixture = Fixture::new("fn a() {\n    one(|| return 1);\n    async { return 2 };\n    return 3;\n}\n");
    assert_eq!(fixture.signs("r"), ["r return"]);
    assert_eq!(fixture.flow().functions[&1].inner_returns, [3, 2]);
}

#[test]
fn a_return_in_a_closure_with_a_box_shows_as_a_return() {
    let fixture = Fixture::new("fn a() {\n    one(|| {\n        return 1;\n    });\n}\n");
    assert_eq!(fixture.signs("r"), ["r return"]);
    assert_eq!(fixture.flow().functions[&1].inner_returns, [0; 0]);
}

#[test]
fn an_old_file_has_the_words_of_the_boxes_and_no_box() {
    let fixture =
        Fixture::new("fn a() {\n    match b {\n        _ => return 1,\n    }\n    one(|| return 2);\n    async {\n        return 3;\n    };\n}\n");
    let old = FlowInput {
        text: fixture.text,
        ..FlowInput::default()
    }
    .old_flow();
    assert_eq!(fixture.draw_signs(&old, "xr"), ["x match", "r return"]);
    assert!(old.functions.is_empty());
}
