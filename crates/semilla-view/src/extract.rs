//! [R152-1] The stored review of a checked tree intent file: for each fold of the view, each
//! statement with the print of the library and the data of each line
//! (`Verdict::review_data`), and the quality notes of the file (`Verdict::notes`). The library
//! prints each line; this module copies the fields of its data and prints nothing.

use semilla_core::treereview::{FoldReview, Folds, OutlineItem, Review, ReviewNote, ReviewRow, RowKind, RowSide, StatementReview, Substep};
use semilla_transform::{LineSide, PlaceKind, ReviewData, ReviewLine, ReviewStatement, ReviewStep, ReviewSubstep, Verdict, ViewFold};

/// The message of a check whose result gives no review view.
const NO_VIEW: &str = "the review by statement is not stored: the check gives no review view";

/// The review of one accepted verdict.
pub struct StoredReview<'v, 'a> {
    pub verdict: &'v Verdict<'a>,
}

/// The print of the library of a part of the view: the lines of [`ReviewData::text`] after
/// its frame.
struct Body(Vec<String>);

impl StoredReview<'_, '_> {
    /// The index, the notes and the control changes shared by live and offline views.
    /// Index unchanged files only when an interactive report needs them.
    #[must_use]
    pub fn form(&self) -> semilla_core::treeform::TreeForm {
        let (notes, notes_line) = self.notes();
        semilla_core::treeform::TreeForm {
            project: self.verdict.project().unwrap_or_default(),
            control_flow: self.verdict.control_flow().unwrap_or_default(),
            notes,
            notes_line,
            ..semilla_core::treeform::TreeForm::default()
        }
    }

    /// # Errors
    /// The checked intent cannot be rendered or the selected step is absent.
    pub fn offline(&self, options: semilla_transform::ReviewOptions) -> Result<crate::OfflineReview, String> {
        let review = self.fold(options.fold)?;
        let mut form = self.form();
        self.verdict.index_project(&mut form.project);
        crate::OfflineReview::new(form, &review, options.flow, options.step)
    }

    /// [R152-1] The review of each fold of the view, or the message of a print of the library
    /// that does not cut into the prints of its statements.
    #[must_use]
    pub fn review(&self) -> Review {
        match self.folds() {
            Ok(folds) => Review::Folds(Box::new(folds)),
            Err(message) => Review::NotCut(message),
        }
    }

    fn folds(&self) -> Result<Folds, String> {
        Ok(Folds {
            removed: self.fold(ViewFold::Removed)?,
            carried: self.fold(ViewFold::Carried)?,
            large: self.fold(ViewFold::Large)?,
        })
    }

    /// The number of each statement of the view, in the order of the numbers.
    #[must_use]
    pub fn numbers(&self) -> Vec<usize> {
        let data = self.verdict.review_data(ViewFold::default()).unwrap_or_default();
        let numbers: std::collections::BTreeSet<usize> = data.steps.iter().flat_map(|step| &step.statements).map(|stmt| stmt.number).collect();
        numbers.into_iter().collect()
    }

    /// [R152-7] The quality notes of the file, each as the library prints it, and the head line
    /// of the notes (their count). The library gives the head line only in the block of
    /// [`Verdict::notes_text`]: the library must give a print of the head line alone.
    /// The warnings of the similarity print with their statements (the print of a statement of
    /// the library holds them); the head line counts them.
    fn notes(&self) -> (Vec<ReviewNote>, String) {
        let notes = self.verdict.notes().iter().map(|note| ReviewNote {
            statement: note.statement,
            text: note.to_string(),
        });
        let data = self.verdict.review_data(ViewFold::default()).unwrap_or_default();
        let open = data.warnings.iter().filter(|warning| warning.open()).count();
        let head = self.verdict.notes_text().lines().next().unwrap_or_default().to_string();
        let head = match (data.warnings.len(), head.is_empty()) {
            (0, _) => head,
            (count, true) => format!("warnings of the similarity: {open} open, {} confirmed", count - open),
            (count, false) => format!("{head}; warnings of the similarity: {open} open, {} confirmed", count - open),
        };
        (notes.collect(), head)
    }

