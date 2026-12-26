//! The tokens of one line of Rust, with each bracket pair as one group.
//!
//! A line can be a part of a longer construct, so a token can have no end on the line. Then
//! each of its characters is a token. The tokens with their spaces give the text of the line
//! again, except where the line has more than one space in a row.

use super::text::WordChar;

/// A token, and if the line has white space before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Token<'a> {
    pub(super) text: &'a str,
    pub(super) spaced: bool,
}

/// A bracket pair and all that is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Group<'a> {
    pub(super) open: Token<'a>,
    pub(super) items: Vec<Part<'a>>,
    pub(super) close: Token<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Part<'a> {
    Token(Token<'a>),
    Group(Group<'a>),
}

impl<'a> Token<'a> {
    const OPERATORS: [&'static str; 19] = [
        "::", "->", "=>", "&&", "||", "==", "!=", "<=", ">=", "..=", "..", "-=", "+=", "*=", "/=", "%=", "^=", "&=", "|=",
    ];

    /// The tokens of a line.
    fn of(line: &'a str) -> Vec<Token<'a>> {
        let mut rest = line;
        std::iter::from_fn(|| {
            let start = rest.trim_start();
            let size = Self::size(start)?;
            let (text, after) = start.split_at(size);
            let spaced = start.len() < rest.len();
            rest = after;
            Some(Token { text, spaced })
        })
        .collect()
    }

    /// The bytes of the first token of a text.
    fn size(text: &str) -> Option<usize> {
        let first = text.chars().next()?;
        let found = match first {
            '/' if text.starts_with("//") => Some(text.len()),
            'r' if text.starts_with("r#") => Self::raw_string(text),
            'b' if text.starts_with("b\"") => Self::string(&text[1..]).map(|size| size + 1),
            '"' => Self::string(text),
            '\'' => Self::lifetime(text).or_else(|| Self::character(text)),
            _ => None,
        };
        let operator = || Self::OPERATORS.iter().find(|sign| text.starts_with(**sign)).map(|sign| sign.len());
        Some(found.or_else(|| Self::name(text, first)).or_else(operator).unwrap_or(first.len_utf8()))
    }

    /// `r#"…"#`. The first quote with a `#` after it ends the string.
    fn raw_string(text: &str) -> Option<usize> {
        let hashes = |from: usize| text[from..].len() - text[from..].trim_start_matches('#').len();
        let open = 1 + hashes(1);
        let body = text[open..].strip_prefix('"')?;
        let quote = open + 1 + body.find("\"#")?;
        Some(quote + 1 + hashes(quote + 1))
    }

    /// The text to the first `"` with no `\` before it.
    fn string(text: &str) -> Option<usize> {
        let mut escaped = false;
        text.char_indices()
            .skip(1)
            .find(|&(_, ch)| {
                let ends = ch == '"' && !escaped;
                escaped = ch == '\\' && !escaped;
                ends
            })
            .map(|(at, _)| at + 1)
    }

    /// `'a`, but not `'a'`. A longer name with a quote after it gives its last character away.
    fn lifetime(text: &str) -> Option<usize> {
        let size = Self::ascii_name(&text[1..])?;
        match (text[1 + size..].starts_with('\''), size) {
            (false, _) => Some(1 + size),
            (true, 1) => None,
            (true, _) => Some(size),
        }
    }

    /// `'x'` or `'\n'`.
    fn character(text: &str) -> Option<usize> {
        let mut chars = text.char_indices().skip(1);
        let last = match chars.next()?.1 {
            '\'' => return None,
            '\\' => chars.next().and_then(|_| chars.next()),
            _ => chars.next(),
        };
        last.filter(|&(_, ch)| ch == '\'').map(|(at, _)| at + 1)
    }

    /// The bytes of a name with only ASCII characters.
    fn ascii_name(text: &str) -> Option<usize> {
        let part = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
        let named = text.starts_with(|ch: char| part(ch) && !ch.is_ascii_digit());
        named.then(|| text.find(|ch| !part(ch)).unwrap_or(text.len()))
    }

    /// A name, a number, `pub(crate)`, or the name of a macro with its `!`.
    fn name(text: &str, first: char) -> Option<usize> {
        if first.is_ascii_digit() {
            return Some(text.find(|ch: char| !ch.in_word()).unwrap_or(text.len()));
        }
        let size = Self::ascii_name(text)?;
        let after = &text[size..];
        let is_macro = ["!(", "![", "!{"].iter().any(|sign| after.starts_with(sign));
        Some(Self::visibility(text).unwrap_or(size + usize::from(is_macro)))
    }

    /// `pub(crate)`, `pub(super)`, `pub(self)`, or `pub(in a::b)`.
    fn visibility(text: &str) -> Option<usize> {
        let place = text.strip_prefix("pub(")?.split_once(')')?.0;
        let path = |place: &str| !place.is_empty() && place.chars().all(|ch| ch.in_word() || ch == ':');
        let known = matches!(place, "crate" | "super" | "self") || place.strip_prefix("in ").is_some_and(path);
        known.then_some("pub(".len() + place.len() + 1)
    }

    /// The bracket that ends a group.
    fn closing(self) -> Option<&'static str> {
        match self.text {
            "(" => Some(")"),
            "[" => Some("]"),
            "{" => Some("}"),
            _ => None,
        }
    }
}

/// The groups that are open at a place of the line. The first one is the line itself.
struct Open<'a> {
    line: Vec<Part<'a>>,
    groups: Vec<(Token<'a>, Vec<Part<'a>>)>,
}

