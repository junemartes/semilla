//! The data of the page of small changes.

mod calls;
mod change;
mod hidden;
mod moves;
mod order;
mod renames;
mod signs;

use std::collections::BTreeMap;

use semilla_core::treereview::{ReviewRow, RowKind};
use semilla_transform::Files;
use serde_json::json;

use self::change::{CART, Change, LIB};
use super::cards::{Cards, Record, Sources};
use super::library::LibraryMembers;
use super::names::Names;
use super::packages::Packages;
use super::project::Project;
use super::review::Review;
use super::trees::Trees;
use crate::facts::{Meaning, Name};

const LIB_PATH: &str = "src/lib.rs";
/// The number of the function `total` in the project of [`Change::total`].
const TOTAL: usize = 2;

#[test]
fn a_method_goes_to_the_type_that_its_file_imports() {
    let index = Change::total().json("index.json");
    let nodes = json!([
        { "f": 0, "k": "struct", "n": "Cart", "m": [0, 1, 3], "c": 0, "st": [] },
        { "f": 1, "k": "mod", "n": "lib.rs", "m": [2], "c": 1, "st": [1] },
    ]);
    assert_eq!(index["nodes"], nodes);
    let files = json!([
        { "p": "src/cart.rs", "r": "shop", "n": [0], "c": 0 },
        { "p": "src/lib.rs", "r": "shop", "n": [1], "c": 1 },
    ]);
    assert_eq!(index["files"], files);
    assert_eq!(index["steps"], json!([{ "n": 1, "t": "Add one.", "m": [TOTAL] }]));
}

/// The card of a class has all its text: the lines above it, and its methods.
#[test]
fn a_class_is_a_type_with_its_methods() {
    let text = |size: u8| format!("import a\n\n# A box.\n@a.kind\nclass Box:\n    size = {size}\n    def get(self):\n        return self.size\n");
    let intent = "file \"box.py\" { rewrite { 1 } => { 2 } }";
    let change = Change::of(&[("box.py", &text(1))], &[("box.py", &text(2))], intent);
    let node = json!({ "f": 0, "k": "class", "n": "Box", "m": [0, 1], "c": 2, "st": [1] });
    assert_eq!(change.json("index.json")["nodes"], json!([node]));
    let rows = json!([
        [0, 0, "# A box."],
        [0, 0, "@a.kind"],
        [0, 0, "class Box:"],
        [2, 1, "size = <del>1</del>"],
        [1, 1, "size = <ins>2</ins>"],
        [0, 1, "def get(self):"],
        [0, 2, "return self.size"]
    ]);
    assert_eq!(change.member(0)[10], rows);
}

#[test]
fn a_card_has_the_full_text_of_its_item_with_the_deleted_lines() {
    let old = "fn run() {\n    first();\n    second();\n    third();\n}\n";
    let new = "fn run() {\n    first();\n    fourth();\n    third();\n}\n";
    let intent = "file \"src/lib.rs\" { remove { second(); } add { fourth(); } after { first(); } }";
    let card = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent).member(0);
    let rows = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first();"],
        [2, 1, "second();"],
        [1, 1, "fourth();"],
        [0, 1, "third();"],
        [0, 0, "}"]
    ]);
    assert_eq!(card[10], rows);
    assert_eq!(card[5], json!([1, 1, 0, 0]));
}

#[test]
fn the_deleted_lines_have_the_order_of_the_file_and_the_notes_are_after_them() {
    let old = "fn run() {\n    first();\n    second();\n    third();\n}\n";
    let new = "fn run() {\n    first();\n    fourth();\n}\n";
    let intent = "file \"src/lib.rs\" { remove { third(); } remove { second(); } add { fourth(); } after { first(); } }";
    let mut change = Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent);
    change.view.statements[0].lines.push(ReviewRow {
        kind: RowKind::Note,
        text: "a note".to_string(),
        ..ReviewRow::default()
    });
    let rows = json!([
        [0, 0, "fn run() {"],
        [0, 1, "first();"],
        [2, 1, "second();"],
        [2, 1, "third();"],
        [3, 0, "a note"],
        [1, 1, "fourth();"],
        [0, 0, "}"]
    ]);
    assert_eq!(change.member(0)[10], rows);
}

