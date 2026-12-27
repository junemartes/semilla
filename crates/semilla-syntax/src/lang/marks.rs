//! The marks of a text: one character for each token that only the layout gives.
//!
//! - [`END`]: the end of a statement with no `;` (a new line in Python, the automatic semicolon
//!   of JavaScript). It reads as `;`.
//! - [`OPEN`] and [`CLOSE`]: the edges of a Python block (an indent, a dedent). They read as `{`
//!   and `}`.
//!
//! With the marks, no other layout has a meaning, as in Rust: a statement that moves into a
//! deeper block keeps its tokens, and two texts with equal tokens are equal programs. A marked
//! text differs from its file only by the marks, so [`strip`] gives the file back. The marks are
//! noncharacters of Unicode, which no source file holds: [`has_mark`] finds a file that does.

use std::borrow::Cow;

use super::Lang;
use super::scan::{Piece, Scan};

pub const END: char = '\u{10FFFE}';
pub const OPEN: char = '\u{EFFFE}';
pub const CLOSE: char = '\u{EFFFF}';

/// True for a character of a marked text that is no character of its file.
#[must_use]
pub fn is_mark(c: char) -> bool {
    matches!(c, END | OPEN | CLOSE)
}

/// The token that a mark stands for.
#[must_use]
pub fn token(c: char) -> Option<&'static str> {
    match c {
        END => Some(";"),
        OPEN => Some("{"),
        CLOSE => Some("}"),
        _ => None,
    }
}

#[must_use]
pub fn has_mark(text: &str) -> bool {
    text.contains(is_mark)
}

/// The text of the file of a marked text.
#[must_use]
pub fn strip(text: &str) -> Cow<'_, str> {
    if has_mark(text) {
        Cow::Owned(text.chars().filter(|c| !is_mark(*c)).collect())
    } else {
        Cow::Borrowed(text)
    }
}

/// The marked text of a source file.
#[must_use]
pub fn mark(lang: Lang, text: &str) -> String {
    match lang {
        Lang::Rust => text.to_string(),
        Lang::Python => insert(text, Layout::of(text, false).marks()),
        _ => insert(text, lang.ends(text, &(0..text.len()))),
    }
}

/// The marked text of a part of a source: the code of an intent file. A hole (`$x`, `$..x`)
/// stands for code in it. The last statement gets no [`END`], as a Rust pattern that leaves out
/// its last `;`, and a run `$..x` that stands alone gets none, as it holds whole statements.
#[must_use]
pub fn mark_part(lang: Lang, text: &str) -> String {
    match lang {
        Lang::Rust => text.to_string(),
        Lang::Python => insert(text, Layout::of(text, true).marks()),
        _ => {
            let last = text.trim_end().len();
            let ends = lang.part_ends(text).into_iter();
            insert(text, ends.filter(|(at, _)| *at < last && !run_before(text, *at)).collect())
        }
    }
}

/// True if a run hole (`$..`, `$..x`) that is a whole statement ends at byte `at`.
fn run_before(text: &str, at: usize) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    text[..at].trim_end_matches(name).ends_with("$..")
}

/// True if the spaces of a Python text have a new line with no `\` before it.
fn ends_line(space: &str) -> bool {
    space
        .split_inclusive('\n')
        .any(|line| line.ends_with('\n') && !line.trim_end_matches(['\r', '\n']).ends_with('\\'))
}

fn insert(text: &str, marks: Vec<(usize, char)>) -> String {
    let (mut out, last) = marks
        .into_iter()
        .fold((String::with_capacity(text.len()), 0), |(mut out, last), (at, mark)| {
            out.push_str(&text[last..at]);
            out.push(mark);
            (out, at)
        });
    out.push_str(&text[last..]);
    out
}

/// One logical line of a Python text.
#[derive(Debug)]
struct Line {
    /// The column of its first token.
    column: usize,
    /// The end of its last token, and the end of the comment after it on the same line.
    end: usize,
    tail: usize,
    /// The comments on their own lines after it: the column and the end of each one.
    comments: Vec<(usize, usize)>,
    /// The text of its first word.
    head: String,
    /// The start of the line, and the end of the last `:` outside brackets that no `lambda`
    /// takes, when code follows it: the start of a body on the line of its head.
    start: usize,
    colon: Option<usize>,
    lambdas: usize,
    /// True when the line needs no [`END`]: it ends with a run hole that is a whole statement. A
    /// `;` at the end of a line is a token of its own, and the line has its mark too.
    ended: bool,
}

/// The logical lines of a Python text.
#[derive(Debug)]
struct Layout {
    lines: Vec<Line>,
    part: bool,
}

