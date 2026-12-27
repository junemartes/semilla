//! A scan of the tokens of a text with no tree: the ends of
//! the strings and the comments, and the brackets. It reads text that no grammar parses alone:
//! the code of an intent file, where a hole `$x` stands for code.

use super::spec::Template;
use super::{Lang, marks};

/// The class of a piece of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Space,
    Comment,
    /// A string, a template with all its substitutions, or a regular expression.
    Literal,
    Word,
    Mark,
    Punct,
}

/// The pieces of a text from a byte offset: each one with its end.
#[derive(Clone, Debug)]
pub struct Scan<'a> {
    text: &'a str,
    lang: Lang,
    pub at: usize,
    /// True when a `/` here starts a regular expression: no value comes before it.
    operand: bool,
}

/// One form of a string of a language.
#[derive(Clone, Copy)]
pub(super) struct Quote {
    /// The text at its start and at its end.
    pub(super) mark: &'static str,
    /// True when the string can have more than one line.
    pub(super) lines: bool,
    /// True when a `\\` takes the meaning from the character after it.
    pub(super) escapes: bool,
    pub(super) template: Option<Template>,
}

impl Quote {
    /// A string on one line, with escapes and no values.
    pub(super) const fn line(mark: &'static str) -> Quote {
        Quote {
            mark,
            lines: false,
            escapes: true,
            template: None,
        }
    }

    /// A string that can have more than one line, with escapes and no values.
    pub(super) const fn lines(mark: &'static str) -> Quote {
        Quote {
            lines: true,
            ..Quote::line(mark)
        }
    }
}

/// The words after which an expression starts.
const BEFORE_VALUE: &[&str] = &[
    "return",
    "typeof",
    "case",
    "do",
    "else",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "instanceof",
    "yield",
    "await",
];

impl<'a> Scan<'a> {
    #[must_use]
    pub fn new(lang: Lang, text: &'a str, at: usize) -> Scan<'a> {
        Scan {
            text,
            lang,
            at,
            operand: true,
        }
    }

    pub(super) fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// The character before this place.
    pub(super) fn before(&self) -> Option<char> {
        self.text[..self.at].chars().next_back()
    }

    /// The scan from a place `len` bytes after this one.
    pub(super) fn after(&self, len: usize) -> Scan<'a> {
        Scan {
            at: self.at + len,
            ..self.clone()
        }
    }

    /// The end of the run of characters from `at` for which `keep` holds.
    fn run(&self, keep: impl Fn(char) -> bool) -> usize {
        self.rest().find(|c| !keep(c)).map_or(self.text.len(), |len| self.at + len)
    }

    fn to(&self, end: &str) -> usize {
        self.rest().find(end).map_or(self.text.len(), |len| self.at + len + end.len())
    }

    /// The end of a comment to the line end. A mark after the comment is no part of it.
    fn line_end(&self) -> usize {
        self.run(|c| c != '\n' && !marks::is_mark(c))
    }

    /// The end of the string from its mark at byte `open`.
    pub(super) fn quoted(&self, open: usize, quote: &Quote) -> usize {
        let value = quote.template.map(|template| template.open);
        let formats = quote.template.is_some_and(|template| template.formats);
        let mut at = open + quote.mark.len();
        while at < self.text.len() {
            let rest = &self.text[at..];
            if rest.starts_with(quote.mark) {
                return at + quote.mark.len();
            }
            at = match rest.chars().next() {
                // A `\\` does not escape the bracket of a value.
                Some('\\') if formats && rest[1..].starts_with('{') => at + 1,
                Some('\\') if quote.escapes => at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                Some('\n') if !quote.lines => return at,
                Some('{') if formats && rest.starts_with("{{") => at + 2,
                _ if value.is_some_and(|open| rest.starts_with(open)) => self.closing(at + value.map_or(0, str::len), formats),
                Some(c) => at + c.len_utf8(),
                None => at,
            };
        }
        self.text.len()
    }

    /// The end of the string that starts here with one of `quotes`, if it has its end.
    pub(super) fn closed(&self, quotes: &[Quote]) -> Option<usize> {
        let quote = quotes.iter().find(|quote| self.rest().starts_with(quote.mark))?;
        let end = self.quoted(self.at, quote);
        (end > self.at + quote.mark.len() && self.text[..end].ends_with(quote.mark)).then_some(end)
    }

    /// The end of the bracket group whose first byte after the open bracket is `at`.
    #[must_use]
    pub fn group(&self, at: usize) -> usize {
        self.closing(at, false)
    }

