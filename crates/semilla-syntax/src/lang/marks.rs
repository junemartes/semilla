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
use super::spec::{Language, Syntax};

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

/// The search for one character reads the bytes of a text, and not each of its characters: most
/// texts have no mark, and a review asks this for each file of its trees.
#[must_use]
pub fn has_mark(text: &str) -> bool {
    [END, OPEN, CLOSE].into_iter().any(|mark| text.contains(mark))
}

/// The byte of each mark of a text.
#[must_use]
pub fn places(text: &str) -> Vec<usize> {
    if has_mark(text) {
        text.match_indices(is_mark).map(|(at, _)| at).collect()
    } else {
        Vec::new()
    }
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
    insert(text, language!(lang, L => <L as Language>::Syntax::marks(lang, text)))
}

/// The marked text of a part of a source: the code of an intent file. A hole (`$x`, `$..x`)
/// stands for code in it. The last statement gets no [`END`], as a Rust pattern that leaves out
/// its last `;`, and a run `$..x` that stands alone gets none, as it holds whole statements.
#[must_use]
pub fn mark_part(lang: Lang, text: &str) -> String {
    insert(text, language!(lang, L => <L as Language>::Syntax::part_marks(lang, text)))
}

/// True when the last statement of a marked part has an [`END`] in a file, and the part has none.
#[must_use]
pub fn is_ended(lang: Lang, part: &str) -> bool {
    !part.trim_end().ends_with(END) && language!(lang, L => <L as Language>::Syntax::is_ended(lang, &strip(part)))
}

/// The text of a file with the layout that the marks give, for a result with no file. A text
/// with no mark stays as it is.
#[must_use]
pub fn render(lang: Lang, marked: &str) -> String {
    if has_mark(marked) {
        language!(lang, L => <L as Language>::Syntax::render(marked))
    } else {
        marked.to_string()
    }
}

/// The marked text with a `;` for each [`END`], for a grammar that reads the ends of the statements.
/// Each byte keeps its place: the spaces after the `;` fill the length of the mark.
pub(super) fn semicolons(marked: &str) -> Cow<'_, str> {
    if has_mark(marked) {
        Cow::Owned(marked.replace(END, ";   "))
    } else {
        Cow::Borrowed(marked)
    }
}

/// The marked text with a line break for each [`END`] and with spaces for the other marks, for a
/// grammar where a line break ends a directive. Each byte keeps its place.
pub(super) fn lines(marked: &str) -> Cow<'_, str> {
    if has_mark(marked) {
        Cow::Owned(marked.replace(END, "\n   ").replace([OPEN, CLOSE], "    "))
    } else {
        Cow::Borrowed(marked)
    }
}

/// True if a run hole (`$..`, `$..x`) that is a whole statement ends at byte `at`.
pub(super) fn run_before(text: &str, at: usize) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    text[..at].trim_end_matches(name).ends_with("$..")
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
