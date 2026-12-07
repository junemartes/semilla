//! The tests of part 42: the view of text files and of lines with more than one statement.

use crate::tests_view37::Lib;
use crate::viewdata::{LineSide, ReviewData, ReviewLine};
use crate::viewfold::ViewFold;

/// The count of the removed and of the added lines of code that the data prints.
fn signed(data: &ReviewData) -> (usize, usize) {
    let lines = data.steps.iter().flat_map(|step| &step.statements).flat_map(|stmt| &stmt.blocks);
    lines.flat_map(|block| &block.lines).fold((0, 0), |(old, new), line| match line {
        ReviewLine::Code { side: LineSide::Old, .. } => (old + 1, new),
        ReviewLine::Code { side: LineSide::New, .. } => (old, new + 1),
        _ => (old, new),
    })
}

/// A text of `count` numbered lines with a blank line after each one.
fn text_lines(count: usize, changed: Option<usize>) -> String {
    (0..count)
        .map(|k| {
            if Some(k) == changed {
                format!("changed line {k}\n\n")
            } else {
                format!("line {k}\n\n")
            }
        })
        .collect()
}

/// A changed text file whose two sides are above the align limit of one common run prints the
/// changed lines of the minimal line diff, not each line between the equal start and end.
#[test]
fn a_large_text_file_prints_its_minimal_line_diff() {
    let rust = "fn a() {}\n";
    for (count, changed) in [(1_500, 700), (40, 20)] {
        let (old, new) = (text_lines(count, None), text_lines(count, Some(changed)));
        let lib = Lib::trees(&[("src/lib.rs", rust), ("docs/a.md", &old)], &[("src/lib.rs", rust), ("docs/a.md", &new)]);
        let (verdict, _) = lib.verdict("file \"docs/a.md\" changed\n", ViewFold::Removed);
        assert_eq!(signed(&verdict.review_data(ViewFold::Removed).unwrap_or_default()), (1, 1), "{count}");
    }
}

/// Two changes far apart in a large text file with repeated lines print as two runs.
#[test]
fn two_changes_of_a_large_text_file_print_two_runs() {
    let old = text_lines(1_500, None);
    let new = old.replace("line 100\n", "line one hundred\n").replace("line 1400\n", "line x\n");
    let lib = Lib::trees(&[("docs/a.md", &old)], &[("docs/a.md", &new)]);
    let (verdict, _) = lib.verdict("file \"docs/a.md\" changed\n", ViewFold::Removed);
    assert_eq!(signed(&verdict.review_data(ViewFold::Removed).unwrap_or_default()), (2, 2));
}
