//! The boxes and the signs of a card.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use super::change::Change;
use crate::build::Flows;
use crate::facts::{FileNames, Local, Meaning, Name};
use crate::flow::{
    BoxKind, Exit, ExplicitType, FileFlow, FlowBox, FlowFacts, FlowInput, FunctionFlow, Lane, MacroString, Sign, Span, Spot, StringMoves,
};

const PATH: &str = "src/lib.rs";

/// A new function with the flow of its file.
struct Function<'t> {
    text: &'t str,
    flow: FileFlow,
}

impl Function<'_> {
    fn change(self) -> Change {
        let mut change = Change::of(&[(PATH, "")], &[(PATH, self.text)], "file \"src/lib.rs\" { add fn run }");
        change.flows.new.insert(PATH.to_string(), self.flow);
        change
    }

    fn run(span: Span, exit: Exit) -> FlowBox {
        FlowBox {
            kind: BoxKind::Run,
            head: vec![span],
            lanes: Vec::new(),
            exit,
            chains: Vec::new(),
        }
    }

    /// The flow of a function whose statements are one run.
    fn one_run(body: Spot, last: Spot) -> BTreeMap<u32, FunctionFlow> {
        let flow = FunctionFlow {
            body,
            boxes: vec![Self::run(Span(body, last), Exit::Next)],
            inner_returns: Vec::new(),
        };
        [(1, flow)].into()
    }
}

/// The signs of a row.
fn signs(card: &Value, row: usize) -> &Value {
    &card[10][row][3]
}

#[test]
fn a_box_has_the_rows_of_its_lines() {
    let lane = Lane {
        label: "yes".to_string(),
        head: Vec::new(),
        boxes: vec![Function::run(Change::span((2, 12), (3, 8)), Exit::Return)],
        ends: true,
        falls: false,
        tail: Vec::new(),
        chains: Vec::new(),
    };
    let decision = FlowBox {
        kind: BoxKind::If,
        head: vec![Change::span((1, 16), (2, 12))],
        lanes: vec![lane],
        exit: Exit::Next,
        chains: Vec::new(),
    };
    let flow = FunctionFlow {
        body: Spot { line: 1, at: 16 },
        boxes: vec![decision, Function::run(Change::span((4, 0), (5, 5)), Exit::Next)],
        inner_returns: Vec::new(),
    };
    let sign = Sign {
        at: 0,
        size: 6,
        letter: 'k',
        word: Some("leave".to_string()),
    };
    let function = Function {
        text: "fn run(a: u32) {\n    if a.is_ok() {\n        return 0;\n    }\n    end()\n}\n",
        flow: FileFlow {
            functions: [(1, flow)].into(),
            signs: [(3, vec![sign])].into(),
            ..FileFlow::default()
        },
    };
    let card = function.change().member(0);
    let decision = json!(["if", [1, 1], [["yes", [], [["b", [2, 2], "return"]], 1]], 0]);
    // The frame of the first box shows the bracket on row 3, so the second box does not have it.
    assert_eq!(card[11], json!([[0, 0], [decision, ["b", [4, 4], 0]], [], []]));
    assert_eq!(signs(&card, 2), &json!([[0, 6, "k", "leave"]]));
    assert_eq!(signs(&card, 4), &json!(null));
}

#[test]
fn a_row_of_two_boxes_has_two_pieces() {
    let flow = FunctionFlow {
        body: Spot { line: 1, at: 8 },
        boxes: vec![
            Function::run(Change::span((1, 8), (2, 8)), Exit::Next),
            Function::run(Change::span((2, 8), (2, 15)), Exit::Next),
        ],
        inner_returns: Vec::new(),
    };
    let function = Function {
        text: "fn run() {\n    first(); last();\n}\n",
        flow: FileFlow {
            functions: [(1, flow)].into(),
            ..FileFlow::default()
        },
    };
    // The number of a piece starts after the numbers of the three rows.
    let pieces = json!([[1, 0, 8], [1, 9, 16]]);
    assert_eq!(
        function.change().member(0)[11],
        json!([[0, 0], [["b", [3, 3], 0], ["b", [4, 4], 0]], [], pieces])
    );
}

#[test]
fn a_constant_with_a_function_has_boxes() {
    let text = "const run = (a) => {\n  switch (a) {\n    case 1:\n      b()\n    default:\n      c()\n  }\n}\n";
    let mut change = Change::of(&[("a.js", "")], &[("a.js", text)], "file \"a.js\" { add const run }");
    change.flows = Flows::of(&change.old, &change.new, &change.facts);
    // The bit 2 of the first case says that it runs on into the next case.
    let cases = json!([["", [2, 2], [["b", [3, 3], 0]], 2], ["", [4, 4], [["b", [5, 5], 0]], 0]]);
    assert_eq!(change.member(0)[11], json!([[0, 0], [["match", [1, 1], cases, 0]], [], []]));
}

#[test]
fn a_type_is_hidden_when_a_tap_on_the_name_shows_it() {
    let explicit = ExplicitType {
        names: vec![(2, 8)],
        pattern: "a".to_string(),
        text: "u32".to_string(),
        span: Change::span((2, 4), (2, 8)),
        equal: Some(Spot { line: 2, at: 8 }),
    };
    let function = Function {
        text: "fn run() {\n    let a: u32 = one();\n}\n",
        flow: FileFlow {
            functions: Function::one_run(Spot { line: 1, at: 8 }, Spot { line: 2, at: 15 }),
            types: vec![explicit],
            ..FileFlow::default()
        },
    };
    let mut change = function.change();
    assert_eq!(signs(&change.member(0), 1), &json!(null));
    let name = Name {
        line: 2,
        first: 8,
        last: 9,
        meaning: Meaning::Local(0),
        definition: true,
    };
    let local = Local {
        text: "let a: u32".to_string(),
        types: Vec::new(),
    };
    let names = FileNames {
        names: vec![name],
        locals: [(0, local)].into(),
    };
    change.facts.files.insert(PATH.to_string(), names);
    assert_eq!(signs(&change.member(0), 1), &json!([[5, 5, "t"]]));
}

