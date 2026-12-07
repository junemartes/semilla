//! The tests of the marks of the changed tokens, of the parts of one string or comment that
//! more than one statement changes, and of the lines that print one time.

use crate::tests_part49b::under;
use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

const OLD_ADD: &str = "fn a() {\n    start();\n}\n";

const NEW_ADD: &str = "fn a() {\n    start();\n    let alpha_value = compute_alpha(1);\n    let beta_value = compute_beta(2);\n    let gamma_value = compute_gamma(3);\n}\n";

const INTENT_ADD: &str = "add {\n    let alpha_value = compute_alpha(1);\n    let beta_value = compute_beta(2);\n    let gamma_value = compute_gamma(3);\n} after { start(); }\n";

/// The head of a statement whose text prints again as the code below it folds to one line,
/// and the property of the view places checks that no head prints again.
#[test]
fn a_head_that_the_code_below_prints_again_folds_to_one_line() {
    let lib = Lib::of(OLD_ADD, NEW_ADD);
    let (verdict, view) = lib.verdict(INTENT_ADD, ViewFold::default());
    let places = verdict.view_diff().unwrap_or_default();
    assert!(places.complete(), "{}\n{view}", places.text());
    let first = under(&view, 1);
    assert_eq!(first.matches("let gamma_value").count(), 1, "{first}\n---\n{view}");
    assert!(first.contains("more lines of the statement, as the code below shows"), "{first}");
    let data = verdict.review_data(ViewFold::default()).unwrap_or_default();
    let stmt = &data.steps[0].statements[0];
    assert_eq!((stmt.head.len(), stmt.head_folded, stmt.head_again()), (1, 4, 0), "{view}");
}

/// A `text` statement in a string literal over many lines shows the line that it changes and a
/// few kept lines around it, not the first line of the literal.
#[test]
fn a_text_statement_in_a_long_string_shows_only_the_lines_near_its_change() {
    let words = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    ];
    let old = format!("const S: &str = \"\n{}\n\";\n", words.join("\n"));
    let lib = Lib::of(&old, &old.replace("echo", "ECHO"));
    let view = lib.view("text \"echo\" => \"ECHO\"\n", ViewFold::default());
    let first = under(&view, 1);
    assert!(first.contains("+    6  ECHO") && first.contains("-    6  echo"), "{first}");
    assert!(!first.contains("const S: &str"), "{first}");
    assert!(!first.contains("alpha") && !first.contains("juliet"), "{first}");
}

/// A fold of a large new function never hides the moved lines that change on the way: the
/// `move` with an inner `replace` shows the changed line.
#[test]
fn a_fold_never_hides_moved_code_with_an_inner_edit() {
    let lib = Lib::of(crate::tests_part49b::OLD_EXTRACT, crate::tests_part49b::NEW_EXTRACT);
    let view = lib.view(crate::tests_part49b::INTENT_EXTRACT, ViewFold::Large);
    assert!(view.contains(".cloned()"), "{view}");
    assert!(under(&view, 5).contains(".cloned()"), "{view}");
}
