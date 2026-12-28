//! How a box and a lane end, and which function a `return` leaves.

use super::Fixture;
use crate::facts::Symbol;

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
            "Loop: loop { -> Leaves",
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
    assert_eq!(fixture.flow().functions[&1].inner_returns, [2, 3]);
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
    let old = fixture.old_flow();
    assert_eq!(fixture.draw_signs(&old, "xr"), ["x match", "r return"]);
    assert!(old.functions.is_empty());
}

#[test]
fn the_type_of_a_macro_decides_if_it_stops() {
    let exits = |code: &str, kind: &str| {
        Fixture::new("fn a() {\n    panic!(\"b\");\n    fail!(\"c\");\n}\n")
            .value(code, kind)
            .boxes()
    };
    assert_eq!(exits("fail!(\"c\")", "!"), ["Run: panic!(\"b\"); -> Stop", "Run: fail!(\"c\"); -> Stop"]);
    assert_eq!(exits("panic!(\"b\")", "()"), ["Run: panic!(\"b\"); fail!(\"c\");"]);
    assert_eq!(exits("panic!(\"b\")", "{unknown}"), ["Run: panic!(\"b\"); -> Stop", "Run: fail!(\"c\");"]);
}

#[test]
fn a_call_with_a_signature_that_never_returns_stops() {
    let exits = |signature: &str| {
        let symbol = Symbol {
            signature: signature.to_string(),
            ..Symbol::default()
        };
        let fixture = Fixture::new("fn a() {\n    process::exit(1);\n    b.exit();\n    two();\n}\n");
        fixture.item("exit", symbol).boxes()
    };
    let stops = ["Run: process::exit(1); -> Stop", "Run: b.exit(); -> Stop", "Run: two();"];
    assert_eq!(exits("pub fn exit(code: i32) -> !"), stops);
    assert_eq!(exits("fn exit<T>(self) -> !\nwhere\n    T: Clone,"), stops);
    let goes_on = ["Run: process::exit(1); b.exit(); two();"];
    assert_eq!(exits("fn exit(stop: fn() -> !)"), goes_on);
    assert_eq!(exits("fn exit(stop: fn() -> !) -> u8"), goes_on);
}

#[test]
fn the_arguments_after_a_closure_are_in_its_box() {
    let fixture = Fixture::new("fn a() {\n    return with(|c| {\n        one(c);\n    }, 2);\n}\n");
    let rows = [
        "Closure: return with(|c| { -> Leaves",
        "  [] -> ends",
        "    Run: one(c);",
        "  tail }, 2);",
    ];
    assert_eq!(fixture.boxes(), rows);
}

#[test]
fn a_chain_that_never_returns_leaves_its_box() {
    let symbol = Symbol {
        signature: "fn run(self, each: impl Fn(u8)) -> !".to_string(),
        ..Symbol::default()
    };
    let fixture = Fixture::new("fn a() {\n    b.run(|c| {\n        one(c);\n    });\n}\n").item("run", symbol);
    assert_eq!(fixture.boxes(), ["Chain: b -> Leaves", "  [fn] .run(|c| {", "    Run: one(c);"]);
}
