//! The tokens of a text for the pair of types (design 103) and the sites of moved code (design
//! 106.18): a word (a name, a mark, a literal), a path, and a group. No fit of a pair of code
//! reads them (design 116).

use semilla_syntax::tt::{Delimiter, Spacing, TokenStream, TokenTree};

/// One token: a word (a name, a mark, a literal), a path, or a group with its delimiter.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::astmap) enum Tok {
    Word(String),
    Path(Vec<String>),
    Group(char, Vec<Tok>),
}

impl Tok {
    /// The tokens of a text: the marks of one operator are one word, and a name with `::`
    /// parts is one path.
    pub(in crate::astmap) fn list(text: &str) -> Option<Vec<Tok>> {
        let stream: TokenStream = text.parse().ok()?;
        Some(Self::of(stream))
    }

    fn of(stream: TokenStream) -> Vec<Tok> {
        let mut out: Vec<Tok> = Vec::new();
        let mut mark = String::new();
        for tree in stream {
            if let TokenTree::Punct(punct) = &tree {
                mark.push(punct.as_char());
                if punct.spacing() == Spacing::Alone {
                    out.push(Tok::Word(std::mem::take(&mut mark)));
                }
                continue;
            }
            if !mark.is_empty() {
                out.push(Tok::Word(std::mem::take(&mut mark)));
            }
            let next = match tree {
                TokenTree::Group(group) => Tok::Group(Self::delimiter(group.delimiter()), Self::of(group.stream())),
                TokenTree::Ident(ident) => Tok::Word(ident.to_string()),
                other => Tok::Word(other.to_string()),
            };
            out.push(next);
        }
        if !mark.is_empty() {
            out.push(Tok::Word(mark));
        }
        // A last comma of a group is no part of the code (the token text of a node drops it).
        if matches!(out.last(), Some(Tok::Word(mark)) if mark == ",") {
            out.pop();
        }
        Self::paths(out)
    }

    fn delimiter(delimiter: Delimiter) -> char {
        match delimiter {
            Delimiter::Parenthesis => '(',
            Delimiter::Brace => '{',
            Delimiter::Bracket => '[',
            Delimiter::None => ' ',
        }
    }

    /// Folds `NAME :: NAME …` into one path.
    fn paths(tokens: Vec<Tok>) -> Vec<Tok> {
        let mut out: Vec<Tok> = Vec::new();
        for token in tokens {
            let joins = matches!(out.as_slice(), [.., Tok::Path(_) | Tok::Word(_), Tok::Word(mark)] if mark == "::");
            match (token, joins) {
                (Tok::Word(name), true) if Self::is_name(&name) => {
                    out.pop();
                    let head = match out.pop() {
                        Some(Tok::Path(segments)) => segments,
                        Some(Tok::Word(first)) => vec![first],
                        _ => Vec::new(),
                    };
                    out.push(Tok::Path(head.into_iter().chain(std::iter::once(name)).collect()));
                }
                (token, _) => out.push(token),
            }
        }
        out
    }

    fn is_name(text: &str) -> bool {
        text.chars().next().is_some_and(|first| first.is_alphabetic() || first == '_')
    }

    /// The text of a list of tokens, to compare two lists.
    pub(in crate::astmap) fn text(tokens: &[Tok]) -> String {
        tokens
            .iter()
            .map(|token| match token {
                Tok::Word(word) => word.clone(),
                Tok::Path(segments) => segments.join("::"),
                Tok::Group(open, inner) => format!("{open}{}", Self::text(inner)),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}
