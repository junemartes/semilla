//! The review view as data. The text of the review view is a print of this data: each step,
//! each statement, each block of lines, and each line carry the facts that the text prints.
//! [`ReviewData::text`] gives the text with no other input.

use std::collections::BTreeSet;
use std::fmt::Write as _;

/// The review view of an accepted intent file as data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewData {
    /// The lines of the head: the counts of files, statements, and lines, and the flags.
    pub head: Vec<String>,
    /// The steps of the intent file in the order of the file. Statements that no step holds
    /// are in a step with no text.
    pub steps: Vec<ReviewStep>,
    /// The warnings of the similarity, open or confirmed, in the order of the statements (see
    /// "The warnings of the similarity" in `README.md`). Each statement holds its own warnings
    /// too ([`ReviewStatement::warnings`]), and the view prints them there.
    pub warnings: Vec<crate::Warning>,
}

/// One step of the view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewStep {
    /// The sentence of the step; `None` for statements outside each step.
    pub text: Option<String>,
    /// The lines of the contents for the step: the step line and one line for each statement
    /// (or for a run of data file statements), with the indent of the text.
    pub contents: Vec<String>,
    /// The statements of the step in the order of the file, with their inner statements after
    /// them.
    pub statements: Vec<ReviewStatement>,
}

/// One statement of the view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewStatement {
    /// The number of the statement.
    pub number: usize,
    /// The depth of the statement: the count of the scopes around it, two for each statement
    /// that holds it.
    pub depth: usize,
    /// The header lines of the `file` and `in` scopes that the view prints before the
    /// statement, each with its indent.
    pub scopes: Vec<String>,
    /// The substeps around the statement, from the outer one to the inner one.
    pub substeps: Vec<ReviewSubstep>,
    /// The text of the statement as the file has it, line by line, with its comments; a folded
    /// head has the statement on one line (see [`ReviewStatement::head_folded`]).
    pub head: Vec<String>,
    /// The count of the lines of the text of the statement that the head leaves out because
    /// the code below it prints them: 0 for a head in full.
    pub head_folded: usize,
    /// The text of the statement on one line, as the contents print it.
    pub summary: String,
    /// The counts of the own lines of the statement (`new 3, changed -1 +2`), or the
    /// statements that print its lines (`see [4]`), or `no own lines`.
    pub counts: String,
    /// The warnings of the similarity of the statement, open or confirmed. The view prints
    /// each of them after the head of the statement ([`crate::Warning::view_line`]).
    pub warnings: Vec<crate::Warning>,
    /// The outline of the new Rust file that the statement adds: each item at the top of the
    /// file. Empty for a different statement.
    pub outline: Vec<ReviewOutline>,
    /// The blocks of lines under the statement.
    pub blocks: Vec<ReviewBlock>,
}

/// A step in a step. It says what one part of the outer step does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSubstep {
    /// The place in the outer step, from 1: the count of the substeps to this one.
    pub number: usize,
    pub text: String,
}

/// One item at the top of a new Rust file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewOutline {
    /// The kind word of the item (`fn`, `struct`, `use`, `mod`, …).
    pub kind: String,
    /// The name of the item, or its first tokens when it has no name.
    pub name: String,
    /// The first and the last line of the item, with its docs and attributes.
    pub lines: (usize, usize),
    /// The first line of the doc text of the item, with no marker.
    pub doc: Option<String>,
}

/// One block of lines under a statement: an optional place line and the lines after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewBlock {
    /// The count of spaces before each line of the block.
    pub indent: usize,
    /// The place of the lines.
    pub place: Option<ReviewPlace>,
    /// The lines of the block.
    pub lines: Vec<ReviewLine>,
}

/// The kind of a place line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    /// New code: `+ FILE:LINES LABEL`.
    Added,
    /// Removed code: `- FILE:LINES LABEL`.
    Removed,
    /// A changed unit: `FILE:OLD -> NEW LABEL`, or the two full places when the file or the
    /// label differs; with lines of one side only, `old FILE:LINES` or `FILE:LINES`.
    Changed,
    /// Moved code: `moved OLD -> NEW`.
    Moved,
    /// Copied code: `copied OLD -> NEW`.
    Copied,
    /// A file that is not Rust: its path.
    File,
}