impl Layout {
    const COMPOUND: &'static [&'static str] = &[
        "def", "class", "if", "elif", "else", "for", "while", "with", "try", "except", "finally", "match", "case", "async",
    ];

    /// The column of byte `at`: a tab goes to the next multiple of 8.
    fn column(text: &str, at: usize) -> usize {
        let start = text[..at].rfind('\n').map_or(0, |new| new + 1);
        text[start..at].chars().fold(0, |column, c| match c {
            '\t' => (column / 8 + 1) * 8,
            '\u{c}' => 0,
            _ => column + 1,
        })
    }

    fn of(text: &str, part: bool) -> Layout {
        let mut layout = Layout { lines: Vec::new(), part };
        let mut scan = Scan::new(Lang::Python, text, 0);
        let mut depth = 0_usize;
        // The first byte of the open logical line.
        let mut open: Option<usize> = None;
        while let Some((start, piece)) = scan.step() {
            let run = &text[start..scan.at];
            match piece {
                Piece::Space => {
                    let ends = depth == 0 && ends_line(run);
                    open = open.filter(|_| !ends);
                }
                Piece::Comment => layout.comment(text, (start, scan.at), open.is_some()),
                _ => {
                    depth = match run {
                        "(" | "[" | "{" => depth + 1,
                        ")" | "]" | "}" => depth.saturating_sub(1),
                        _ => depth,
                    };
                    let first = open.is_none();
                    open = open.or(Some(start));
                    layout.token(text, (start, scan.at), (first, depth));
                }
            }
        }
        layout.lines.iter_mut().for_each(|line| line.body(text));
        if part {
            layout.first_column(text);
        }
        layout
    }

    fn token(&mut self, text: &str, (start, end): (usize, usize), (first, depth): (bool, usize)) {
        if first {
            self.lines.push(Line {
                column: Layout::column(text, start),
                end,
                tail: end,
                comments: Vec::new(),
                head: text[start..end].to_string(),
                start,
                colon: None,
                lambdas: usize::from(&text[start..end] == "lambda"),
                ended: false,
            });
        } else if let Some(line) = self.lines.last_mut() {
            (line.end, line.tail) = (end, end);
            match &text[start..end] {
                "lambda" if depth == 0 => line.lambdas += 1,
                ":" if depth == 0 && line.lambdas > 0 => line.lambdas -= 1,
                ":" if depth == 0 && !text[end..].starts_with('=') => line.colon = line.colon.or(Some(end)),
                _ => {}
            }
        }
    }

    fn comment(&mut self, text: &str, (start, end): (usize, usize), open: bool) {
        let Some(line) = self.lines.last_mut() else { return };
        let same_line = !text[line.end..start].contains('\n');
        if open || same_line {
            line.tail = end;
        } else {
            line.comments.push((Layout::column(text, start), end));
        }
    }

    /// The column of the first line of a part that starts on the line of its `{`: its own
    /// column says nothing, so it is the least column of the other lines, or less when the
    /// first line opens the block of the line after it.
    fn first_column(&mut self, text: &str) {
        let start = text.len() - text.trim_start().len();
        if text[..start].contains('\n') || self.lines.len() < 2 {
            return;
        }
        let least = self.lines[1..].iter().map(|line| line.column).min().unwrap_or_default();
        let opens = text[..self.lines[0].end].ends_with(':') && self.lines[1].column == least;
        if opens {
            self.lines[1..].iter_mut().for_each(|line| line.column += 1);
            self.lines[1..]
                .iter_mut()
                .flat_map(|line| &mut line.comments)
                .for_each(|(column, _)| *column += 1);
        }
        self.lines[0].column = least;
    }

    fn marks(&self) -> Vec<(usize, char)> {
        let mut marks = Vec::new();
        let mut open = vec![self.lines.first().map_or(0, |line| line.column)];
        for (i, line) in self.lines.iter().enumerate() {
            let next = self.lines.get(i + 1).map(|next| next.column);
            line.close(next, &mut open, (self.part, &mut marks));
        }
        marks
    }
}

impl Line {
    /// Finds the body on the line of its head, and a run `$..x` that ends the line as a whole
    /// statement. A head is a line of a compound statement: `match` and `case` are names too, so
    /// a `:` directly after one of them is an annotation.
    fn body(&mut self, text: &str) {
        let name = |c: char| c.is_alphanumeric() || c == '_';
        let compound = Layout::COMPOUND.contains(&self.head.as_str());
        let named = |at: usize| matches!(self.head.as_str(), "match" | "case") && text[self.start + self.head.len()..at].trim() == ":";
        self.colon = self.colon.filter(|at| compound && *at < self.end && !named(*at));
        let last = &text[self.colon.unwrap_or(self.start)..self.end];
        let head = last.trim_end_matches(name).strip_suffix("$..");
        self.ended = head.is_some_and(|head| head.trim().is_empty() || head.trim_end().ends_with(';'));
    }