/// The result of the check after a change of the cards.
fn check(change: &Change, edit: impl FnOnce(&mut Cards)) -> anyhow::Result<()> {
    let packages = Packages::of(&[&change.old, &change.new]);
    let moved = BTreeMap::new();
    let trees = Trees::of(&change.old, &change.new, &change.facts, &moved);
    let mut review = Review::of(&change.view, 1, &trees)?;
    let (mut project, places) = Project::of(&review, &packages, &trees);
    let kept = review.complete(&places, &mut Vec::new());
    let records = Record::all(&review, &places, &mut project, &packages);
    let library = LibraryMembers::add(&change.facts.library, &mut project, &packages);
    let sources = Sources {
        project: &project,
        trees: &trees,
        names: &Names::of(&change.facts, &change.flows, &project, &library),
        kept: &kept,
    };
    let mut cards = sources.cards(&records);
    edit(&mut cards);
    sources.check(&places, &cards, &[])
}

/// [R155-2]
#[test]
fn a_changed_line_with_no_row_is_an_error() {
    let change = Change::total();
    check(&change, |_| {}).unwrap();
    let error = check(&change, |cards| {
        cards.get_mut(&TOTAL).unwrap().rows.remove(1);
    });
    assert_eq!(
        error.unwrap_err().to_string(),
        "the page does not show the changed line 5 of the new text of src/lib.rs"
    );
}

/// [R155-2]
#[test]
fn a_line_after_the_end_of_its_file_is_an_error() {
    let mut change = moved();
    // The move goes to the lines 7 and 8, but the new text ends before line 8.
    let text = change.new.text(LIB_PATH).unwrap();
    let (short, _) = text.split_once("\n    two(2);").unwrap();
    change.new = Files::from_texts([(LIB_PATH.to_string(), short.to_string())].into());
    let error = change.source().page().unwrap_err().to_string();
    assert_eq!(
        error,
        "the page shows the line 8 of the new text of src/lib.rs, but the file ends before it"
    );
}

/// [R155-2]
#[test]
fn a_changed_line_outside_of_each_item_has_a_card() {
    let new = "# Shop\n\nNew text.\n";
    let intent = "file \"docs/shop.md\" changed";
    let change = Change::of(&[("docs/shop.md", "# Shop\n\nOld text.\n")], &[("docs/shop.md", new)], intent);
    let card = change.member(0);
    assert_eq!([&card[2], &card[5]], [&json!("changes"), &json!([1, 1, 0, 0])]);
}

/// [R155-4]
#[test]
fn an_item_of_the_project_has_the_same_number_with_no_facts() {
    let members = Change::total().members();
    let known = Change::total().with_facts().members();
    let names: Vec<&str> = members.iter().map(|(name, _, _)| name.as_str()).collect();
    assert_eq!(names, ["definition", "sum", "total", "double"]);
    assert_eq!(known[..members.len()], members[..]);
    assert_eq!(known[members.len()..], [("definition".to_string(), 2, 2)]);
}

/// [R155-4]
#[test]
fn a_page_with_no_facts_has_the_changes_with_no_link() {
    let card = Change::total().member(TOTAL);
    let rows = json!([
        [0, 0, "pub fn total(cart: &amp;Cart) -&gt; u32 {"],
        [1, 1, "cart.sum() <ins>+ 1</ins>"],
        [0, 0, "}"]
    ]);
    assert_eq!(card[10], rows);
    assert_eq!([&card[7], &card[8], &card[13]], [&json!([]), &json!([]), &json!({})]);
}

