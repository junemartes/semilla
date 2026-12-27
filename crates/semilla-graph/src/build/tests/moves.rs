//! The moves of lines from one item to a different item.

use semilla_core::treereview::RowKind;
use serde_json::{Value, json};

use super::change::Change;
use super::{LIB_PATH, moved};

/// The rows of the two functions of [`moved`].
fn rows(change: &Change) -> [Value; 2] {
    [0, 1].map(|member| change.member(member)[10].clone())
}

#[test]
fn a_statement_with_only_the_places_of_a_move_shows_its_lines() {
    let mut change = moved();
    let expected = (rows(&change), change.json("index.json")["moves"].clone());
    change.view.statements[0].lines.retain(|row| row.kind == RowKind::Place);
    let moves = change.json("index.json")["moves"].clone();
    assert_eq!((rows(&change), moves), expected);
}

#[test]
fn two_moves_of_one_line_have_two_rows() {
    let mut change = moved();
    let mut second = change.view.statements[0].clone();
    second.lines.retain(|row| row.kind == RowKind::Place);
    second.lines[0].sites.iter_mut().for_each(|site| site.last = site.first);
    change.view.statements.push(second);
    let [from, to] = rows(&change);
    assert_eq!(
        from,
        json!([[0, 0, "fn first() {"], [5, 1, "0"], [5, 1, "1"], [0, 1, "end();"], [0, 0, "}"]])
    );
    assert_eq!(
        to,
        json!([[0, 0, "fn second() {"], [0, 1, "start();"], [5, 1, "0"], [5, 1, "1"], [0, 0, "}"]])
    );
}

#[test]
fn the_impl_lines_of_two_files_have_two_cards() {
    let file = |note: &str| format!("impl Cart {{\n    // {note}\n}}\n");
    let types = |note: &str| format!("pub struct Cart;\n\n{}", file(note));
    let intent = "text \"one\" => \"two\"";
    let change = Change::of(
        &[(LIB_PATH, &file("one")), ("src/cart.rs", &types("one"))],
        &[(LIB_PATH, &file("two")), ("src/cart.rs", &types("two"))],
        intent,
    );
    let cards = change.cards();
    let cards: Vec<(&str, &str)> = cards.iter().map(|(name, path, _)| (name.as_str(), path.as_str())).collect();
    assert_eq!(cards, [("impl lines", "src/cart.rs"), ("impl lines", LIB_PATH)]);
}
