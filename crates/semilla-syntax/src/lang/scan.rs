//! A scan of the tokens of a JavaScript, TypeScript, or Python text with no tree: the ends of
//! the strings and the comments, and the brackets. It reads text that no grammar parses alone:
//! the code of an intent file, where a hole `$x` stands for code.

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

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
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

    /// The end of the quoted text from `at`, where `quote` opens it at `open`.
    fn quoted(&self, open: usize, quote: &str, (raw, holes): (bool, Option<&str>)) -> usize {
        let one_line = quote.len() == 1 && quote != "`";
        let mut at = open + quote.len();
        while at < self.text.len() {
            let rest = &self.text[at..];
            if rest.starts_with(quote) {
                return at + quote.len();
            }
            at = match rest.chars().next() {
                // A `\\` does not escape the bracket of a value.
                Some('\\') if holes == Some("{") && rest[1..].starts_with('{') => at + 1,
                Some('\\') => at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                Some('\n') if one_line && !raw => return at,
                Some('{') if holes == Some("{") && rest.starts_with("{{") => at + 2,
                _ if holes.is_some_and(|hole| rest.starts_with(hole)) => self.closing(at + holes.map_or(0, str::len), holes == Some("{")),
                Some(c) => at + c.len_utf8(),
                None => at,
            };
        }
        self.text.len()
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

    /// The end of the string literal that starts here, if one does.
    fn string(&self) -> Option<usize> {
        let rest = self.rest();
        if self.lang == Lang::Rust {
            return self.rust_literal();
        }
        if self.lang != Lang::Python {
            let quote = ["\"", "'", "`"].into_iter().find(|quote| rest.starts_with(quote))?;
            let end = self.quoted(self.at, quote, (false, (quote == "`").then_some("${")));
            // A quote with no end on its line is text of a JSX element (`Don't`).
            return (end > self.at + 1 && self.text[..end].ends_with(quote)).then_some(end);
        }
        let head = rest.find(|c: char| !c.is_ascii_alphabetic()).filter(|len| *len <= 2)?;
        let prefix = rest[..head].to_ascii_lowercase();
        if !matches!(
            prefix.as_str(),
            "" | "r" | "u" | "b" | "f" | "t" | "br" | "rb" | "fr" | "rf" | "tr" | "rt"
        ) {
            return None;
        }
        let quote = ["\"\"\"", "'''", "\"", "'"].into_iter().find(|quote| rest[head..].starts_with(quote))?;
        let holes = prefix.contains(['f', 't']).then_some("{");
        Some(self.quoted(self.at + head, quote, (false, holes)))
    }

    /// The end of the Rust string or character that starts here, if one does. A `'` with no
    /// `'` after one character starts a lifetime.
    fn rust_literal(&self) -> Option<usize> {
        let rest = self.rest();
        let prefix = rest.find(|c| !matches!(c, 'b' | 'c' | 'r')).filter(|len| *len <= 2)?;
        let hashes = rest[prefix..].len() - rest[prefix..].trim_start_matches('#').len();
        let open = self.at + prefix + hashes;
        let raw = rest[..prefix].contains('r');
        if raw && self.text[open..].starts_with('"') {
            let close = format!("\"{}", "#".repeat(hashes));
            return Some(
                self.text[open + 1..]
                    .find(&close)
                    .map_or(self.text.len(), |at| open + 1 + at + close.len()),
            );
        }
        if hashes == 0 && self.text[open..].starts_with('"') {
            return Some(self.quoted(open, "\"", (true, None)));
        }
        let mut chars = self.text[open..].strip_prefix('\'').filter(|_| hashes == 0)?.chars();
        let first = chars.next()?;
        (first == '\\' || chars.next() == Some('\'')).then(|| self.quoted(open, "'", (false, None)))
    }

    /// The byte range of each value inside the literal `lo..hi` of a template: the code between
    /// its `${` and `}` (Python: `{` and `}`).
    #[must_use]
    pub fn values(&self, (lo, hi): (usize, usize)) -> Vec<(usize, usize)> {
        let head = self.text[lo..hi].find(['"', '\'', '`']).map_or(hi, |at| lo + at);
        let python = self.lang == Lang::Python;
        let template = if python {
            self.text[lo..head].to_ascii_lowercase().contains(['f', 't'])
        } else {
            self.text[lo..hi].starts_with('`')
        };
        let open = if python { "{" } else { "${" };
        let mut values = Vec::new();
        let mut at = head + 1;
        while template && at < hi {
            let rest = &self.text[at..hi];
            at = match rest.chars().next() {
                Some('\\') if !(python && rest[1..].starts_with('{')) => at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                Some('{') if python && rest.starts_with("{{") => at + 2,
                _ if rest.starts_with(open) => {
                    let from = at + open.len();
                    let end = self.closing(from, python).clamp(from, hi);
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
        if !self.lang.is_js() || !self.operand || !self.rest().starts_with('/') {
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
        let flags = Scan {
            at: self.at + len + 2,
            ..self.clone()
        };
        Some(flags.run(char::is_alphanumeric))
    }

    fn comment(&self) -> Option<usize> {
        let rest = self.rest();
        if self.lang != Lang::Python && rest.starts_with("/*") {
            return Some(self.to("*/"));
        }
        rest.starts_with(self.lang.line_comment()).then(|| self.line_end())
    }

    /// The next piece: its start and its class. `at` goes to its end.
    pub fn step(&mut self) -> Option<(usize, Piece)> {
        let start = self.at;
        let first = self.rest().chars().next()?;
        let word = |c: char| c.is_alphanumeric() || c == '_' || (c == '$' && self.lang.is_js());
        let (end, piece) = if let Some(end) = self.comment() {
            (end, Piece::Comment)
        } else if let Some(end) = self.string().or_else(|| self.regex()) {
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