/// One place line: the old and the new place, each as `FILE:LINES LABEL`, where the label is
/// the path of the named items that hold the lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewPlace {
    /// The kind of the place.
    pub kind: PlaceKind,
    /// Source coordinates, including sides whose code is folded or printed elsewhere.
    pub sites: Vec<semilla_core::treejudge::Lines>,
    /// The place on the old side.
    pub old: Option<String>,
    /// The place on the new side (for a file that is not Rust: its path).
    pub new: Option<String>,
}

/// The side of a line of code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineSide {
    /// A line of the old tree that goes (`-`).
    Old,
    /// A line of the new tree that comes (`+`).
    New,
    /// A line that the two sides keep (no sign): the line number is the new one.
    Both,
}

/// One line of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewLine {
    /// A line of code.
    Code {
        /// The side of the line.
        side: LineSide,
        /// The file of the line on its side (the new file for a kept line).
        file: String,
        /// The number of the line on its side (the new number for a kept line).
        line: usize,
        /// The text of the line as the file has it.
        text: String,
        /// The statements that change the line, in the order of the file. The view prints
        /// them only when the block has more than one statement.
        marks: Vec<usize>,
        /// The byte ranges of `text` that the statement of the block removes (an old line) or
        /// makes (a new line), when the line also holds a token that the statement does not
        /// change. Empty for a line that the statement removes or makes as a whole, and for a
        /// kept line. The text form puts each range between `«` and `»` (see
        /// [`ReviewLine::marked`]).
        changed: Vec<(usize, usize)>,
    },
    /// `…`: kept lines that the view leaves out.
    Gap,
    /// A note in place of lines that the view does not count (`… 4 lines under [7] …`).
    Note(String),
    /// A fold: a note in place of lines that the view counts with a sign, and those lines.
    Fold {
        /// The text of the note.
        text: String,
        /// The lines of the fold: the sign (`-` or `+`), the file, and the line.
        counted: Vec<(char, String, usize)>,
    },
    /// A note in place of changed lines that are equal to those of an earlier place of the
    /// statement, and those lines.
    Same {
        /// The text of the note.
        text: String,
        /// The lines of the note: the sign (`-` or `+`), the file, and the line.
        counted: Vec<(char, String, usize)>,
    },
    /// The lines of the statement print under a different statement.
    See {
        /// The statement under which they print.
        target: usize,
        /// Their places: `FILE:LINES`, with `old` before an old place.
        places: Vec<String>,
    },
    /// A flag of the statement.
    Flag(String),
}

/// The escape of a text of the review view: each control character other than a line break
/// and a tab as its escape (`\u{1b}` for an escape character). [`Verdict::review_with`] is
/// [`ReviewData::text`] with this escape.
///
/// [`Verdict::review_with`]: crate::Verdict::review_with
#[must_use]
pub fn view_escape(text: &str) -> String {
    crate::shown::Shown::block(text)
}

impl ReviewData {
    /// The text of the view: the head, the contents, and the code under each statement.
    #[must_use]
    pub fn text(&self) -> String {
        self.frame() + &self.body()
    }

    /// The frame of the view: the head and the contents, with no code.
    #[must_use]
    pub fn frame(&self) -> String {
        let head = ReviewData::lines(self.head.iter());
        let contents = ReviewData::lines(self.steps.iter().flat_map(|step| &step.contents));
        format!("{head}\ncontents:\n{contents}")
    }

    /// Lines, each with a line break after it.
    fn lines<'a>(list: impl Iterator<Item = &'a String>) -> String {
        list.fold(String::new(), |mut text, line| {
            let _ = writeln!(text, "{line}");
            text
        })
    }

    /// The code part of the view: each step with its statements.
    fn body(&self) -> String {
        self.steps.iter().map(ReviewStep::text).collect()
    }
}