#[test]
fn a_name_has_a_link_to_its_definition() {
    let change = Change::total().with_facts();
    let card = change.member(TOTAL);
    let rows = json!([
        [
            0,
            0,
            "pub fn <a data-go=2 d>total</a>(<a v=0 d>cart</a>: &amp;<a data-go=0>Cart</a>) -&gt; u32 {"
        ],
        [1, 1, "<a v=0>cart</a>.<a data-go=1>sum</a>() <ins>+ 1</ins>"],
        [0, 0, "}"],
    ]);
    assert_eq!(card[10], rows);
    // The function `sum` is a call, and the type `Cart` is a different use.
    assert_eq!([&card[7], &card[8]], [&json!([1]), &json!([0])]);
    assert_eq!(card[13], json!({ "0": "cart: &Cart\u{1}0\u{2}" }));
    let names = change.json("names.json");
    assert_eq!(names["heads"]["2"], "pub fn total(cart: &Cart\u{1}0\u{2}) -> u32");
    assert_eq!(names["parts"], json!([["prices", "pub prices: Vec\u{1}4\u{2}<u32>", 0, [1]]]));
}

#[test]
fn a_name_of_a_field_and_a_variable_has_the_link_of_the_variable() {
    let mut change = Change::total().with_facts();
    let rows = change.member(TOTAL)[10].clone();
    let names = &mut change.facts.files.get_mut(LIB_PATH).unwrap().names;
    let variable = names.iter().find(|name| name.line == 5 && name.meaning == Meaning::Local(0)).unwrap();
    let field = Name {
        meaning: Meaning::Item(3),
        ..variable.clone()
    };
    names.push(field);
    assert_eq!(change.member(TOTAL)[10], rows);
}

#[test]
fn no_file_of_the_page_names_a_folder_of_the_computer() {
    let change = Change::total().with_facts();
    let page = change.source().page().unwrap();
    assert_eq!(change.json("index.json")["files"][2]["p"], "alloc/src/vec/mod.rs");
    let named: Vec<&String> = page
        .files
        .iter()
        .filter(|(_, text)| text.contains("user-a"))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(named, [""; 0]);
}

#[test]
fn a_file_has_its_deleted_lines_before_the_new_lines() {
    let change = Change::total();
    let source = change.json("s1.json");
    assert_eq!([&source[4], &source[5]], [&json!([2, 1, "cart.sum()"]), &json!([1, 1, "cart.sum() + 1"])]);
    assert_eq!(source.as_array().unwrap().len(), LIB.lines().count() + 1);
    // An item with no change has its text in a different file.
    assert_eq!(change.member(3)[10], json!(null));
    let double = json!([
        [[0, 0, "pub fn double(&amp;self) -&gt; u32 {"], [0, 1, "self.sum() * 2"], [0, 0, "}"]],
        null,
        {}
    ]);
    assert_eq!(change.json("f1.json"), json!({ "3": double }));
    assert_eq!(change.json("s0.json").as_array().unwrap().len(), CART.lines().count());
}

/// A change that moves two calls from the first function to the second function.
fn moved() -> Change {
    let old = "fn first() {\n    one();\n    two(1);\n    end();\n}\n\nfn second() {\n    start();\n}\n";
    let new = "fn first() {\n    end();\n}\n\nfn second() {\n    start();\n    one();\n    two(2);\n}\n";
    let intent = "file \"src/lib.rs\" { move { one(); two(1); } to after { start(); } { replace { two(1) } => { two(2) } } }";
    Change::of(&[(LIB_PATH, old)], &[(LIB_PATH, new)], intent)
}

#[test]
fn a_move_replaces_its_lines_in_the_two_cards() {
    let index = moved().json("index.json");
    let from = json!([0, "src/lib.rs", 2, 3, [[4, 0, "one();"], [2, 0, "two(<del>1</del>);"]]]);
    let to = json!([1, "src/lib.rs", 7, 8, [[4, 0, "one();"], [1, 0, "two(<ins>2</ins>);"]]]);
    assert_eq!(index["moves"], json!([{ "f": from, "t": to }]));
    let second = json!([[0, 0, "fn second() {"], [0, 1, "start();"], [5, 1, "0"], [0, 0, "}"]]);
    assert_eq!(index["members"][1][10], second);
    assert_eq!(
        [&index["members"][0][5], &index["members"][1][5]],
        [&json!([0, 1, 0, 2]), &json!([1, 0, 2, 0])]
    );
}
