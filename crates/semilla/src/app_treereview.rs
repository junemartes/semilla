//! [R152-1] The stored review of a checked tree intent file: for each fold of the view, each
//! statement with the print of the library and the data of each line
//! (`Verdict::review_data`), and the quality notes of the file (`Verdict::notes`). The library
//! prints each line; this module copies the fields of its data and prints nothing.

use semilla_core::treereview::{FoldReview, OutlineItem, ReviewFold, ReviewNote, ReviewRow, RowKind, RowSide, StatementReview};
use semilla_transform::{LineSide, PlaceKind, ReviewData, ReviewLine, ReviewStatement, ReviewStep, Verdict, ViewFold};

/// The folds of the view, each with its stored name.
const FOLDS: [(ReviewFold, ViewFold); 3] = [
    (ReviewFold::Removed, ViewFold::Removed),
    (ReviewFold::Carried, ViewFold::Carried),
    (ReviewFold::Large, ViewFold::Large),
];

/// The review of one accepted verdict.
pub(crate) struct StoredReview<'v, 'a> {
    pub(crate) verdict: &'v Verdict<'a>,
}

/// The print of the library of a part of the view: the lines of [`ReviewData::text`] after
/// its frame.
struct Body(Vec<String>);

impl StoredReview<'_, '_> {
    /// The review of each fold of the view.
    pub(crate) fn folds(&self) -> Vec<FoldReview> {
        FOLDS.iter().filter_map(|(fold, view)| self.fold(*fold, *view)).collect()
    }

    /// The number of each statement of the view, in the order of the numbers.
    pub(crate) fn numbers(&self) -> Vec<usize> {
        let data = self.verdict.review_data(ViewFold::default()).unwrap_or_default();
        let numbers: std::collections::BTreeSet<usize> = data.steps.iter().flat_map(|step| &step.statements).map(|stmt| stmt.number).collect();
        numbers.into_iter().collect()
    }

    /// [R152-7] The quality notes of the file, each as the library prints it, and the head line
    /// of the notes (their count).
    pub(crate) fn notes(&self) -> (Vec<ReviewNote>, String) {
        let notes = self
            .verdict
            .notes()
            .iter()
            .map(|note| ReviewNote {
                statement: note.statement,
                text: note.to_string(),
            })
            .collect();
        (notes, self.verdict.notes_text().lines().next().unwrap_or_default().to_string())
    }

