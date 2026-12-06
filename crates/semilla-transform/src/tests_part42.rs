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

/// The comment lines that a `text` statement writes inside a pair that two other statements
/// change print under the `text` statement, with a sign; before, they printed as kept lines
/// and the property of the view lines failed.
#[test]
fn the_comment_lines_of_a_text_statement_print_under_it() {
    let old = "fn f(x: u8) -> u8 {\n    match x {\n        // The arm explains nothing.\n        1 | 2 => g(),\n        _ => 3,\n    }\n}\n";
    let new = "fn f(x: u8) -> u8 {\n    match x {\n        // The arm explains nothing. Each\n        // one waits.\n        1 | 2 | 4 => {\n            g()\n        }\n        _ => 3,\n    }\n}\n";
    let lib = Lib::of(old, new);
    let text = "text \"explains nothing.\" => \"explains nothing. Each\\n// one waits.\"\n";
    let intent = format!("{text}add {{ | 4 }} after {{ 1 | 2 }}\nwrap {{ g() }} => {{ {{ … }} }}\n");
    let (verdict, view) = lib.verdict(&intent, ViewFold::Removed);
    let data = verdict.review_data(ViewFold::Removed).unwrap_or_default();
    let first = &data.steps[0].statements[0];
    assert_ne!(first.counts, "no own lines", "{view}");
    assert!(view.contains("+    4  // one waits."), "{view}");
    // A control: the `text` statement alone prints its lines too.
    let lib = Lib::of(old, &new.replace("1 | 2 | 4 => {\n            g()\n        }", "1 | 2 => g(),"));
    let view = lib.view(text, ViewFold::Removed);
    assert!(view.contains("+    4  // one waits."), "{view}");
}

/// A `rename` and a `comment` statement on one item: each one prints its own changed line. The
/// line of the comment is no line of the rename.
#[test]
fn a_rename_and_a_comment_statement_each_print_their_line() {
    let old = "fn price() {}\n\n// It is 10 percent.\npub fn old_tax(x: u32) -> u32 {\n    x / 10\n}\n";
    let new = "fn price() {}\n\n// It is 20 percent.\npub fn new_tax(x: u32) -> u32 {\n    x / 10\n}\n";
    let lib = Lib::of(old, new);
    let intent = "rename fn old_tax => new_tax\ncomment \"It is 10 percent.\" => \"// It is 20 percent.\"\n";
    let (verdict, view) = lib.verdict(intent, ViewFold::Removed);
    let data = verdict.review_data(ViewFold::Removed).unwrap_or_default();
    let counts: Vec<&str> = data.steps[0].statements.iter().map(|stmt| stmt.counts.as_str()).collect();
    assert_eq!(counts, ["changed -1 +1", "changed -1 +1"], "{view}");
    assert!(
        view.contains("[1] rename fn old_tax => new_tax\n    src/lib.rs:3-6 fn old_tax -> src/lib.rs:3-6 fn new_tax\n    -    4  pub fn [-old_tax-]"),
        "{view}"
    );
}

/// Code that a different statement moves out of a changed pair into a new function of the same
/// file prints one time, at its new place; the pair says in one line where it goes. Before, the
/// pair printed each moved line as removed.
#[test]
fn code_that_moves_out_of_a_pair_prints_one_time() {
    let old = "struct L;\nimpl L {\n    fn view(&self) -> u8 {\n        let a = 1;\n        let b = a + 1;\n        b + 2\n    }\n}\n";
    let new = "struct L;\nimpl L {\n    pub(crate) fn view(&self) -> u8 {\n        self.verdict().1\n    }\n\n    fn verdict(&self) -> (u8, u8) {\n        let a = 1;\n        let b = a + 1;\n        (b, b + 2)\n    }\n}\n";
    let lib = Lib::of(old, new);
    let moved = "move { let a = … b + 2 } => { self.verdict().1 } to fn verdict in impl { L } after { fn view … } {\n        wrap { b + 2 } => { (b, …) }\n    }\n";
    let intent = format!("in impl {{ L }} {{\n    add {{ pub(crate) }} before {{ fn view … }}\n    {moved}}}\n");
    for fold in [ViewFold::Removed, ViewFold::Carried, ViewFold::Large] {
        let view = lib.view(&intent, fold);
        assert!(!view.contains("-    4  let a = 1;"), "{view}");
        assert!(
            view.contains("… 2 lines, moved to src/lib.rs:8-9 impl L > fn verdict under [2] …"),
            "{view}"
        );
    }
    // A control: with no other statement on the pair, the move prints the same new lines.
    let lib = Lib::of(old, &new.replace("pub(crate) fn view", "fn view"));
    let view = lib.view(&format!("in impl {{ L }} {{\n    {moved}}}\n"), ViewFold::Removed);
    assert!(view.contains("moved from src/lib.rs:4-5") && !view.contains("moved to"), "{view}");
}
