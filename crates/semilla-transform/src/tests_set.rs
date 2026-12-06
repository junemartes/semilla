//! The tests of the runner of a set and of the compare of two result files.

use std::path::{Path, PathBuf};

use crate::set::{SetList, SetOptions, Split};
use crate::setcompare::SetCompare;

/// A list in a temporary folder: one `open` row and one `validation` row on the same two trees.
/// The folder goes away with the value.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("semilla-set-test-{}-{name}", std::process::id()));
        let files = [
            ("trees/one/old/src/lib.rs", "fn f() {\n    b(1);\n}\n"),
            ("trees/one/new/src/lib.rs", "fn f() {\n    b(2);\n}\n"),
            (
                "intent/one.intent",
                "step \"Change the argument.\" {\n    file \"src/lib.rs\" {\n        replace { b(1) } => { b(2) }\n    }\n}\n",
            ),
            (
                "list.tsv",
                "# id\tsource\tintent\tsplit\nsecret-name\ttrees trees/one\tintent/one.intent\topen\nother-secret\ttrees trees/one\tintent/one.intent\tvalidation\n",
            ),
        ];
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap_or(&root)).unwrap_or_else(|error| panic!("{error}"));
            std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
        }
        Fixture { root }
    }

    fn options(split: Option<Split>) -> SetOptions {
        SetOptions {
            git_dir: PathBuf::from("/no/git/folder"),
            required: false,
            only: None,
            split,
            view: true,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Each row gets one result line; the line of a `validation` row has the row number and no id.
#[test]
fn the_runner_gives_one_line_for_each_row_and_masks_the_validation_row() {
    let fixture = Fixture::new("mask");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(None), |_| {});
    let lines: Vec<&str> = results.iter().map(|result| result.line.as_str()).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("secret-name EQUAL statements=1 false=0 coarse=0 mixed=0 named=yes origins=yes"),
        "{lines:?}"
    );
    assert!(lines[1].starts_with("row-2 EQUAL statements=1 "), "{lines:?}");
    assert!(!lines[1].contains("secret") && !lines[1].contains("lib.rs"), "{lines:?}");
    assert!(results.iter().all(|result| result.passed));
}

/// A `validation` row that fails gives no reason; an `open` row that fails names its id.
#[test]
fn the_reason_of_a_failure_prints_only_for_an_open_row() {
    let fixture = Fixture::new("reason");
    std::fs::write(
        fixture.root.join("intent/one.intent"),
        "file \"src/lib.rs\" {\n    replace { b(1) } => { b(3) }\n}\n",
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(None), |_| {});
    assert!(results.iter().all(|result| !result.passed));
    assert!(
        results[0].reason.starts_with("secret-name: the check does not accept"),
        "{}",
        results[0].reason
    );
    assert!(
        results[1].reason.is_empty() && results[1].line.starts_with("row-2 NOT-EQUAL "),
        "{:?}",
        results[1]
    );
}

/// The options select the rows of one split.
#[test]
fn the_split_option_selects_its_rows() {
    let fixture = Fixture::new("split");
    let list = SetList::read(&fixture.root.join("list.tsv")).unwrap_or_else(|error| panic!("{error}"));
    let results = list.run(&Fixture::options(Some(Split::Validation)), |_| {});
    assert_eq!(results.len(), 1);
    assert!(results[0].line.starts_with("row-2 "));
}

/// A row with a missing field or an unknown source is an error of the list.
#[test]
fn a_row_with_a_wrong_field_is_an_error_of_the_list() {
    let fixture = Fixture::new("wrong");
    let path = fixture.root.join("list.tsv");
    std::fs::write(&path, "one\tfolder x\tone.intent\topen\n").unwrap_or_else(|error| panic!("{error}"));
    let error = SetList::read(&path).err().unwrap_or_default();
    assert!(error.contains("row 1: the source is `history COMMIT` or `trees DIR`"), "{error}");
    std::fs::write(&path, "one\ttrees x\tone.intent\n").unwrap_or_else(|error| panic!("{error}"));
    assert!(SetList::read(&path).is_err());
    assert!(SetList::read(Path::new("/no/list.tsv")).is_err());
}

/// The compare names a row that loses its accept, a property that gets worse, and a slower row.
#[test]
fn the_compare_names_each_change_that_is_worse() {
    let base = "row-1 EQUAL statements=2 false=0 coarse=0 mixed=0 named=yes nodes=yes view=a seconds=1.00\nrow-2 EQUAL statements=1 false=0 coarse=0 mixed=0 named=yes nodes=yes view=b seconds=1.00\n";
    let new = "row-1 NOT-EQUAL statements=2 false=1 coarse=0 mixed=0 named=no nodes=no view=- seconds=1.00\nrow-2 EQUAL statements=1 false=0 coarse=0 mixed=0 named=yes nodes=no view=b seconds=4.00\n";
    let compared = SetCompare { base, new }.compare();
    assert!(!compared.same_or_better);
    let text = &compared.text;
    assert!(
        text.contains("row-1: accepted by the base and not by the new binary: EQUAL -> NOT-EQUAL"),
        "{text}"
    );
    assert!(text.contains("row-2: worse: nodes yes -> no"), "{text}");
    assert!(text.contains("row-2: slower: 1.0 s -> 4.0 s"), "{text}");
    assert!(
        text.contains("rows 2; accepted by the base and not by the new binary: 1; the reverse: 0; rows with a worse property: 2;"),
        "{text}"
    );
    assert!(SetCompare { base, new: base }.compare().same_or_better);
    let off = base.replace("view=a", "view=off");
    let compared = SetCompare { base, new: &off }.compare();
    assert!(compared.text.contains("rows with another review text: 0;"), "{}", compared.text);
}
