//! [R155-2] The changed lines that no statement shows.

use semilla_core::treereview::RowSide;
use semilla_core::view::Status;
use serde_json::{Value, json};

use super::change::Change;
use super::{LIB_PATH, TOTAL, check};

/// The names and the rows of the cards of a change whose statements show no line.
fn cards(old: &str, new: &str, intent: &str) -> Value {
    let mut change = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent);
    for statement in &mut change.view.statements {
        statement.lines.clear();
    }
    change.cards().into_iter().map(|(name, _, rows)| json!([name, rows])).collect()
}

#[test]
fn a_line_that_no_statement_shows_is_removed_or_new() {
    let old = "fn run() {\n    first();\n    second();\n}\n";
    let new = "fn run() {\n    first();\n    third();\n}\n";
    let rows = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first();"],
        [2, 1, "<del>second</del>();"],
        [1, 1, "<ins>third</ins>();"],
        [0, 0, "}"]
    ]);
    let intent = "file \"src/lib.rs\" { remove { second(); } add { third(); } }";
    assert_eq!(cards(old, new, intent), json!([["run", rows]]));
}

#[test]
fn a_line_with_new_words_has_only_the_words_marked() {
    let intent = "file \"src/lib.rs\" { rewrite { a() } => { a() + b() } }";
    let rows = json!([[0, 0, "fn run() {"], [1, 1, "a() <ins>+ b()</ins>"], [0, 0, "}"]]);
    assert_eq!(
        cards("fn run() {\n    a()\n}\n", "fn run() {\n    a() + b()\n}\n", intent),
        json!([["run", rows]])
    );
}

#[test]
fn a_deleted_line_is_directly_above_the_line_with_its_words() {
    let old = "fn run() {\n    Place {\n        kind: changed,\n    }\n}\n";
    let new = "fn run() {\n    Place {\n        first: 1,\n        kind: moved,\n    }\n}\n";
    let intent = "file \"src/lib.rs\" { add { first: 1 } before { kind: changed } rewrite { changed } => { moved } }";
    let rows = json!([
        [0, 0, "fn run() {"],
        [0, 1, "Place {"],
        [1, 2, "first: 1,"],
        [2, 2, "kind: <del>changed</del>,"],
        [1, 2, "kind: <ins>moved</ins>,"],
        [0, 1, "}"],
        [0, 0, "}"]
    ]);
    assert_eq!(cards(old, new, intent), json!([["run", rows]]));
}

#[test]
fn a_change_of_the_line_breaks_alone_is_no_change() {
    let old = "fn run() {\n    first(1, 2);\n    second();\n}\n";
    let new = "fn run() {\n    first(\n        1,\n        2,\n    );\n}\n";
    let intent = "file \"src/lib.rs\" { remove { second(); } }";
    let card = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent).member(0);
    let rows = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first("],
        [0, 2, "1,"],
        [0, 2, "2,"],
        [0, 1, ");"],
        [2, 1, "second();"],
        [0, 0, "}"]
    ]);
    assert_eq!(card[10], rows);
}

#[test]
fn an_item_with_a_different_place_in_its_file_has_a_note() {
    let [first, second] = ["first", "second"].map(|name| format!("fn {name}() {{\n    {name}_call();\n    end();\n}}\n"));
    let long = second.replace("    end();\n", "    middle();\n    end();\n");
    let (old, new) = (first.clone() + &long, long + &first);
    let intent = "move { fn first() { first_call(); end(); } } to after { fn second() { $..b } }";
    let cards = Change::of(&[(LIB_PATH, &old)], &[(LIB_PATH, &new)], intent).cards();
    let first: Vec<(&str, &Value)> = cards.iter().map(|(name, _, rows)| (name.as_str(), &rows[0])).collect();
    let note = json!([3, 0, "a different place in the file: before, this was at line 4"]);
    assert_eq!(first, [("first", &note)]);
}