impl ReviewStep {
    fn text(&self) -> String {
        let head = self.text.as_ref().map_or_else(String::new, |text| format!("\nstep \"{text}\"\n"));
        head + &self.statements.iter().map(ReviewStatement::text).collect::<String>()
    }
}

impl ReviewStatement {
    /// The print of the statement in the view: its scope lines, its head, its outline, and
    /// its blocks, with the escapes of the view (see [`view_escape`]).
    #[must_use]
    pub fn print(&self) -> String {
        view_escape(&self.text())
    }

    /// True if a block of the statement has a line of the statement: a line of code, a fold
    /// or a note of equal lines in place of such lines, or a `see` line to the statement that
    /// prints them.
    pub(crate) fn shows_lines(&self) -> bool {
        let shown = |line: &ReviewLine| {
            matches!(
                line,
                ReviewLine::Code { .. } | ReviewLine::Fold { .. } | ReviewLine::Same { .. } | ReviewLine::See { .. }
            )
        };
        self.blocks.iter().flat_map(|block| &block.lines).any(shown)
    }

    /// The count of the old and of the new lines of code with a sign under the statement.
    pub(crate) fn signed(&self) -> (usize, usize) {
        let sides = self.blocks.iter().flat_map(|block| &block.lines).filter_map(|line| match line {
            ReviewLine::Code { side, .. } => Some(*side),
            _ => None,
        });
        sides.fold((0, 0), |(old, new), side| match side {
            LineSide::Old => (old + 1, new),
            LineSide::New => (old, new + 1),
            LineSide::Both => (old, new),
        })
    }

    /// The lines with a sign that the statement shows (as code, or in a fold or a note of
    /// equal lines), by the kind of the place of their block: the new lines of new code, the
    /// old lines of removed code, and the old and the new lines of each other block. A block
    /// with no place line has the kind of the block before it.
    #[must_use]
    pub fn shown_lines(&self) -> [usize; 4] {
        self.count_lines(|_, _, _| true)
    }

    /// Count signed source lines selected by the caller, including the lines inside folds.
    pub(crate) fn count_lines<'a>(&'a self, mut include: impl FnMut(char, &'a str, usize) -> bool) -> [usize; 4] {
        let kinds = self.blocks.iter().scan(PlaceKind::Changed, |kind, block| {
            *kind = block.place.as_ref().map_or(*kind, |place| place.kind);
            Some((*kind, block))
        });
        let signs = kinds.flat_map(|(kind, block)| {
            block.lines.iter().flat_map(move |line| {
                let signs: Vec<(char, &str, usize)> = match line {
                    ReviewLine::Code { side, file, line, .. } => vec![(side.sign(), file, *line)],
                    ReviewLine::Fold { counted, .. } | ReviewLine::Same { counted, .. } => {
                        counted.iter().map(|(sign, file, line)| (*sign, file.as_str(), *line)).collect()
                    }
                    _ => Vec::new(),
                };
                signs.into_iter().map(move |sign| (kind, sign))
            })
        });
        signs
            .filter(|(_, (sign, file, line))| *sign != ' ' && include(*sign, file, *line))
            .fold([0; 4], |mut sums, (kind, (sign, _, _))| {
                match (kind, sign) {
                    (PlaceKind::Added, '+') => sums[0] += 1,
                    (PlaceKind::Removed, '-') => sums[1] += 1,
                    (_, '-') => sums[2] += 1,
                    (_, '+') => sums[3] += 1,
                    _ => {}
                }
                sums
            })
    }

    /// The count of the old and of the new lines in the counts of the head of the statement:
    /// `new N` and `changed -A +B` are new lines, `removed N` and `-A` are old lines.
    #[must_use]
    pub fn head_lines(&self) -> (usize, usize) {
        let number = |word: &str| {
            let rest = self.counts.split(word).nth(1)?;
            rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<usize>().ok()
        };
        let (new, removed) = (number("new ").unwrap_or(0), number("removed ").unwrap_or(0));
        (removed + number("changed -").unwrap_or(0), new + number(" +").unwrap_or(0))
    }