    /// [R152-10] The view of `semilla step`: the lines of [`TreeForm::view_lines`] of the
    /// review of the verdict. With no note, the text of [`Verdict::review`].
    ///
    /// [`TreeForm::view_lines`]: semilla_core::treeform::TreeForm::view_lines
    #[must_use]
    pub fn step_view(&self) -> Option<String> {
        let (notes, notes_line) = self.notes();
        let form = semilla_core::treeform::TreeForm {
            frame: self.verdict.frame()?,
            review: self.review(),
            notes,
            notes_line,
            ..semilla_core::treeform::TreeForm::default()
        };
        Some(form.view_lines().iter().fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        }))
    }

    /// The review with the folds of `view`. The print of each statement is the run of lines of
    /// the text of the library (with its escapes) that the print of its data has: the text is
    /// the frame, then each step and each statement in their order.
    fn fold(&self, view: ViewFold) -> Result<FoldReview, String> {
        let data = self.verdict.review_data(view).ok_or(NO_VIEW)?;
        let text = self.verdict.review_with(view).ok_or(NO_VIEW)?;
        let (statements, after) = Cut::of(&data)?.apply(text.lines().skip(data.frame().lines().count()).collect())?;
        Ok(FoldReview {
            head: data.head,
            statements,
            after,
        })
    }

    fn substep(substep: &ReviewSubstep) -> Substep {
        Substep {
            number: substep.number,
            text: substep.text.clone(),
        }
    }

    /// The stored form of one statement with its print.
    fn statement(statement: &ReviewStatement, print: Vec<String>, step: Option<String>, intent_step: usize) -> StatementReview {
        let lines = StoredReview::rows(statement, &print);
        StatementReview {
            number: statement.number,
            intent_step,
            step,
            scopes: statement.scopes.iter().map(|scope| scope.trim().to_string()).collect(),
            substeps: statement.substeps.iter().map(StoredReview::substep).collect(),
            head: statement.head.clone(),
            head_folded: statement.head_folded,
            summary: statement.summary.clone(),
            counts: statement.counts.clone(),
            depth: statement.depth,
            // The library gives the indent of the lines under a statement only on each of its
            // blocks: the library must give it on the statement (`ReviewStatement::indent`).
            indent: 2 * statement.depth + format!("[{}] ", statement.number).len(),
            print,
            outline: statement
                .outline
                .iter()
                .map(|item| OutlineItem {
                    kind: item.kind.clone(),
                    name: item.name.clone(),
                    first: item.lines.0,
                    last: item.lines.1,
                    doc: item.doc.clone(),
                })
                .collect(),
            lines,
        }
    }

    /// Each line under a statement with its print. The print of a statement ends with one line
    /// for each place and each line of its blocks, in their order, each after the indent of its
    /// block: the print of a row is that line with no indent. The library gives no public print
    /// of one line of a block with its escapes: the library must give a print of one block.
    fn rows(statement: &ReviewStatement, print: &[String]) -> Vec<ReviewRow> {
        let rows: Vec<(usize, ReviewRow)> = statement
            .blocks
            .iter()
            .flat_map(|block| {
                let place = block.place.as_ref().map(|place| ReviewRow {
                    kind: RowKind::Place,
                    sites: place.sites.clone(),
                    text: place.text(),
                    side: match place.kind {
                        PlaceKind::Removed => Some(RowSide::Old),
                        PlaceKind::Added => Some(RowSide::New),
                        PlaceKind::Changed | PlaceKind::Moved | PlaceKind::Copied | PlaceKind::File => None,
                    },
                    ..ReviewRow::default()
                });
                place
                    .into_iter()
                    .chain(block.lines.iter().map(StoredReview::row))
                    .map(|row| (block.indent, row))
            })
            .collect();
        let mut out: Vec<ReviewRow> = rows
            .into_iter()
            .rev()
            .zip(print.iter().rev())
            .map(|((indent, row), line)| ReviewRow {
                print: line.get(indent..).unwrap_or(line).to_string(),
                ..row
            })
            .collect();
        out.reverse();
        out
    }

    /// The fields of one line of a block.
    fn row(line: &ReviewLine) -> ReviewRow {
        let note = |kind: RowKind, text: &str| ReviewRow {
            kind,
            text: text.to_string(),
            ..ReviewRow::default()
        };
        match line {
            ReviewLine::Code {
                side,
                file,
                line,
                text,
                marks,
                changed,
            } => ReviewRow {
                kind: RowKind::Code,
                text: text.clone(),
                side: Some(match side {
                    LineSide::Old => RowSide::Old,
                    LineSide::New => RowSide::New,
                    LineSide::Both => RowSide::Both,
                }),
                file: file.clone(),
                line: *line,
                marks: marks.clone(),
                changed: changed.clone(),
                ..ReviewRow::default()
            },
            ReviewLine::Gap => note(RowKind::Gap, "…"),
            ReviewLine::Note(text) => note(RowKind::Note, text),
            ReviewLine::Fold { text, .. } => note(RowKind::Fold, text),
            ReviewLine::Same { text, .. } => note(RowKind::Same, text),
            ReviewLine::Flag(text) => note(RowKind::Flag, text),
            ReviewLine::See { target, places } => ReviewRow {
                target: Some(*target),
                ..note(RowKind::See, &places.join(", "))
            },
        }
    }
}