impl<'a> Open<'a> {
    fn top(&mut self) -> &mut Vec<Part<'a>> {
        self.groups.last_mut().map_or(&mut self.line, |(_, items)| items)
    }

    fn add(mut self, token: Token<'a>) -> Self {
        let closes = self.groups.pop_if(|(open, _)| open.closing() == Some(token.text));
        if let Some((open, items)) = closes {
            self.top().push(Part::Group(Group { open, items, close: token }));
        } else if token.closing().is_some() {
            self.groups.push((token, Vec::new()));
        } else {
            self.top().push(Part::Token(token));
        }
        self
    }

    /// The parts of the line. A bracket with no partner is a token.
    fn end(self) -> Vec<Part<'a>> {
        let groups = self
            .groups
            .into_iter()
            .flat_map(|(open, items)| std::iter::once(Part::Token(open)).chain(items));
        self.line.into_iter().chain(groups).collect()
    }
}

impl<'a> Part<'a> {
    pub(super) fn of(line: &'a str) -> Vec<Part<'a>> {
        let open = Open {
            line: Vec::new(),
            groups: Vec::new(),
        };
        Token::of(line).into_iter().fold(open, Open::add).end()
    }

    pub(super) fn spaced(&self) -> bool {
        match self {
            Part::Token(token) => token.spaced,
            Part::Group(group) => group.open.spaced,
        }
    }

    /// The text of a token. A group has none.
    pub(super) fn token(&self) -> Option<&'a str> {
        match self {
            Part::Token(token) => Some(token.text),
            Part::Group(_) => None,
        }
    }

    pub(super) fn is(&self, text: &str) -> bool {
        self.token() == Some(text)
    }

    /// A bracket that the line does not close.
    pub(super) fn hangs(&self) -> bool {
        matches!(self, Part::Token(token) if token.closing().is_some())
    }

    /// The group, if it is not empty.
    pub(super) fn group(&self) -> Option<&Group<'a>> {
        match self {
            Part::Group(group) if !group.items.is_empty() => Some(group),
            _ => None,
        }
    }
}

/// The text of some parts, with one space at each white space.
pub(super) trait Flat {
    /// The text with no space at its start.
    fn flat(&self) -> String;
    /// The text with the space before its first part.
    fn flat_after(&self) -> String;
}

impl Flat for [Part<'_>] {
    fn flat(&self) -> String {
        let text = self.flat_after();
        if self.first().is_some_and(Part::spaced) {
            text[1..].to_string()
        } else {
            text
        }
    }

    fn flat_after(&self) -> String {
        self.iter().fold(String::new(), |mut text, part| {
            part.write(&mut text);
            text
        })
    }
}

impl Token<'_> {
    fn write(self, out: &mut String) {
        out.extend(self.spaced.then_some(' '));
        out.push_str(self.text);
    }
}

impl Part<'_> {
    fn write(&self, out: &mut String) {
        match self {
            Part::Token(token) => token.write(out),
            Part::Group(group) => {
                group.open.write(out);
                group.items.iter().for_each(|part| part.write(out));
                group.close.write(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Flat, Part, Token};

    fn tokens(line: &str) -> Vec<&str> {
        Token::of(line).into_iter().map(|token| token.text).collect()
    }

    #[test]
    fn a_literal_is_one_token() {
        assert_eq!(
            tokens(r##"f(r#"a "b" c"#, b"\"x", 'c', '\n')"##),
            ["f", "(", r##"r#"a "b" c"#"##, ",", r#"b"\"x""#, ",", "'c'", ",", r"'\n'", ")"]
        );
    }

    #[test]
    fn a_literal_with_no_end_on_the_line_is_not_one_token() {
        assert_eq!(tokens(r#"a "b c"#), ["a", "\"", "b", "c"]);
        assert_eq!(tokens("don't"), ["don", "'t"]);
    }

    #[test]
    fn a_macro_name_has_its_sign_and_a_visibility_is_one_token() {
        assert_eq!(tokens("pub(in a::b) x: vec![1]"), ["pub(in a::b)", "x", ":", "vec!", "[", "1", "]"]);
        assert_eq!(tokens("a != b"), ["a", "!=", "b"]);
    }

    #[test]
    fn a_bracket_with_no_partner_is_a_token() {
        let parts = Part::of("a(b[c], {");
        assert!(parts[1].hangs());
        assert_eq!(
            parts.iter().filter_map(Part::group).map(|group| group.items.flat()).collect::<Vec<_>>(),
            ["c"]
        );
        assert_eq!(parts.flat(), "a(b[c], {");
    }
}