#[test]
fn a_row_with_a_wrong_text_is_an_error() {
    let error = check(&Change::total(), |cards| {
        cards.get_mut(&TOTAL).unwrap().rows[0].code.text.push('x');
    });
    assert_eq!(
        error.unwrap_err().to_string(),
        "the page shows a wrong text for the line 4 of the new text of src/lib.rs"
    );
}

#[test]
fn a_changed_line_that_a_statement_shows_as_kept_is_new() {
    let mut change = Change::total();
    let lines = &mut change.view.statements[0].lines;
    lines.retain(|row| row.side != Some(RowSide::Old));
    for row in lines.iter_mut().filter(|row| row.side == Some(RowSide::New)) {
        row.side = Some(RowSide::Both);
        row.changed.clear();
    }
    assert_eq!(change.member(TOTAL)[10][1], json!([1, 1, "cart.sum() <ins>+ 1</ins>"]));
}

#[test]
fn a_removed_item_and_a_new_item_with_one_name_both_show() {
    let old = "fn run() {\n    first();\n}\n";
    let new = "fn run(a: u32) -> u32 {\n    a + 1\n}\n";
    let intent = "file \"src/lib.rs\" { replace fn run }";
    let mut change = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent);
    // The two items are no pair, and the statement does not show them.
    change.view.statements[0].lines.clear();
    let items = &mut change.view.projects.get_mut(&1).unwrap().items;
    let mut removed = items[0].clone();
    (items[0].old, items[0].status) = (None, Status::Added);
    (removed.new, removed.status) = (None, Status::Removed);
    items.push(removed);
    let classes = |rows: &Value| rows.as_array().unwrap().iter().map(|row| row[0].as_u64().unwrap()).collect::<Vec<_>>();
    let cards: Vec<(String, Vec<u64>)> = change.cards().iter().map(|(name, _, rows)| (name.clone(), classes(rows))).collect();
    assert_eq!(cards, [("run".to_string(), vec![1, 1, 1]), ("run".to_string(), vec![2, 2, 2])]);
}

/// The names and the rows of the cards of a new file.
fn new_cards(text: &str) -> Value {
    let change = Change::of(&[], &[(LIB_PATH, text)], "add file \"src/lib.rs\"");
    change.cards().into_iter().map(|(name, _, rows)| json!([name, rows])).collect()
}

#[test]
fn a_line_with_two_items_is_whole_on_the_card() {
    let line = "impl Cafe { fn run() {} }";
    let cards = json!([["definition", [[1, 0, "struct Cafe;"]]], ["run", [[1, 0, line]]]]);
    assert_eq!(new_cards(&format!("struct Cafe;\n{line}\n")), cards);
    let functions = "fn first() {} fn second() {}";
    assert_eq!(new_cards(&format!("{functions}\n")), json!([["second", [[1, 0, functions]]]]));
}

#[test]
fn a_changed_word_in_a_line_with_two_items_has_its_mark() {
    let old = "fn first() {} fn second() { a(); }\n";
    let new = "fn first() {} fn second() { b(); }\n";
    let intent = "file \"src/lib.rs\" { rewrite { a() } => { b() } }";
    let rows = json!([
        [2, 0, "fn first() {} fn second() { <del>a</del>(); }"],
        [1, 0, "fn first() {} fn second() { <ins>b</ins>(); }"]
    ]);
    assert_eq!(cards(old, new, intent), json!([["second", rows]]));
}

#[test]
fn a_function_that_starts_and_ends_on_the_lines_of_its_block_has_whole_lines() {
    let old = "impl Cafe { fn run() {\n    a();\n} }\n";
    let new = "impl Cafe { fn run() {\n    b();\n} }\n";
    let intent = "file \"src/lib.rs\" { rewrite { a() } => { b() } }";
    let rows = json!([
        [0, 0, "impl Cafe { fn run() {"],
        [2, 1, "<del>a</del>();"],
        [1, 1, "<ins>b</ins>();"],
        [0, 0, "} }"]
    ]);
    assert_eq!(cards(old, new, intent), json!([["run", rows]]));
}
