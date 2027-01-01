//! The test of the count of the changed lines of a step.

use semilla_report::linediff::StepLines;

use crate::{NoOracle, StepInput, verify_step};

const OLD: &str = "pub fn first() -> u32 {\n    1\n}\n\npub fn second() -> u32 {\n    2\n}\n\npub fn third() -> u32 {\n    3\n}\n";

/// The count of the changed lines that the check of a step writes into its report, and the
/// count of the lines of the hunks of the line diff of the step.
fn counts(old: &str, new: &str) -> (usize, usize) {
    let ((_old_dir, before), (_new_dir, after)) = (crate::tests::load(old), crate::tests::load(new));
    let step = crate::tests::step(Vec::new());
    let input = StepInput {
        step: &step,
        before: &before,
        after: &after,
    };
    let outcome = verify_step(&input, &NoOracle, &NoOracle);
    (outcome.report.shown.changed_lines, StepLines::of(&before, &after).changed_lines())
}

#[test]
fn the_count_of_the_changed_lines_of_a_step_is_the_count_of_the_lines_of_its_hunks() {
    // One changed line: one old line and one new line.
    assert_eq!(counts(OLD, &OLD.replace("    1\n", "    10\n")), (2, 2));
    // A change of a line ending only: the two lines are changed lines of the command.
    assert_eq!(counts(OLD, &OLD.replace("    2\n", "    2\r\n")), (2, 2));
    // A changed line and a change of a line ending in one hunk.
    assert_eq!(counts(OLD, &OLD.replace("    1\n}\n", "    10\n}\r\n")), (4, 4));
    // A moved block: the first function, with its empty line, goes to the end of the file.
    let (first, rest) = OLD.split_at(OLD.find("pub fn second").unwrap());
    let moved = format!("{rest}\n{}\n", first.trim_end());
    assert_eq!(counts(OLD, &moved), (8, 8));
    // Negative: equal texts have no changed line.
    assert_eq!(counts(OLD, OLD), (0, 0));
}