    /// The marks after the line: `next` is the column of the next line, `open` the columns of
    /// the open blocks.
    fn close(&self, next: Option<usize>, open: &mut Vec<usize>, (part, marks): (bool, &mut Vec<(usize, char)>)) {
        if let Some(colon) = self.colon {
            marks.push((colon, OPEN));
            marks.extend((!self.ended).then_some((self.end, END)));
            marks.push((self.end, CLOSE));
        } else if next.is_some_and(|next| open.last().is_some_and(|top| next > *top)) {
            open.extend(next);
            marks.push((self.end, OPEN));
            return;
        } else if !(self.ended || part && next.is_none() && open.len() == 1) {
            marks.push((self.end, END));
        }
        let next = next.unwrap_or(0);
        let mut at = self.tail;
        while open.len() > 1 && open.last().is_some_and(|top| *top > next) {
            let top = open.pop().unwrap_or_default();
            let last = self.comments.iter().rev().find(|(column, _)| *column >= top);
            at = last.map_or(at, |(_, end)| *end);
            marks.push((at, CLOSE));
        }
        // A dedent to no open column is an error of Python: it opens a block that no line
        // starts, and `Laid` finds it.
        if open.last().is_some_and(|top| *top < next) {
            open.push(next);
            marks.push((at, OPEN));
        }
    }
}

/// A Python text with the layout of its marks, for the grammar: one physical line for each
/// logical line, with no comments. `chunks` maps its bytes to the marked text.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    pub(crate) text: String,
    /// The start in `text`, the start in the marked text, and the length of each run of equal
    /// bytes.
    chunks: Vec<(usize, usize, usize)>,
    /// The place of each block that no line starts.
    pub(crate) stray: Vec<usize>,
}

impl Laid {
    pub(crate) fn of(marked: &str) -> Laid {
        let mut laid = Laid::default();
        let mut scan = Scan::new(Lang::Python, marked, 0);
        let (mut depth, mut fresh, mut gap) = (0_usize, true, false);
        while let Some((start, piece)) = scan.step() {
            match piece {
                Piece::Space | Piece::Comment => gap = true,
                Piece::Mark => {
                    match marked[start..].chars().next() {
                        Some(OPEN) => {
                            depth += 1;
                            laid.stray.extend(fresh.then_some(start));
                        }
                        Some(CLOSE) => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    if !fresh {
                        laid.text.push('\n');
                    }
                    (fresh, gap) = (true, false);
                }
                _ => {
                    if fresh {
                        laid.text.push_str(&"    ".repeat(depth));
                    } else if gap {
                        laid.text.push(' ');
                    }
                    laid.chunks.push((laid.text.len(), start, scan.at - start));
                    laid.text.push_str(&marked[start..scan.at]);
                    (fresh, gap) = (false, false);
                }
            }
        }
        laid.text.push('\n');
        laid
    }

    /// The byte of the marked text of byte `at`, which starts a token.
    pub(crate) fn start(&self, at: usize) -> usize {
        let k = self.chunks.partition_point(|(own, _, len)| own + len <= at);
        self.chunks
            .get(k)
            .map_or_else(|| self.end(at), |(own, start, _)| start + at.saturating_sub(*own))
    }

    /// The byte of the marked text of byte `at`, which ends a token.
    pub(crate) fn end(&self, at: usize) -> usize {
        let k = self.chunks.partition_point(|(own, _, _)| *own < at);
        k.checked_sub(1).map_or(0, |k| {
            let (own, start, len) = self.chunks[k];
            start + (at - own).min(len)
        })
    }
}

/// The text of a file with the layout that the marks give, for a result with no file: each
/// statement of a Python block has the indent of the block. A text with no mark stays as it is.
#[must_use]
pub fn render(lang: Lang, marked: &str) -> String {
    if lang != Lang::Python || !has_mark(marked) {
        return strip(marked).into_owned();
    }
    let mut out = String::new();
    let mut scan = Scan::new(Lang::Python, marked, 0);
    let (mut depth, mut brackets) = (0_usize, 0_usize);
    while let Some((start, piece)) = scan.step() {
        let text = &marked[start..scan.at];
        match (piece, text.chars().next()) {
            (Piece::Mark, Some(OPEN)) => depth += 1,
            (Piece::Mark, Some(CLOSE)) => depth = depth.saturating_sub(1),
            (Piece::Mark, _) => {}
            (Piece::Space, _) if brackets == 0 && ends_line(text) => {
                // The marks between this space and the next token close blocks before it.
                let closed = marked[scan.at..].chars().take_while(|c| *c == CLOSE).count();
                out.extend(std::iter::repeat_n('\n', text.matches('\n').count()));
                out.push_str(&"    ".repeat(depth.saturating_sub(closed)));
            }
            _ => {
                brackets = match text {
                    "(" | "[" | "{" => brackets + 1,
                    ")" | "]" | "}" => brackets.saturating_sub(1),
                    _ => brackets,
                };
                out.push_str(text);
            }
        }
    }
    out
}
