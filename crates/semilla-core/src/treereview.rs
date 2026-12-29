//! [R152-1] The review of each statement of a step with a tree intent file, as the stored form
//! of the step holds it: for each fold of the review view, each statement with the print of the
//! library and the data of each of its lines (`semilla_transform::ReviewData`). Each reader
//! prints the stored print and reads each field of a line from the data, never from a text.

use serde::{Deserialize, Serialize};

/// The folds of the review view. The stored form has the review of each of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewFold {
    /// The default: removed code above a limit and old code that a statement carries with no
    /// change fold.
    #[default]
    Removed,
    /// `review --full`: only old code that a statement carries with no change folds.
    Carried,
    /// `review --folded`: the short form, also new code above a limit folds.
    Large,
}

/// The review of a step with one fold of the view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldReview {
    /// The lines of the head of the view: the counts of files, statements, and lines, and the
    /// flags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub head: Vec<String>,
    /// The statements in the order of the view.
    pub statements: Vec<StatementReview>,
    /// The lines of the print after the last statement: the sentences of the steps with no
    /// statement after it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

/// The review of a step with each fold of the view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folds {
    pub removed: FoldReview,
    pub carried: FoldReview,
    pub large: FoldReview,
}

impl Folds {
    /// The review with the fold `fold`.
    #[must_use]
    pub fn get(&self, fold: ReviewFold) -> &FoldReview {
        match fold {
            ReviewFold::Removed => &self.removed,
            ReviewFold::Carried => &self.carried,
            ReviewFold::Large => &self.large,
        }
    }
}

/// [R152-1] The stored review of a step with a tree intent file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// A step that an older version stored: it has no review of its statements.
    #[default]
    Missing,
    /// The review of each fold of the view.
    Folds(Box<Folds>),
    /// The print of the library does not cut into the prints of its statements: the message.
    NotCut(String),
}

/// [R152-3] The line of a stored step with no review of its statements.
pub const MISSING: &str = "the stored step has no review of its statements (an older version stored it): check the step again";

impl Review {
    /// True for a step that an older version stored.
    #[must_use]
    pub fn is_missing(&self) -> bool {
        matches!(self, Review::Missing)
    }
}

/// One statement of the review view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementReview {
    pub number: usize,
    /// Position in the review of the intent file. Zero for older stored reviews.
    #[serde(default, skip_serializing_if = "crate::report::is_zero")]
    pub intent_step: usize,
    /// The sentence of the step, on the first statement of a step with a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// The header lines of the `file` and `in` scopes before the statement, with no indent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// The substeps around the statement, from the outer one to the inner one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub substeps: Vec<Substep>,
    /// The text of the statement as the intent file has it, line by line; a folded head has
    /// the statement on one line.
    pub head: Vec<String>,
    /// The count of the lines of the text of the statement that a folded head leaves out
    /// because the code below it prints them: 0 for a head in full.
    #[serde(default, skip_serializing_if = "crate::report::is_zero")]
    pub head_folded: usize,
    /// The text of the statement on one line, as the contents print it.
    pub summary: String,
    /// The counts of the own lines of the statement, as the contents print them.
    pub counts: String,
    /// The count of the scopes around the statement, two for each statement that holds it.
    pub depth: usize,
    /// The count of spaces before the lines under the head of the statement in the print.
    pub indent: usize,
    /// The print of the library: the lines of the step before its first statement, the scopes,
    /// the head, the outline, and the blocks, each line with its indent.
    pub print: Vec<String>,
    /// The outline of the new Rust file that the statement adds; empty for a different
    /// statement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<OutlineItem>,
    /// Each line under the statement: the place line of each block and each line of the block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<ReviewRow>,
}

/// A step in a step of the intent file. It says what one part of the outer step does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substep {
    /// The place in the outer step, from 1.
    pub number: usize,
    pub text: String,
}

/// One item at the top of a new Rust file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineItem {
    /// The kind word of the item (`fn`, `struct`, `use`, …).
    pub kind: String,
    pub name: String,
    pub first: usize,
    pub last: usize,
    /// The first line of the doc text of the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// The kind of a line under a statement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowKind {
    /// A line of code.
    #[default]
    Code,
    /// The place line of a block.
    Place,
    /// `…`: kept lines that the view leaves out.
    Gap,
    /// A note in place of lines that the view does not count.
    Note,
    /// A fold: a note in place of lines that the view counts.
    Fold,
    /// A note in place of changed lines equal to those of an earlier place of the statement.
    Same,
    /// The lines of the statement print under a different statement.
    See,
    /// A flag of the statement.
    Flag,
}

/// The side of a line of code or of a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowSide {
    /// The old tree: a removed line, a place of removed code.
    Old,
    /// The new tree: an added line, a place of new code.
    New,
    /// A kept line: the file and the number are those of the new tree.
    Both,
}