    /// The count of spaces before the second line of the head of the statement: the indent of
    /// its depth and the width of its label `[N] `.
    #[must_use]
    pub fn indent(&self) -> usize {
        2 * self.depth + format!("[{}] ", self.number).len()
    }

    fn text(&self) -> String {
        let pad = "  ".repeat(self.depth);
        let label = format!("[{}] ", self.number);
        let scopes = self.scopes.iter().map(|line| format!("{line}\n"));
        let head = self.head.iter().enumerate().map(|(k, line)| {
            let mark = if k == 0 { label.clone() } else { " ".repeat(label.len()) };
            format!("{pad}{mark}{line}\n")
        });
        let indent = " ".repeat(pad.len() + label.len());
        let folded = (self.head_folded > 0).then(|| format!("{indent}… {} more lines of the statement, as the code below shows\n", self.head_folded));
        let warnings = self.warnings.iter().map(|warning| format!("{indent}! {}\n", warning.view_line()));
        let outline = self.outline.iter().map(|item| {
            let doc = item.doc.as_ref().map_or_else(String::new, |doc| format!("  {doc}"));
            format!("{indent}  {} {}  {}-{}{doc}\n", item.kind, item.name, item.lines.0, item.lines.1)
        });
        let title = (!self.outline.is_empty()).then(|| format!("{indent}outline:\n"));
        scopes
            .chain(head)
            .chain(folded)
            .chain(warnings)
            .chain(title)
            .chain(outline)
            .chain(self.blocks.iter().map(ReviewBlock::text))
            .collect()
    }
}

impl ReviewBlock {
    /// The print of the block in the view: its place line and its lines, each after the
    /// indent of the block, with the escapes of the view (see [`view_escape`]).
    #[must_use]
    pub fn print(&self) -> String {
        view_escape(&self.text())
    }

    /// The text of the block. The code lines print with no indent that each of them has; the
    /// marks print in a column when the lines have more than one statement. When an old line
    /// and a kept line (a line of the new side) of the block have the same number, each of
    /// them says its side before the number: `-old 25` and ` new 25`.
    fn text(&self) -> String {
        let pad = " ".repeat(self.indent);
        let place = self.place.as_ref().map_or_else(String::new, |place| format!("{pad}{}\n", place.text()));
        let codes = self.lines.iter().filter_map(|line| match line {
            ReviewLine::Code { text, marks, .. } => Some((text, marks)),
            _ => None,
        });
        let margin = codes
            .clone()
            .filter(|(text, _)| !text.trim().is_empty())
            .map(|(text, _)| text.len() - text.trim_start().len())
            .min()
            .unwrap_or(0);
        let all: BTreeSet<usize> = codes.clone().flat_map(|(_, marks)| marks.iter().copied()).collect();
        let marks = |marks: &[usize]| {
            marks.iter().fold(String::new(), |mut text, stmt| {
                let _ = write!(text, "[{stmt}]");
                text
            })
        };
        let width = codes.map(|(_, list)| marks(list).chars().count()).max().unwrap_or(0);
        let numbers = |wanted: LineSide| -> BTreeSet<usize> {
            let lines = self.lines.iter().filter_map(|line| match line {
                ReviewLine::Code { side, line, .. } if *side == wanted => Some(*line),
                _ => None,
            });
            lines.collect()
        };
        let twins: BTreeSet<usize> = numbers(LineSide::Old).intersection(&numbers(LineSide::Both)).copied().collect();
        let number = |side: LineSide, line: usize| match side {
            LineSide::Old if twins.contains(&line) => format!("old {line}"),
            LineSide::Both if twins.contains(&line) => format!("new {line}"),
            _ => line.to_string(),
        };
        let lines: String = self
            .lines
            .iter()
            .map(|line| match line {
                ReviewLine::Code {
                    side,
                    line,
                    text,
                    marks: list,
                    changed,
                    ..
                } => {
                    let marked = ReviewLine::marked(text, changed);
                    let code = marked.get(margin..).unwrap_or(marked.trim_start()).trim_end();
                    let mark = if all.len() < 2 {
                        String::new()
                    } else {
                        format!(" {:<width$}", marks(list))
                    };
                    format!("{pad}{}{:>5}{mark}  {code}\n", side.sign(), number(*side, *line))
                }
                ReviewLine::Gap => format!("{pad}       …\n"),
                ReviewLine::Note(text) | ReviewLine::Fold { text, .. } | ReviewLine::Same { text, .. } => format!("{pad}       {text}\n"),
                ReviewLine::See { target, places } => format!("{pad}see [{target}]: {}\n", places.join(", ")),
                ReviewLine::Flag(flag) => format!("{pad}! {flag}\n"),
            })
            .collect();
        place + &lines
    }
}

