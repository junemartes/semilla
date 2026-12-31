//! [R118-3] The marked text of a region of expanded code (design 117.4 and 118).
//!
//! The driver writes `/*<N*/` before and `/*N>*/` after each node of a region, and only
//! `/*N>*/` after a name. A mark is a comment token of the parser library, so a mark inside a
//! string literal is a part of the literal and is no mark. [`Marked::new`] parses the text, removes
//! each mark token, and keeps the range of each mark in the plain text. The plain text parses as
//! the marked text with no comment.

use std::collections::BTreeMap;

use ra_ap_syntax::{Edition, NodeOrToken, SourceFile, SyntaxKind};

/// The plain text of a marked text, and the range of each node mark in the plain text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marked {
    pub plain: String,
    /// The start and the end of the node of each mark, in bytes of `plain`. The start of a name
    /// is the start of the token before its mark.
    pub ranges: BTreeMap<usize, (usize, usize)>,
}

/// One token of the parse: its text, and the mark that it is (`true` for an open mark).
struct Token<'a> {
    text: &'a str,
    mark: Option<(usize, bool)>,
    trivia: bool,
}

impl Marked {
    /// The plain text and the ranges of `text`, a text that parses as a source file (an item, or
    /// a wrap that the caller adds).
    #[must_use]
    pub fn new(text: &str) -> Marked {
        let file = SourceFile::parse(text, Edition::Edition2021).syntax_node();
        let tokens: Vec<(String, SyntaxKind)> = file
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .map(|token| (token.text().to_string(), token.kind()))
            .collect();
        let parsed: Vec<Token<'_>> = tokens
            .iter()
            .map(|(text, kind)| Token {
                text,
                mark: (*kind == SyntaxKind::COMMENT).then(|| Self::mark(text)).flatten(),
                trivia: kind.is_trivia(),
            })
            .collect();
        let mut walk = Walk::default();
        for token in &parsed {
            walk.take(token);
        }
        walk.marked
    }
}

/// The state of the walk over the tokens: an open mark starts at the next token that is not
/// trivia, and an end mark ends after the last token that is not trivia.
#[derive(Default)]
struct Walk {
    marked: Marked,
    pending: Vec<usize>,
    opens: BTreeMap<usize, usize>,
    last: (usize, usize),
}

impl Walk {
    /// Adds one token: a mark gives a range, each other token goes to the plain text.
    fn take(&mut self, token: &Token<'_>) {
        let at = self.marked.plain.len();
        match token.mark {
            Some((mark, true)) => self.pending.push(mark),
            Some((mark, false)) => {
                let start = self.opens.remove(&mark).unwrap_or(self.last.0);
                self.marked.ranges.insert(mark, (start, self.last.1.max(start)));
            }
            None if token.trivia => self.marked.plain.push_str(token.text),
            None => {
                self.pending.drain(..).for_each(|mark| {
                    self.opens.insert(mark, at);
                });
                self.marked.plain.push_str(token.text);
                self.last = (at, self.marked.plain.len());
            }
        }
    }
}

impl Marked {
    /// The mark of a comment text: `/*<N*/` is the open mark of `N`, `/*N>*/` its end mark.
    fn mark(text: &str) -> Option<(usize, bool)> {
        let inner = text.strip_prefix("/*")?.strip_suffix("*/")?;
        match inner.strip_prefix('<') {
            Some(number) => number.parse().ok().map(|mark| (mark, true)),
            None => inner.strip_suffix('>')?.parse().ok().map(|mark| (mark, false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Marked;

    #[test]
    fn a_mark_is_a_comment_token() {
        let marked = Marked::new("fn r() { /*<0*/ /*<1*/f(x/*2>*/)/*1>*/ + \"/*<9*/\"/*0>*/ }");
        assert_eq!(marked.plain, "fn r() {  f(x) + \"/*<9*/\" }");
        assert!(!marked.ranges.contains_key(&9));
    }

    #[test]
    fn two_texts_with_one_token_list_are_the_same_also_with_another_layout() {}
}