    /// The end of the format `:…}` of a value of an f-string, from the byte after its `:`.
    fn format(&self, at: usize) -> usize {
        let mut at = at;
        while let Some(c) = self.text[at..].chars().next() {
            at = match c {
                '{' => self.closing(at + 1, true),
                '}' => return at + 1,
                _ => at + c.len_utf8(),
            };
        }
        at
    }

    /// The end of a bracket group; `format` is true for a value of an f-string.
    fn closing(&self, at: usize, format: bool) -> usize {
        let mut scan = Scan::new(self.lang, self.text, at);
        let mut depth = 1_usize;
        while let Some((start, piece)) = scan.step() {
            let text = &self.text[start..scan.at];
            depth = match (piece, text) {
                (Piece::Punct, "(" | "[" | "{") => depth + 1,
                (Piece::Punct, ")" | "]" | "}") => depth - 1,
                // The format after the value of an f-string is text, with values in it.
                (Piece::Punct, ":") if format && depth == 1 => return self.format(scan.at),
                _ => depth,
            };
            if depth == 0 {
                return scan.at;
            }
        }
        self.text.len()
    }

    /// The byte range of each value inside the literal `lo..hi` of a template: the code between
    /// its `${` and `}` (Python: `{` and `}`).
    #[must_use]
    pub fn values(&self, (lo, hi): (usize, usize)) -> Vec<(usize, usize)> {
        let Some(template) = self.lang.template(&self.text[lo..hi]) else {
            return Vec::new();
        };
        let head = self.text[lo..hi].find(['"', '\'', '`']).map_or(hi, |at| lo + at);
        let mut values = Vec::new();
        let mut at = head + 1;
        while at < hi {
            let rest = &self.text[at..hi];
            at = match rest.chars().next() {
                Some('\\') if !(template.formats && rest[1..].starts_with('{')) => at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                Some('{') if template.formats && rest.starts_with("{{") => at + 2,
                _ if rest.starts_with(template.open) => {
                    let from = at + template.open.len();
                    let end = self.closing(from, template.formats).clamp(from, hi);
                    // A value with no `}` goes to the end of the literal.
                    let to = self.text[from..end].strip_suffix('}').map_or(end, |value| from + value.len());
                    values.push((from, to));
                    end
                }
                Some(c) => at + c.len_utf8(),
                None => hi,
            };
        }
        values
    }

    /// The end of the regular expression that starts here, if one does.
    fn regex(&self) -> Option<usize> {
        if !self.lang.has_regex() || !self.operand || !self.rest().starts_with('/') {
            return None;
        }
        let mut class = false;
        let mut escaped = false;
        let close = self.rest()[1..].char_indices().find_map(|(at, c)| {
            let stop = c == '\n' || (c == '/' && !class && !escaped);
            class = !escaped && (c == '[' || (class && c != ']'));
            escaped = !escaped && c == '\\';
            stop.then_some((at, c))
        });
        let (len, _) = close.filter(|(_, c)| *c == '/')?;
        Some(self.after(len + 2).run(char::is_alphanumeric))
    }

    fn comment(&self) -> Option<usize> {
        let rest = self.rest();
        let comments = self.lang.comments();
        if comments.block && rest.starts_with("/*") {
            return Some(self.to("*/"));
        }
        rest.starts_with(comments.line).then(|| self.line_end())
    }

    /// The next piece: its start and its class. `at` goes to its end.
    pub fn step(&mut self) -> Option<(usize, Piece)> {
        let start = self.at;
        let first = self.rest().chars().next()?;
        let word = |c: char| c.is_alphanumeric() || c == '_' || (c == '$' && self.lang.words().dollar);
        let (end, piece) = if let Some(end) = self.comment() {
            (end, Piece::Comment)
        } else if let Some(end) = self.lang.string(self).or_else(|| self.regex()) {
            (end, Piece::Literal)
        } else if marks::is_mark(first) {
            (start + first.len_utf8(), Piece::Mark)
        } else if first.is_whitespace() || (first == '\\' && self.rest()[1..].starts_with(['\n', '\r'])) {
            // A `\\` that joins two lines is one piece with the new line after it.
            let slash = usize::from(first == '\\');
            let rest = &self.text[start + slash..];
            (
                start + slash + rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len()),
                Piece::Space,
            )
        } else if word(first) {
            (self.run(word), Piece::Word)
        } else {
            (start + first.len_utf8(), Piece::Punct)
        };
        self.at = end;
        if !matches!(piece, Piece::Space | Piece::Comment) {
            let text = &self.text[start..end];
            self.operand = match piece {
                // The `/` after a `<` closes a tag.
                Piece::Punct => !matches!(text, ")" | "]" | "}" | "<"),
                Piece::Word => BEFORE_VALUE.contains(&text),
                Piece::Mark => true,
                _ => false,
            };
        }
        Some((start, piece))
    }
}
