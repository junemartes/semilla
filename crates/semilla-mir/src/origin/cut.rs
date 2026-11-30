//! The text of each region from the marked text of the printer (design 117).
//!
//! The lexer of the compiler (`rustc_lexer`) splits the marked text into tokens. A mark is a
//! block comment token with the form `/*<N*/` or `/*N>*/`. A comment in a string literal is a
//! part of the literal token, so it is never a mark.

use rustc_lexer::{FrontmatterAllowed, TokenKind};
use sha2::{Digest, Sha256};

/// One token of the marked text.
struct Token {
    start: usize,
    end: usize,
    /// True for a mark and for white space: the digest skips them.
    skip: bool,
}

/// The marked text, with its tokens and the place of each mark.
pub(super) struct Marked {
    text: String,
    tokens: Vec<Token>,
    /// The token range of the mark before each node.
    before: Vec<Option<(usize, usize)>>,
    /// The token range of the mark after each node.
    after: Vec<Option<(usize, usize)>>,
}

/// A mark: the index of its node, and true for the mark before the node.
fn mark(comment: &str) -> Option<(usize, bool)> {
    let inner = comment.strip_prefix("/*")?.strip_suffix("*/")?;
    inner.strip_prefix('<').map_or_else(
        || inner.strip_suffix('>').and_then(|number| Some((number.parse().ok()?, false))),
        |number| Some((number.parse().ok()?, true)),
    )
}

impl Marked {
    pub(super) fn new(text: String, nodes: usize) -> Self {
        let mut marked = Marked {
            text,
            tokens: Vec::new(),
            before: vec![None; nodes],
            after: vec![None; nodes],
        };
        let kinds: Vec<(usize, usize, TokenKind)> = rustc_lexer::tokenize(&marked.text, FrontmatterAllowed::No)
            .scan(0usize, |start, token| {
                let end = *start + token.len as usize;
                let found = (*start, end, token.kind);
                *start = end;
                Some(found)
            })
            .collect();
        for (start, end, kind) in kinds {
            marked.add(start, end, kind);
        }
        marked
    }

    fn add(&mut self, start: usize, end: usize, kind: TokenKind) {
        let found = matches!(
            kind,
            TokenKind::BlockComment {
                doc_style: None,
                terminated: true
            }
        )
        .then(|| mark(&self.text[start..end]))
        .flatten()
        .filter(|(node, _)| *node < self.before.len());
        if let Some((node, before)) = found {
            let slot = if before { &mut self.before[node] } else { &mut self.after[node] };
            *slot = Some((start, end));
        }
        self.tokens.push(Token {
            start,
            end,
            skip: found.is_some() || matches!(kind, TokenKind::Whitespace),
        });
    }

    /// The marked text of a node and the digest of its tokens with no mark. `None`: the text
    /// has no mark before or after the node.
    pub(super) fn node(&self, node: usize) -> Option<(String, String)> {
        let (_, start) = self.before[node]?;
        let (end, _) = self.after[node]?;
        let text = self.text.get(start..end)?.trim().to_string();
        let first = self.tokens.partition_point(|token| token.start < start);
        let last = self.tokens.partition_point(|token| token.end <= end);
        let words: Vec<&str> = self.tokens[first..last]
            .iter()
            .filter(|token| !token.skip)
            .map(|token| &self.text[token.start..token.end])
            .collect();
        let digest = crate::cast::hex(&Sha256::digest(words.join(" ").as_bytes())[..16]);
        Some((text, digest))
    }
}