/// One part of the print of the library after its frame: the head of a step (its sentence),
/// or one statement.
enum Part<'d> {
    Step(Option<&'d str>),
    Statement(&'d ReviewStatement),
}

/// The parts of the print of the library after its frame, in the order of the print, each with
/// the count of the lines of its own print.
struct Cut<'d> {
    parts: Vec<(Part<'d>, usize)>,
}

impl<'d> Cut<'d> {
    /// The parts of the print of `data`. An error when the prints of the parts, each alone, do
    /// not join into the print of `data` after its frame.
    fn of(data: &'d ReviewData) -> Result<Cut<'d>, String> {
        let parts: Vec<(Part<'d>, Body)> = data
            .steps
            .iter()
            .flat_map(|step| {
                let head = Body::of(ReviewStep {
                    text: step.text.clone(),
                    ..ReviewStep::default()
                });
                let statements = step.statements.iter().map(|statement| {
                    let own = Body::of(ReviewStep {
                        statements: vec![statement.clone()],
                        ..ReviewStep::default()
                    });
                    (Part::Statement(statement), own)
                });
                std::iter::once((Part::Step(step.text.as_deref()), head)).chain(statements)
            })
            .collect();
        let text = data.text();
        let print: Vec<&str> = text[data.frame().len()..].lines().collect();
        let joined: Vec<&str> = parts.iter().flat_map(|(_, body)| &body.0).map(String::as_str).collect();
        if joined != print {
            return Err(Cut::error(print.len(), joined.len()));
        }
        Ok(Cut {
            parts: parts.into_iter().map(|(part, body)| (part, body.0.len())).collect(),
        })
    }

    /// Cuts `lines`, the lines of the text of the library after its frame, into the print of
    /// each statement and the lines after the last statement. An error when the count of the
    /// lines is not the count of the lines of the parts.
    fn apply(self, lines: Vec<&str>) -> Result<(Vec<StatementReview>, Vec<String>), String> {
        let count: usize = self.parts.iter().map(|(_, count)| count).sum();
        if lines.len() != count {
            return Err(Cut::error(lines.len(), count));
        }
        let mut printed = Printed {
            lines: lines.into_iter(),
            before: Vec::new(),
            intent_step: 0,
            step: None,
        };
        let statements = self.parts.iter().filter_map(|(part, count)| printed.part(part, *count)).collect();
        Ok((statements, printed.before))
    }

    /// The message of a print that does not cut into its parts.
    fn error(print: usize, parts: usize) -> String {
        format!(
            "the review by statement is not stored: the print of the library has {print} lines after its frame, and the prints of its steps and statements do not give these lines ({parts} lines)"
        )
    }
}

/// The lines of the text of the library after its frame that no part has taken yet, the lines
/// of the steps before the next statement, and the sentence of the last step whose first
/// statement has not come yet.
struct Printed<'t> {
    lines: std::vec::IntoIter<&'t str>,
    before: Vec<String>,
    intent_step: usize,
    step: Option<String>,
}

impl Printed<'_> {
    /// The next `count` lines of the text as the print of `part`. The lines of the head of a
    /// step print before the next statement: a step with no statement gives its lines to the
    /// statement after it.
    fn part(&mut self, part: &Part<'_>, count: usize) -> Option<StatementReview> {
        let lines = self.lines.by_ref().take(count).map(str::to_string);
        match part {
            Part::Step(text) => {
                // There is one part per review step, including an untitled group.
                self.intent_step += 1;
                self.before.extend(lines);
                if let Some(text) = text {
                    self.step = Some((*text).to_string());
                }
                None
            }
            Part::Statement(statement) => {
                let print = std::mem::take(&mut self.before).into_iter().chain(lines).collect();
                Some(StoredReview::statement(statement, print, self.step.take(), self.intent_step))
            }
        }
    }
}

impl Body {
    /// The print of the library of one step with no head and no contents, after its frame.
    fn of(step: ReviewStep) -> Body {
        let data = ReviewData {
            head: Vec::new(),
            steps: vec![step],
            warnings: Vec::new(),
        };
        let (text, frame) = (data.text(), data.frame());
        Body(text[frame.len()..].lines().map(str::to_string).collect())
    }
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;