#[test]
fn an_argument_goes_to_its_place_in_a_format_string() {
    let string = MacroString {
        name: "log".to_string(),
        argument: 0,
        places: 1,
        after: 1,
        moves: Some(StringMoves {
            places: vec![(Spot { line: 2, at: 9 }, 0, Change::span((2, 12), (2, 13)))],
            gone: Change::span((2, 11), (2, 13)),
        }),
        span: Change::span((2, 5), (2, 14)),
    };
    // A call with a place and no argument shows that the macro takes no format string.
    let other = MacroString {
        after: 0,
        moves: None,
        span: Change::span((3, 5), (3, 11)),
        ..string.clone()
    };
    let card = |strings: Vec<MacroString>| {
        let function = Function {
            text: "fn run() {\n    log!(\"is {}\", a);\n    log!(\"{}\");\n}\n",
            flow: FileFlow {
                functions: Function::one_run(Spot { line: 1, at: 8 }, Spot { line: 3, at: 11 }),
                strings,
                ..FileFlow::default()
            },
        };
        function.change().member(0)
    };
    assert_eq!(signs(&card(vec![string.clone()]), 1), &json!([[10, 0, "f", [[1, 14, 15]]], [12, 3, "g"]]));
    assert_eq!(signs(&card(vec![string, other]), 1), &json!(null));
}

/// The class of each row with an argument that goes into its format string. The first call of the
/// function has no change.
fn rows_with_moved_arguments(old: &str, new: &str) -> Vec<Value> {
    let text = |call: &str| format!("fn run(a: u8, b: u8) {{\n    log!(\"is {{}}\", b);\n    {call};\n}}\n");
    let [old_text, new_text] = [old, new].map(text);
    let intent = format!("file \"src/lib.rs\" {{ in fn run {{ replace {{ {old} }} => {{ {new} }} }} }}");
    let mut change = Change::of(&[(PATH, &old_text)], &[(PATH, &new_text)], &intent);
    let input = |text| FlowInput {
        path: Path::new(PATH),
        text,
        facts: FlowFacts::default(),
    };
    change.flows.old.insert(PATH.to_string(), input(&old_text).old_flow());
    change.flows.new.insert(PATH.to_string(), input(&new_text).flow());
    let card = change.member(0);
    let is_moved = |row: &&Value| row[3].as_array().is_some_and(|signs| signs.iter().any(|sign| sign[2] == "f"));
    let rows = card[10].as_array().expect("a list of rows").iter();
    rows.filter(is_moved).map(|row| row[0].clone()).collect()
}

#[test]
fn an_argument_stays_when_the_change_only_puts_it_into_the_string() {
    assert_eq!(rows_with_moved_arguments("log!(\"{}\", a)", "log!(\"{a}\")"), [0]);
    assert_eq!(rows_with_moved_arguments("log!(\"{}\", a,)", "log!(\"{a}\")"), [0]);
    assert_eq!(rows_with_moved_arguments("log!(\"{:?} {b}\", a)", "log!(\"{a:?} {}\", b)"), [0]);
    assert_eq!(rows_with_moved_arguments("log!(\"{}\", a)", "log!(\"{}\", b)"), [0, 2, 1]);
    assert_eq!(rows_with_moved_arguments("log!(\"{}\", a)", "say!(\"{}\", a)"), [0, 2, 1]);
    assert_eq!(rows_with_moved_arguments("log!(\"{}\", a)", "log!(\"{a}.\")"), [0, 2]);
}

#[test]
fn a_sign_counts_the_units_of_the_text_of_the_page() {
    let sign = Sign {
        at: 9,
        size: 3,
        letter: 'k',
        word: None,
    };
    let function = Function {
        text: "fn run() {\n    a(\"\u{e9} \u{1f600}\"); end();\n}\n",
        flow: FileFlow {
            signs: [(2, vec![sign])].into(),
            ..FileFlow::default()
        },
    };
    // The word `end` is after 9 characters that are not white space. In the text of the page it
    // is after 12 units: the face has two units, and there are two spaces.
    assert_eq!(signs(&function.change().member(0), 1), &json!([[12, 3, "k"]]));
}

#[test]
fn a_sign_with_its_end_on_a_row_below_goes_past_the_end_of_its_row() {
    let names = [
        "first_long_name",
        "second_long_name",
        "third_long_name",
        "fourth_long_name",
        "fifth_long_name",
    ];
    let line = format!("run({}, {})", names.join(", "), names.join(", "));
    let sign = Sign {
        at: 0,
        size: u32::try_from(line.split_whitespace().map(str::len).sum::<usize>()).unwrap(),
        letter: 'k',
        word: None,
    };
    let text = format!("fn run() {{\n    {line}\n}}\n");
    let function = Function {
        text: &text,
        flow: FileFlow {
            signs: [(2, vec![sign])].into(),
            ..FileFlow::default()
        },
    };
    let card = function.change().member(0);
    assert_eq!(card[10][1], json!([1, 1, "run(", [[0, 5, "k"]]]));
}
