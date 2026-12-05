//! [R152-5] The review of each statement of a step with a tree intent file, as data of the UI:
//! the lines of the statement from the view of the library, each with its sign, its side, its
//! file and number, and the marks of its statements, and the judgment of the statement.

use serde::Serialize;

use semilla_core::treeform::ViewBlock;
use semilla_core::treejudge::StatementJudgment;

/// One statement of a step with its lines and its judgment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StatementView {
    pub step: usize,
    pub number: usize,
    /// The head of the statement: its first line, with no number.
    pub head: String,
    /// The lines of the view before the statement: the sentence of a step, a scope.
    pub before: Vec<String>,
    pub lines: Vec<ViewLine>,
    /// The head of the judgment (`2 bodies: …`); empty with no compiled level.
    pub judgment: String,
    /// The lines of the judgment under its head.
    pub details: Vec<String>,
}

/// One line under a statement, as the view of the library prints it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ViewLine {
    /// The text of the line, with no indent.
    pub text: String,
    /// `+`, `-`, or ` ` for a line of code; empty for a place or a note.
    pub sign: String,
    /// True for a line of the old tree (a `-` line, a removed place).
    pub old: bool,
    /// The file of the line of code: the file of its side in the last place line above it.
    pub file: String,
    /// The number of the line of code in its file, from 1; 0 for a place or a note.
    pub line: usize,
    /// The numbers of the statements of a line of code that more than one statement changes.
    pub marks: Vec<usize>,
}

/// The files of the two sides of a place line.
#[derive(Default)]
struct Sides {
    old: String,
    new: String,
}

impl StatementView {
    /// The statements of each step of the report, in the order of the steps.
    #[must_use]
    pub fn of(report: &semilla_core::Report) -> Vec<StatementView> {
        report
            .steps
            .iter()
            .filter_map(|step| Some((step.step, step.tree.as_ref()?)))
            .flat_map(|(step, form)| {
                form.view.iter().map(move |block| {
                    let judgment = form.judgment_of(block.number);
                    StatementView::one(step, block, judgment)
                })
            })
            .collect()
    }

    fn one(step: usize, block: &ViewBlock, judgment: Option<&StatementJudgment>) -> StatementView {
        let lines = block
            .under()
            .into_iter()
            .scan(Sides::default(), |sides, text| Some(sides.line(text)))
            .collect();
        StatementView {
            step,
            number: block.number,
            head: block.head().to_string(),
            before: block
                .before
                .iter()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect(),
            lines,
            judgment: judgment.map_or_default(StatementJudgment::head),
            details: judgment.map_or_default(StatementJudgment::details),
        }
    }
}

impl Sides {
    /// The data of one line under a statement. A place line sets the files of the lines of code
    /// under it.
    fn line(&mut self, text: String) -> ViewLine {
        let code = ViewLine::code(&text);
        let Some((sign, line, marks)) = code else {
            let old = self.place(&text);
            return ViewLine {
                text,
                old,
                ..ViewLine::default()
            };
        };
        let old = sign == '-';
        ViewLine {
            file: if old { self.old.clone() } else { self.new.clone() },
            text,
            sign: sign.to_string(),
            old,
            line,
            marks,
        }
    }

    /// Reads a place line: `FILE:LINES LABEL -> FILE:LINES LABEL`, `FILE:LINES -> LINES LABEL`,
    /// `moved …`, `copied …`, `+ FILE:LINES LABEL` (new code), `- FILE:LINES LABEL` (removed
    /// code), or `FILE` alone (a file that is not Rust). True for a place of removed code. A
    /// line that is no place (a note) changes nothing.
    fn place(&mut self, text: &str) -> bool {
        if text.contains(['.', '/']) && !text.contains([' ', ':']) && !text.starts_with('…') {
            *self = Sides {
                old: text.to_string(),
                new: text.to_string(),
            };
            return false;
        }
        let (removed, place) = match text.split_once(' ') {
            Some(("-", rest)) => (true, rest),
            Some(("+" | "moved" | "copied", rest)) => (false, rest),
            _ => (false, text),
        };
        let file = |side: &str| -> Option<String> {
            let (file, rest) = side.split_once(':')?;
            (!file.contains(' ') && rest.starts_with(|c: char| c.is_ascii_digit())).then(|| file.to_string())
        };
        let (left, right) = place.split_once(" -> ").map_or((place, None), |(left, right)| (left, Some(right)));
        let Some(old) = file(left) else {
            return false;
        };
        let new = match right {
            Some(right) if right.starts_with(|c: char| c.is_ascii_digit()) => old.clone(),
            Some(right) => file(right).unwrap_or_else(|| old.clone()),
            None => old.clone(),
        };
        *self = Sides { old, new };
        removed
    }
}

impl ViewLine {
    /// The sign, the number, and the marks of a line of code: `S NNNN [a][b]  CODE`, where `S` is
    /// `+`, `-`, or a space and the number is right-aligned. `None` for a place or a note.
    fn code(text: &str) -> Option<(char, usize, Vec<usize>)> {
        let sign = text.chars().next().filter(|sign| matches!(sign, '+' | '-' | ' '))?;
        let rest = text[1..].trim_start();
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let line = rest[..digits].parse().ok()?;
        let after = &rest[digits..];
        (after.is_empty() || after.starts_with(' ')).then_some(())?;
        let marks = after
            .trim_start()
            .split_inclusive(']')
            .map_while(|mark| mark.strip_prefix('[')?.strip_suffix(']')?.parse().ok())
            .collect();
        Some((sign, line, marks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_has_its_sign_its_file_its_number_and_its_marks() {
        let mut sides = Sides::default();
        let lines: Vec<ViewLine> = [
            "src/lib.rs:15 -> 2 fn total",
            "-   15  helper(a) + price(a)",
            "+    2 [2][3]  assist(a) + price(a)",
            "src/a.rs:10-12 fn helper -> src/b.rs:16-18 fn assist",
            "    17      v + 7",
            "- src/c.rs:3-4 fn gone",
            "-    3  fn gone() {}",
            "… 4 more removed lines …",
            "Cargo.toml",
            "+    4  version = \"2.12.1\"",
        ]
        .into_iter()
        .map(|text| sides.line(text.to_string()))
        .collect();
        assert_eq!(
            (lines[1].sign.as_str(), lines[1].old, lines[1].file.as_str(), lines[1].line),
            ("-", true, "src/lib.rs", 15)
        );
        assert_eq!(
            (lines[2].file.as_str(), lines[2].line, lines[2].marks.clone()),
            ("src/lib.rs", 2, vec![2, 3])
        );
        assert_eq!((lines[4].sign.as_str(), lines[4].file.as_str(), lines[4].line), (" ", "src/b.rs", 17));
        assert!(lines[5].old && lines[5].sign.is_empty());
        assert_eq!((lines[6].file.as_str(), lines[6].line), ("src/c.rs", 3));
        // Negative: a place and a note are no line of code.
        assert_eq!((lines[0].line, lines[7].line, lines[7].sign.as_str()), (0, 0, ""));
        assert_eq!((lines[9].file.as_str(), lines[9].line), ("Cargo.toml", 4));
    }
}
