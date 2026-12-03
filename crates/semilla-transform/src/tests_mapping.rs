//! The tests of the public interface: the answers, the result line, and the views as data.

use std::collections::BTreeMap;

use crate::{Files, Mapping};

/// An old file and a new file `src/lib.rs`.
pub(crate) struct Trees {
    old: Files,
    new: Files,
}

impl Trees {
    pub(crate) fn of(old: &str, new: &str) -> Trees {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Trees {
            old: files(old),
            new: files(new),
        }
    }

    pub(crate) fn mapping<'a>(&'a self, text: &'a str) -> Mapping<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
    }
}

const OLD: &str = "fn price(base: u32) -> u32 {\n    let tax = base / 10;\n    let fee = 2;\n    base + tax + fee\n}\n";
const NEW: &str = "fn price(base: u32) -> u32 {\n    let tax = base / 10;\n    let fee = 3;\n    base + tax + fee\n}\n";

#[test]
fn an_accepted_file_has_no_answer_and_has_the_views() {
    let trees = Trees::of(OLD, NEW);
    let mapping = trees.mapping("replace { let fee = 2; } => { let fee = 3; }");
    let verdict = mapping.check();
    assert!(verdict.accepted() && verdict.equal());
    assert_eq!(verdict.answers(), Vec::<String>::new());
    assert!(verdict.result_line().starts_with("result: EQUAL: 1 statements"));
    assert!(verdict.measure().is_some_and(|text| text.starts_with("measure: ")));
    assert!(verdict.review().is_some_and(|text| text.contains("let fee = 3;")));
    // The frame is the start of the view, with the contents and no code.
    let frame = verdict.frame().unwrap_or_default();
    assert!(frame.contains("\ncontents:\n") && !frame.contains("+    3  "));
    assert!(verdict.review().is_some_and(|text| text.starts_with(&frame)));
    assert!(verdict.pairs().is_some());
    // The result has the tokens of the new file; its layout can differ.
    assert!(mapping.result().get("src/lib.rs").is_some_and(|text| text.contains("let fee = 3;")));
}

#[test]
fn a_false_statement_and_a_file_that_differs_are_answers() {
    let trees = Trees::of(OLD, NEW);
    let verdict = trees.mapping("replace { let fee = 7; } => { let fee = 3; }").check();
    let answers = verdict.answers();
    assert!(!verdict.accepted() && !verdict.equal());
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert!(answers[0].starts_with("statement 1 ") && answers[0].contains(": FALSE: "));
    assert!(answers[1].starts_with("file \"src/lib.rs\" DIFFERS: "));
    assert!(verdict.result_line().starts_with("result: NOT EQUAL"));
    assert!(verdict.review().is_none() && verdict.frame().is_none() && verdict.measure().is_none());
}

#[test]
fn a_coarse_statement_is_one_answer_with_its_lines() {
    let trees = Trees::of(OLD, NEW);
    let verdict = trees.mapping("replace fn price").check();
    let answers = verdict.answers();
    assert!(!verdict.accepted() && verdict.equal());
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(answers[0].contains("\n    COARSE: it pairs"));
    assert!(verdict.result_line().starts_with("result: COARSE"));
}

#[test]
fn an_error_of_the_file_is_an_answer() {
    let trees = Trees::of(OLD, NEW);
    let verdict = trees.mapping("replace { let fee = 2; => { let fee = 3; }").check();
    assert!(verdict.answers().iter().any(|answer| answer.starts_with("ERROR intent line 1")));
}

#[test]
fn the_inventory_counts_the_units_that_differ() {
    let trees = Trees::of(OLD, NEW);
    assert!(trees.mapping("").inventory("old").count > 0);
    assert_eq!(trees.mapping("replace { let fee = 2; } => { let fee = 3; }").inventory("result").count, 0);
}

#[test]
fn the_pairs_are_data_with_the_statement_and_the_two_places() {
    let trees = Trees::of(OLD, NEW);
    let text = "step \"Raise the fee.\" {\n    replace { let fee = 2; } => { let fee = 3; }\n}\n";
    let verdict = trees.mapping(text).check();
    let pairs = verdict.pairs().unwrap_or_default();
    let changed: Vec<&crate::Pair> = pairs.iter().filter(|pair| pair.kind == crate::PairKind::Changed).collect();
    let stmt = changed
        .iter()
        .find(|pair| pair.old.first().is_some_and(|place| place.label.starts_with("stmt")));
    let Some(pair) = stmt else {
        panic!("no changed statement pair: {pairs:?}");
    };
    let statement = &pair.statements[0];
    assert_eq!((statement.number, statement.line, statement.kind.as_str()), (1, 2, "replace"));
    assert_eq!(statement.step, "Raise the fee.");
    assert_eq!(statement.text, "replace { let fee = 2; } => { let fee = 3; }");
    let (old, new) = (&pair.old[0], &pair.new[0]);
    assert_eq!((old.file.as_str(), old.lines, new.lines), ("src/lib.rs", (3, 3), (3, 3)));
    assert_eq!(&OLD[old.bytes.0..old.bytes.1], "let fee = 2;");
    assert_eq!(&NEW[new.bytes.0..new.bytes.1], "let fee = 3;");
    // The text of the command is printed from the list.
    assert!(
        verdict
            .pairs_text()
            .is_some_and(|text| text.contains("changed src/lib.rs:3 ") && text.contains(" by 1"))
    );
    // Negative: a file whose result differs from the new tree has no list.
    assert!(trees.mapping("replace { let fee = 7; } => { let fee = 3; }").check().pairs().is_none());
}
