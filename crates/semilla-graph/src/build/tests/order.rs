//! The places of the deleted lines and of the notes.

use semilla_core::treereview::{ReviewRow, RowKind, RowSide};
use serde_json::{Value, json};

use super::LIB_PATH;
use super::change::Change;

/// The rows of the first card after a change of one file.
fn rows(old: &str, new: &str, intent: &str) -> Value {
    let intent = format!("file \"src/lib.rs\" {{ {intent} }}");
    Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], &intent).member(0)[10].clone()
}

#[test]
fn a_deleted_line_is_between_its_neighbors_of_the_old_text() {
    let old = "fn run() {\n    first();\n    second();\n    third();\n    last(1);\n}\n";
    let new = "fn run() {\n    first();\n    third();\n    last(2);\n}\n";
    let card = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first();"],
        [2, 1, "second();"],
        [0, 1, "third();"],
        [2, 1, "last(<del>1</del>);"],
        [1, 1, "last(<ins>2</ins>);"],
        [0, 0, "}"]
    ]);
    let intent = "file \"src/lib.rs\" { remove { second(); } rewrite { last(1) } => { last(2) } }";
    let mut change = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent);
    assert_eq!(change.member(0)[10], card);
    // One statement has the two changes and no line between them.
    let mut lines: Vec<ReviewRow> = change.view.statements.iter().flat_map(|statement| statement.lines.clone()).collect();
    lines.retain(|row| row.side != Some(RowSide::Both));
    change.view.statements.truncate(1);
    change.view.statements[0].lines = lines;
    assert_eq!(change.member(0)[10], card);
}

#[test]
fn a_kept_line_with_a_number_of_the_old_text_does_not_hide_the_deleted_line() {
    let text = "fn run() {\n    first();\n}\n";
    let mut change = Change::of(&[(LIB_PATH, text)], &[(LIB_PATH, "")], "remove fn run");
    let lines = &mut change.view.statements[0].lines;
    lines
        .iter_mut()
        .filter(|row| row.line == 2)
        .for_each(|row| row.side = Some(RowSide::Both));
    assert_eq!(change.member(0)[10], json!([[2, 0, "fn run() {"], [2, 1, "first();"], [2, 0, "}"]]));
}

#[test]
fn a_removed_function_is_in_the_module_with_the_new_name() {
    let old = "mod a {\n    fn run() {\n        first();\n    }\n\n    fn stay() {}\n}\n";
    let new = "mod b {\n    fn stay() {}\n}\n";
    let change = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], "rename mod a => b remove fn run in mod a");
    let names: Vec<String> = change.members().into_iter().map(|(name, _, _)| name).collect();
    assert_eq!(names, ["b > run", "b > stay", "file lines"]);
}

#[test]
fn a_blank_line_above_a_deleted_line_stays_above_it() {
    let old = "fn run() {\n    first();\n\n    second();\n    third();\n}\n";
    let new = "fn run() {\n    first();\n\n    third();\n}\n";
    let card = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first();"],
        [0, 0, ""],
        [2, 1, "second();"],
        [0, 1, "third();"],
        [0, 0, "}"]
    ]);
    assert_eq!(rows(old, new, "remove { second(); }"), card);
}

#[test]
fn a_removed_function_has_only_deleted_lines() {
    let card = json!([[2, 0, "fn run() {"], [2, 1, "first();"], [2, 0, "}"]]);
    assert_eq!(rows("fn run() {\n    first();\n}\n", "", "remove fn run"), card);
}

#[test]
fn the_changed_part_after_a_wide_character_is_correct() {
    let text = |number: u32| format!("fn run() {{\n    say(\"\u{e9}\u{1f600}\\t\t\", {number});\n}}\n");
    let card = json!([
        [0, 0, "fn run() {"],
        [2, 1, "say(\"\u{e9}\u{1f600}\\t\t\", <del>1</del>);"],
        [1, 1, "say(\"\u{e9}\u{1f600}\\t\t\", <ins>2</ins>);"],
        [0, 0, "}"]
    ]);
    assert_eq!(rows(&text(1), &text(2), "rewrite { 1 } => { 2 }"), card);
}

#[test]
fn a_note_of_a_statement_with_no_line_is_on_the_card_of_its_file() {
    let mut change = Change::total();
    change.view.statements[0].lines = vec![ReviewRow {
        kind: RowKind::Note,
        text: "a note".to_string(),
        ..ReviewRow::default()
    }];
    let mut with_note = change.cards();
    with_note.retain(|(_, _, rows)| rows.as_array().unwrap().contains(&json!([3, 0, "a note"])));
    let paths: Vec<&str> = with_note.iter().map(|(_, path, _)| path.as_str()).collect();
    assert_eq!(paths, [LIB_PATH]);
}

#[test]
fn a_moved_file_names_its_old_path() {
    let text = "fn run() {\n    first();\n}\n";
    let change = Change::of(&[("src/a.rs", text)], &[("src/b.rs", text)], "file \"src/a.rs\" => \"src/b.rs\" {}");
    let rows: Vec<Value> = change.cards().into_iter().map(|(_, _, rows)| rows).collect();
    assert_eq!(rows, [json!([[3, 0, "the old path of this file: src/a.rs"]])]);
}

/// A substep has its own changes. The changes of a step are in the order of its substeps, and a change
/// in two substeps has the place of the first one.
#[test]
fn the_changes_of_a_step_are_in_the_order_of_its_substeps() {
    let text = |[a, b, c]: [u8; 3]| {
        let functions = [("a", a), ("b", b), ("c", c)];
        functions
            .map(|(name, number)| format!("fn {name}() {{\n    run({number});\n}}\n"))
            .concat()
    };
    let edit = |number: u8| format!("rewrite {{ {number} }} => {{ {} }}", number + 3);
    let [one, two, three] = [1, 2, 3].map(edit);
    let intent = format!("step \"All.\" {{ step \"Last.\" {{ {three} }} step \"Two.\" {{ step \"First.\" {{ {one} }} {two} }} }}");
    let change = Change::of(&[(LIB_PATH, &text([1, 2, 3]))], &[(LIB_PATH, &text([4, 5, 6]))], &intent);
    let index = change.json("index.json");
    let substeps = json!([
        { "n": [1], "t": "Last.", "m": [2] },
        { "n": [2], "t": "Two.", "m": [1, 0] },
        { "n": [2, 1], "t": "First.", "m": [0] },
    ]);
    assert_eq!(index["steps"], json!([{ "n": 1, "t": "All.", "m": [2, 1, 0], "p": substeps }]));
}
