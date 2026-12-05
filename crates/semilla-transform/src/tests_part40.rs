//! The tests of part 40: the review view as data, moved code in the view, and the lines of
//! several statements on one line.

use crate::tests_view37::Lib;
use crate::viewdata::{LineSide, PlaceKind, ReviewLine};
use crate::viewfold::ViewFold;

/// The text of the review is the print of its data, in each fold mode.
#[test]
fn the_text_of_the_review_is_the_print_of_its_data() {
    let lib = Lib::of(
        "fn a() {\n    let v = f(1, 2);\n    w();\n}\n",
        "fn a() {\n    let v = g(1, 3);\n    w();\n}\nfn b() {}\n",
    );
    let intent = "step \"s\" {\n    replace { f } => { g }\n    replace { 2 } => { 3 }\n}\nadd fn b\n";
    for fold in [ViewFold::Removed, ViewFold::Carried, ViewFold::Large] {
        let (verdict, view) = lib.verdict(intent, fold);
        assert_eq!(verdict.review_data(fold).unwrap_or_default().text(), view);
    }
}

/// Each line of the data carries its side, its file, its number, its text, and its marks; a
/// later statement of the line has a `see` line with its target.
#[test]
fn a_line_of_the_data_carries_its_side_number_and_marks() {
    let lib = Lib::of(
        "fn a() {\n    let v = f(1, 2);\n    w();\n}\n",
        "fn a() {\n    let v = g(1, 3);\n    w();\n}\n",
    );
    let intent = "step \"s\" {\n    replace { f } => { g }\n    replace { 2 } => { 3 }\n}\n";
    let (verdict, _) = lib.verdict(intent, ViewFold::Removed);
    let data = verdict.review_data(ViewFold::Removed).unwrap_or_default();
    let step = &data.steps[0];
    assert_eq!(step.text.as_deref(), Some("s"));
    let [first, second] = step.statements.as_slice() else {
        panic!("{data:?}");
    };
    assert_eq!((first.number, first.counts.as_str()), (1, "changed -1 +1"));
    assert_eq!(first.head, vec!["replace { f } => { g }".to_string()]);
    let block = &first.blocks[0];
    assert_eq!(block.place.as_ref().map(|place| place.kind), Some(PlaceKind::Changed));
    let added = block
        .lines
        .iter()
        .find(|line| matches!(line, ReviewLine::Code { side: LineSide::New, .. }));
    assert_eq!(
        added,
        Some(&ReviewLine::Code {
            side: LineSide::New,
            file: "src/lib.rs".to_string(),
            line: 2,
            text: "    let v = g(1, 3);".to_string(),
            marks: vec![1, 2],
        })
    );
    let see = second
        .blocks
        .iter()
        .flat_map(|block| &block.lines)
        .find(|line| matches!(line, ReviewLine::See { .. }));
    assert_eq!(
        see,
        Some(&ReviewLine::See {
            target: 1,
            places: vec!["src/lib.rs:2".to_string(), "old src/lib.rs:2".to_string()],
        })
    );
}

/// Two trees of the files `src/lib.rs` and `src/b.rs` (or the files of `new`).
fn files(old: &str, new: &[(&str, &str)]) -> (crate::files::Files, crate::files::Files) {
    let map = |list: &[(&str, &str)]| list.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect();
    (
        crate::files::Files::from_texts(map(&[("src/lib.rs", old)])),
        crate::files::Files::from_texts(map(new)),
    )
}

/// The view of an accepted file with the default folds.
fn view_of((old, new): &(crate::files::Files, crate::files::Files), text: &str) -> (String, crate::ReviewData) {
    let verdict = crate::mapping::Mapping { old, new, text }.check();
    assert!(verdict.accepted(), "{}", verdict.report());
    let lines = verdict.view_lines().unwrap_or_default();
    assert!(lines.complete(), "{}", lines.text());
    (
        verdict.review().unwrap_or_default(),
        verdict.review_data(ViewFold::default()).unwrap_or_default(),
    )
}

/// A new Rust file prints an outline of its items, then each of its lines, also the empty
/// ones; the count of new lines is the count of its lines.
#[test]
fn a_new_rust_file_prints_its_outline_and_each_line() {
    let b = "//! The b file.\n\n// A plain comment.\nuse std::fmt;\n\n/// The first item.\npub struct A;\n\nfn f() {}\n";
    let trees = files("mod b;\n", &[("src/lib.rs", "mod b;\n"), ("src/b.rs", b)]);
    let (view, data) = view_of(&trees, "add file \"src/b.rs\"\n");
    assert!(view.contains("add file \"src/b.rs\"  (new 9)"), "{view}");
    assert!(
        view.contains("outline:\n      use std::fmt  3-4\n      struct A  6-7  The first item.\n      fn f  9-9\n"),
        "{view}"
    );
    assert!(view.contains("+    2  \n") && view.contains("+    8  \n"), "{view}");
    let outline = &data.steps[0].statements[0].outline;
    assert_eq!(outline.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["std::fmt", "A", "f"]);
}

/// The name of an item in an outline is the node that names it: a visibility, an attribute on
/// the line of the item, and the input of a macro call are no part of the name.
#[test]
fn an_outline_name_is_the_node_that_names_the_item() {
    let b = "pub use a::b;\n#[cfg(test)] use c::{d, e};\nextern crate f as g;\nmake!(B, 2);\n";
    let trees = files("mod b;\n", &[("src/lib.rs", "mod b;\n"), ("src/b.rs", b)]);
    let (view, data) = view_of(&trees, "add file \"src/b.rs\"\n");
    let outline = &data.steps[0].statements[0].outline;
    let names: Vec<(&str, &str)> = outline.iter().map(|item| (item.kind.as_str(), item.name.as_str())).collect();
    assert_eq!(
        names,
        [("use", "a::b"), ("use", "c::{d, e}"), ("extern crate", "f"), ("macro", "make")],
        "{view}"
    );
}

/// Controls: a file that is not Rust has no outline; two new functions in an old file print
/// with the empty line between them and no outline.
#[test]
fn a_new_data_file_and_new_functions_have_no_outline() {
    let trees = files("fn a() {}\n", &[("src/lib.rs", "fn a() {}\n"), ("data.txt", "x\n\ny\n")]);
    let (view, _) = view_of(&trees, "add file \"data.txt\"\n");
    assert!(!view.contains("outline:"), "{view}");
    let trees = files("fn a() {}\n", &[("src/lib.rs", "fn a() {}\n\nfn b() {}\n\nfn c() {}\n")]);
    let (view, _) = view_of(&trees, "add fn b\nadd fn c\n");
    assert!(!view.contains("outline:") && view.contains("[1] add fn b  (new 1)"), "{view}");
}