impl ReviewLine {
    /// The text of a line of code with each changed range between the marks `«` and `»`: the
    /// sign of the line says the side. Each `«` and `»` of the code prints two times, so a
    /// single `«` or `»` is always a mark. Each print of a line of the view uses this method.
    #[must_use]
    pub fn marked(text: &str, changed: &[(usize, usize)]) -> String {
        let code = |part: &str| part.replace('«', "««").replace('»', "»»");
        let (mut out, end) = changed.iter().fold((String::new(), 0), |(mut out, at), (lo, hi)| {
            let _ = write!(out, "{}«{}»", code(&text[at..*lo]), code(&text[*lo..*hi]));
            (out, *hi)
        });
        out.push_str(&code(&text[end..]));
        out
    }
}

impl ReviewPlace {
    /// The place of removed code (`old`) or of new code: `FILE:LINES LABEL` on its side.
    #[must_use]
    pub fn side(at: String, old: bool) -> ReviewPlace {
        let (kind, old, new) = if old {
            (PlaceKind::Removed, Some(at), None)
        } else {
            (PlaceKind::Added, None, Some(at))
        };
        ReviewPlace {
            kind,
            old,
            new,
            sites: Vec::new(),
        }
    }

    /// The text of the place line with no indent.
    #[must_use]
    pub fn text(&self) -> String {
        let (old, new) = (self.old.as_deref().unwrap_or("-"), self.new.as_deref().unwrap_or("-"));
        match self.kind {
            PlaceKind::Added => format!("+ {new}"),
            PlaceKind::Removed => format!("- {old}"),
            PlaceKind::Moved => format!("moved {old} -> {new}"),
            PlaceKind::Copied => format!("copied {old} -> {new}"),
            PlaceKind::File => new.to_string(),
            PlaceKind::Changed => match (&self.old, &self.new) {
                (Some(old), None) => format!("old {old}"),
                (None, Some(new)) => new.clone(),
                _ => Self::pair(old, new),
            },
        }
    }

    /// The two places of a pair: one path when the two sides have the same file and label.
    fn pair(old: &str, new: &str) -> String {
        let split = |place: &str| -> (String, String, String) {
            let (at, path) = place.split_once(' ').unwrap_or((place, ""));
            let (file, lines) = at.rsplit_once(':').unwrap_or((at, ""));
            (file.to_string(), lines.to_string(), path.to_string())
        };
        let ((ofile, olines, opath), (nfile, nlines, npath)) = (split(old), split(new));
        if ofile == nfile && opath == npath {
            format!("{ofile}:{olines} -> {nlines} {npath}").trim_end().to_string()
        } else {
            format!("{old} -> {new}")
        }
    }
}

impl LineSide {
    /// The sign of the side: `-`, `+`, or a space.
    #[must_use]
    pub fn sign(self) -> char {
        match self {
            LineSide::Old => '-',
            LineSide::New => '+',
            LineSide::Both => ' ',
        }
    }

    /// The side of a sign.
    pub(crate) fn of(sign: char) -> LineSide {
        match sign {
            '-' => LineSide::Old,
            '+' => LineSide::New,
            _ => LineSide::Both,
        }
    }
}