/// One line under a statement, with the fields of the data of the library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRow {
    pub kind: RowKind,
    /// The old range and the new range of a place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<crate::treejudge::Lines>,
    /// The line as the library prints it in its block, with no indent of the block.
    pub print: String,
    /// The text: for a line of code, the line as the file has it; for a note, a fold, a flag, or
    /// a place, its text; for a `see` line, its places.
    pub text: String,
    /// The side of a line of code, or of a place of added or removed code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<RowSide>,
    /// The file of a line of code on its side.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    /// The number of a line of code on its side, from 1; 0 for a different line.
    #[serde(default)]
    pub line: usize,
    /// The statements that change a line of code, in the order of the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<usize>,
    /// The byte ranges of the text of a line of code that the statement of the block removes
    /// or makes, when the line also holds a token that the statement does not change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<(usize, usize)>,
    /// The statement under which the lines of a `see` line print.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<usize>,
}

/// [R152-7] A quality note of the intent file, as the library prints it. A note never changes a
/// result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewNote {
    /// The statement of the note; `None` for a note on a step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statement: Option<usize>,
    pub text: String,
}

impl StatementReview {
    /// True for a statement that adds a new Rust file: the statement has an outline.
    #[must_use]
    pub fn new_file(&self) -> bool {
        !self.outline.is_empty()
    }

    /// The first line of the text of the statement.
    #[must_use]
    pub fn title(&self) -> &str {
        self.head.first().map_or("", String::as_str)
    }
}

impl StatementReview {
    /// The lines that the reports print before the heading of the statement: the sentence of
    /// its step and the header line of each of its scopes.
    #[must_use]
    pub fn before_lines(&self) -> Vec<String> {
        self.step_line().into_iter().chain(self.scopes.iter().cloned()).collect()
    }

    /// The line of the sentence of the step, on the first statement of a step with a sentence.
    #[must_use]
    pub fn step_line(&self) -> Option<String> {
        self.step.as_ref().map(|step| format!("step {}", crate::text::quoted(step)))
    }
}

impl crate::treeform::TreeForm {
    /// The stored review of the fold that the readers print; `None` with no stored review.
    fn fold_review(&self) -> Option<&FoldReview> {
        match &self.review {
            Review::Folds(folds) => Some(folds.get(self.fold)),
            Review::Missing | Review::NotCut(_) => None,
        }
    }

    /// The statements of the review that the readers print.
    #[must_use]
    pub fn statements_view(&self) -> &[StatementReview] {
        self.fold_review().map_or(&[], |review| review.statements.as_slice())
    }

    /// The lines of the print after the last statement.
    #[must_use]
    pub fn view_after(&self) -> &[String] {
        self.fold_review().map_or(&[], |review| review.after.as_slice())
    }

    /// The lines of the head of the view.
    #[must_use]
    pub fn view_head(&self) -> &[String] {
        self.fold_review().map_or(&[], |review| review.head.as_slice())
    }

    /// [R152-3] The line in place of the statements of a step with no stored review: [`MISSING`],
    /// or the message of a print that does not cut into its statements.
    #[must_use]
    pub fn review_message(&self) -> Option<&str> {
        match &self.review {
            Review::Missing => Some(MISSING),
            Review::NotCut(message) => Some(message),
            Review::Folds(_) => None,
        }
    }

    /// [R152-3] Selects the fold of the review that each reader prints.
    pub fn show_fold(&mut self, fold: ReviewFold) {
        self.fold = fold;
    }

    /// [R152-7] The notes of the statement `number`, or with `None` the notes on a step.
    pub fn notes_of(&self, number: Option<usize>) -> impl Iterator<Item = &str> {
        self.notes
            .iter()
            .filter(move |note| note.statement == number)
            .map(|note| note.text.as_str())
    }

    /// [R152-7] The head line of the notes: their count, as the library prints it. `None`
    /// with no note.
    #[must_use]
    pub fn notes_head(&self) -> Option<&str> {
        (!self.notes.is_empty()).then_some(self.notes_line.as_str())
    }

    /// [R152-7] The lines of the head of the review: the count of the notes and each note on a
    /// step, then the frame of the view.
    #[must_use]
    pub fn head_lines(&self) -> Vec<String> {
        self.notes_head()
            .into_iter()
            .chain(self.notes_of(None))
            .map(str::to_string)
            .chain(self.frame.lines().map(str::to_string))
            .collect()
    }

    /// [R152-10] The view of the step: the lines of the head, then the print of each statement
    /// with its judgment and its notes, then the lines after the last statement. A step with no
    /// stored review has its message in place of the statements.
    #[must_use]
    pub fn view_lines(&self) -> Vec<String> {
        let statements = self
            .statements_view()
            .iter()
            .flat_map(|statement| statement.print.iter().cloned().chain(self.after_lines(statement)));
        self.head_lines()
            .into_iter()
            .chain(self.review_message().map(str::to_string))
            .chain(statements)
            .chain(self.view_after().iter().cloned())
            .collect()
    }

    /// [R152-2] The lines under the print of one statement: its judgment, then its notes, at the
    /// indent of its lines.
    #[must_use]
    pub fn after_lines(&self, statement: &StatementReview) -> Vec<String> {
        let pad = " ".repeat(statement.indent);
        let judgment = self.judgment_of(statement.number).map_or_default(|judgment| {
            std::iter::once(format!("{pad}judgment: {}", judgment.head()))
                .chain(judgment.details().into_iter().map(|line| format!("{pad}  {line}")))
                .collect::<Vec<String>>()
        });
        let notes = self.notes_of(Some(statement.number)).map(|note| format!("{pad}{note}"));
        judgment.into_iter().chain(notes).collect()
    }
}