    /// [R152-10] The view of `semilla step`: the head line of the notes and each note on a step,
    /// the frame, then the print of each statement and its notes. With no note, the text of
    /// [`Verdict::review`].
    pub(crate) fn step_view(&self) -> Option<String> {
        let (notes, notes_line) = self.notes();
        let form = semilla_core::treeform::TreeForm {
            frame: self.verdict.frame()?,
            review: vec![self.fold(ReviewFold::Removed, ViewFold::Removed)?],
            notes,
            notes_line,
            ..semilla_core::treeform::TreeForm::default()
        };
        let statements = form.statements_view().iter().flat_map(|statement| {
            let notes = form
                .notes_of(Some(statement.number))
                .map(|note| format!("{}{note}", " ".repeat(statement.indent)));
            statement.print.iter().cloned().chain(notes)
        });
        let after = form.view_after().iter().cloned();
        let lines: Vec<String> = form.head_lines().into_iter().chain(statements).chain(after).collect();
        Some(lines.iter().fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        }))
    }

    /// The review with the folds of `view`. The print of each statement is the run of lines of
    /// the text of the library (with its escapes) that the print of its data has: the text is
    /// the frame, then each step and each statement in their order.
    fn fold(&self, fold: ReviewFold, view: ViewFold) -> Option<FoldReview> {
        let (data, text) = (self.verdict.review_data(view)?, self.verdict.review_with(view)?);
        let mut printed = Printed {
            lines: text.lines().skip(data.frame().lines().count()),
            before: Vec::new(),
            step: None,
        };
        let statements = data.steps.iter().flat_map(|step| printed.step(step)).collect();
        Some(FoldReview {
            fold,
            head: data.head,
            statements,
            after: printed.before.into_iter().chain(printed.lines.map(str::to_string)).collect(),
        })
    }

    /// The stored form of one statement with its print.
    fn statement(statement: &ReviewStatement, print: Vec<String>, step: Option<String>) -> StatementReview {
        let lines = StoredReview::rows(statement, &print);
        StatementReview {
            number: statement.number,
            step,
            scopes: statement.scopes.iter().map(|scope| scope.trim().to_string()).collect(),
            head: statement.head.clone(),
            summary: statement.summary.clone(),
            counts: statement.counts.clone(),
            depth: statement.depth,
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
    /// block: the print of a row is that line with no indent.
    fn rows(statement: &ReviewStatement, print: &[String]) -> Vec<ReviewRow> {
        let rows: Vec<(usize, ReviewRow)> = statement
            .blocks
            .iter()
            .flat_map(|block| {
                let place = block.place.as_ref().map(|place| ReviewRow {
                    kind: RowKind::Place,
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

/// The lines of the text of the library after its frame that no statement has taken yet, the
/// lines of the steps before the next statement, and the sentence of the last step whose first
/// statement has not come yet.
struct Printed<I> {
    lines: I,
    before: Vec<String>,
    step: Option<String>,
}

impl<'t, I: Iterator<Item = &'t str>> Printed<I> {
    /// The statements of one step. The lines of the sentence of the step print before the next
    /// statement: a step with no statement gives its lines to the statement after it.
    fn step(&mut self, step: &ReviewStep) -> Vec<StatementReview> {
        let head = Body::of(ReviewStep {
            text: step.text.clone(),
            ..ReviewStep::default()
        });
        let lines: Vec<String> = self.lines.by_ref().take(head.len()).map(str::to_string).collect();
        self.before.extend(lines);
        if step.text.is_some() {
            self.step.clone_from(&step.text);
        }
        step.statements.iter().map(|statement| self.statement(statement)).collect()
    }

    /// One statement with its print: the lines before it and the lines of the print of its data.
    fn statement(&mut self, statement: &ReviewStatement) -> StatementReview {
        let own = Body::of(ReviewStep {
            statements: vec![statement.clone()],
            ..ReviewStep::default()
        });
        let print = std::mem::take(&mut self.before)
            .into_iter()
            .chain(self.lines.by_ref().take(own.len()).map(str::to_string))
            .collect();
        StoredReview::statement(statement, print, self.step.take())
    }
}

impl Body {
    /// The print of the library of one step with no head and no contents, after its frame.
    fn of(step: ReviewStep) -> Body {
        let data = ReviewData {
            head: Vec::new(),
            steps: vec![step],
        };
        let (text, frame) = (data.text(), data.frame());
        Body(text[frame.len()..].lines().map(str::to_string).collect())
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The trees of a step whose code lines start with `[3]` and with `+ `.
    fn files(text: &str) -> semilla_transform::Files {
        semilla_transform::Files::from_texts([("src/lib.rs".to_string(), text.to_string())].into())
    }

    #[test]
    fn each_statement_has_the_print_of_the_library_and_each_line_its_data() {
        let old = files("pub fn f() -> [u8; 1] {\n    [2]\n}\n");
        let new = files("pub fn f() -> [u8; 1] {\n    [3]\n}\n\npub fn g() -> i32 {\n    1\n    + 2\n}\n");
        let text = "step \"Raise f, add g.\" {\n    file \"src/lib.rs\" {\n        rewrite { [2] } => { [3] }\n        add fn g after { pub fn f … }\n    }\n}\n";
        let verdict = semilla_transform::Mapping { old: &old, new: &new, text }.check();
        assert!(verdict.accepted(), "{}", verdict.result_line());
        let review = StoredReview { verdict: &verdict };
        let folds = review.folds();
        assert_eq!(
            folds.iter().map(|fold| fold.fold).collect::<Vec<_>>(),
            [ReviewFold::Removed, ReviewFold::Carried, ReviewFold::Large]
        );
        // [R152-1] The prints of the statements are the lines of the view after its frame.
        let view = verdict.review().unwrap_or_default();
        let frame = verdict.frame().unwrap_or_default();
        let printed: Vec<&str> = folds[0]
            .statements
            .iter()
            .flat_map(|statement| &statement.print)
            .map(String::as_str)
            .collect();
        assert_eq!(printed, view.lines().skip(frame.lines().count()).collect::<Vec<_>>(), "{view}");
        assert_eq!(review.numbers(), [1, 2]);
        // [R152-10] With no note, the view of the step is the view of the library.
        assert_eq!(verdict.notes(), &[]);
        assert_eq!(review.step_view(), verdict.review());
        assert_eq!(folds[0].statements[0].step.as_deref(), Some("Raise f, add g."));
        assert_eq!(folds[0].statements[1].step, None);
        // [R152-5] Each field of a line comes from the data: a line whose text starts with `[3]`
        // or with `+ ` keeps its text, and its marks are the statements of the data.
        let code: Vec<(&str, usize, &[usize], Option<RowSide>)> = folds[0]
            .statements
            .iter()
            .flat_map(|statement| &statement.lines)
            .filter(|row| row.kind == RowKind::Code)
            .map(|row| (row.text.as_str(), row.line, row.marks.as_slice(), row.side))
            .collect();
        assert!(code.contains(&("    [3]", 2, &[1][..], Some(RowSide::New))), "{code:?}");
        assert!(code.contains(&("    [2]", 2, &[1][..], Some(RowSide::Old))), "{code:?}");
        assert!(code.contains(&("    + 2", 7, &[2][..], Some(RowSide::New))), "{code:?}");
        // Each row has the print of its line in its block: the place line first.
        let rows = &folds[0].statements[0].lines;
        assert_eq!(rows[0].kind, RowKind::Place);
        assert!(
            rows.iter()
                .all(|row| folds[0].statements[0].print.iter().any(|line| line.ends_with(&row.print))),
            "{rows:?}"
        );
    }
}
