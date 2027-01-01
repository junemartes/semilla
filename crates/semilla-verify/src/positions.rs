//! The line diff of a step in its report, and the positions of the facts (design 55.2).

use semilla_core::Position;
use semilla_report::linediff::{ChangedFile, StepLines};

use crate::{StepInput, StepOutcome};

/// Writes the line diff of the step into the report, and gives its positions to each fact of a
/// changed file that Semilla does not parse: the changed lines of the file.
pub(crate) fn assign(input: &StepInput, outcome: &mut StepOutcome) {
    let lines = StepLines::of(input.before, input.after);
    if lines.files.is_empty() {
        return;
    }
    lines.report(input.step, &mut outcome.report.shown);
    outcome.report.shown.changed_lines = lines.changed_lines();
    for changed in lines.files.iter().filter(|changed| !parsed(input, changed)) {
        let positions = positions(changed);
        for fact in outcome.report.facts.iter_mut().filter(|fact| fact.file.as_ref() == Some(changed.file)) {
            fact.positions.clone_from(&positions);
        }
    }
}

/// True for a Rust file that Semilla parses on each side that has it.
fn parsed(input: &StepInput, changed: &ChangedFile) -> bool {
    [(changed.old, input.before), (changed.new, input.after)]
        .iter()
        .all(|(text, workspace)| text.is_none() || workspace.parsed_files.contains(changed.file))
}

/// The changed lines of a file, as lines of the line diff command (design 55.8).
fn positions(changed: &ChangedFile) -> Vec<Position> {
    let sides = changed.hunks.iter().flat_map(|hunk| [(false, hunk.new), (true, hunk.old)]);
    Position::normal(
        sides
            .filter(|(_, (_, count))| *count > 0)
            .map(|(old, (start, count))| Position {
                file: changed.file.clone(),
                old,
                start,
                end: start + count - 1,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
