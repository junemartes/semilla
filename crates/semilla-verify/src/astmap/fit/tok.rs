//! The tokens of a syntax fit (design 106.17, design 110.3): a word, a path, a group, a hole
//! (a parameter of a closure), and a local (a name that a closure binds).

use std::collections::BTreeSet;

use semilla_syntax::tt::{Delimiter, Spacing, TokenStream, TokenTree};

use super::Binds;

/// One token of a syntax fit: a word (a name, a mark, a literal), a path, a group with its
/// delimiter, a hole (a parameter of a closure), or a local (a name that a closure binds).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::astmap) enum Tok {
    Word(String),
    Path(Vec<String>),
    Group(char, Vec<Tok>),
    Hole(String),
    Local(String),
}

/// The words of the language that a pattern has and that bind no name.
const PATTERN_WORDS: &[&str] = &["mut", "ref", "box", "if", "let", "in", "true", "false", "_"];

/// [R110.3-3] The key of a local in the bindings: no name of a hole starts with `'`.
pub(super) fn local_key(name: &str) -> String {
    format!("'{name}")
}

/// [R110.3-1] The hole of a parameter pattern: `mut NAME`, `ref NAME`, and `ref mut NAME` are
/// the hole `NAME`.
pub(super) fn hole_name(pattern: &str) -> String {
    pattern
        .split_whitespace()
        .filter(|word| !matches!(*word, "mut" | "ref"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Tok {
    /// The tokens of a text: the marks of one operator are one word, and a name with `::`
    /// parts is one path. A name in `holes` is a hole, except after a `.` (a field or a method).
    pub(in crate::astmap) fn list(text: &str, holes: &BTreeSet<String>) -> Option<Vec<Tok>> {
        let stream: TokenStream = text.parse().ok()?;
        Some(Self::of(stream, holes))
    }

    fn of(stream: TokenStream, holes: &BTreeSet<String>) -> Vec<Tok> {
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
                TokenTree::Group(group) => Tok::Group(Self::delimiter(group.delimiter()), Self::of(group.stream(), holes)),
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
        Self::paths(out, holes)
    }

    fn delimiter(delimiter: Delimiter) -> char {
        match delimiter {
            Delimiter::Parenthesis => '(',
            Delimiter::Brace => '{',
            Delimiter::Bracket => '[',
            Delimiter::None => ' ',
        }
    }

    /// Folds `NAME :: NAME …` into one path, and makes the holes.
    fn paths(tokens: Vec<Tok>, holes: &BTreeSet<String>) -> Vec<Tok> {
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
                (Tok::Word(name), _) if holes.contains(&name) && !matches!(out.last(), Some(Tok::Word(mark)) if mark == ".") => {
                    out.push(Tok::Hole(name));
                }
                (token, _) => out.push(token),
            }
        }
        out
    }

    fn is_name(text: &str) -> bool {
        text.chars().next().is_some_and(|first| first.is_alphabetic() || first == '_')
    }

    /// The text of a list of tokens, to compare two bindings.
    pub(in crate::astmap) fn text(tokens: &[Tok]) -> String {
        tokens
            .iter()
            .map(|token| match token {
                Tok::Word(word) | Tok::Hole(word) | Tok::Local(word) => word.clone(),
                Tok::Path(segments) => segments.join("::"),
                Tok::Group(open, inner) => format!("{open}{}", Self::text(inner)),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// True for the word `word`.
    pub(super) fn is_word(&self, word: &str) -> bool {
        matches!(self, Tok::Word(own) if own == word)
    }

    /// [R110.3-3] The tokens of a closure body with each name that the closure binds as a local:
    /// a name after `let` (or `let mut`), and a name of the pattern of a `match` arm.
    pub(super) fn with_locals(tokens: Vec<Tok>) -> Vec<Tok> {
        let locals = Self::bound(&tokens);
        Self::localize(tokens, &locals)
    }

    /// [R110.3-3] The names that a list of tokens binds, at each depth of its groups.
    fn bound(tokens: &[Tok]) -> BTreeSet<String> {
        let lets = tokens.iter().enumerate().filter(|(_, token)| token.is_word("let")).flat_map(|(at, _)| {
            let rest = &tokens[at + 1..];
            let end = rest
                .iter()
                .position(|token| token.is_word("=") || token.is_word(":") || token.is_word(";"))
                .unwrap_or(rest.len());
            Self::pattern_names(&rest[..end])
        });
        let arms = Self::arm_patterns(tokens).into_iter().flat_map(Self::pattern_names);
        let inner = tokens.iter().flat_map(|token| match token {
            Tok::Group(_, inner) => Self::bound(inner),
            _ => BTreeSet::new(),
        });
        lets.chain(arms).chain(inner).collect()
    }

    /// The pattern of each `match` arm of a list of tokens: the tokens before each `=>`, back to
    /// the `,` that ends the arm before it, or to the block body of the arm before it.
    fn arm_patterns(tokens: &[Tok]) -> Vec<&[Tok]> {
        tokens
            .iter()
            .enumerate()
            .filter(|(_, token)| token.is_word("=>"))
            .map(|(arrow, _)| {
                let start = (0..arrow)
                    .rev()
                    .find(|at| tokens[*at].is_word(",") || (matches!(tokens[*at], Tok::Group('{', _)) && *at > 0 && tokens[at - 1].is_word("=>")))
                    .map_or(0, |at| at + 1);
                &tokens[start..arrow]
            })
            .collect()
    }

    /// The names that a pattern binds: each name that starts with a lower-case letter or `_`,
    /// that is no word of the language, and that no `(`, `{`, or `:` follows (a variant, a struct,
    /// or a field). A guard (`if …`) is no part of the pattern.
    fn pattern_names(pattern: &[Tok]) -> BTreeSet<String> {
        let end = pattern.iter().position(|token| token.is_word("if")).unwrap_or(pattern.len());
        let pattern = &pattern[..end];
        pattern
            .iter()
            .enumerate()
            .flat_map(|(at, token)| match token {
                Tok::Group(_, inner) => Self::pattern_names(inner),
                Tok::Word(name)
                    if name.starts_with(|first: char| first.is_lowercase() || first == '_')
                        && !PATTERN_WORDS.contains(&name.as_str())
                        && !matches!(pattern.get(at + 1), Some(Tok::Group('(' | '{', _)))
                        && !pattern.get(at + 1).is_some_and(|next| next.is_word(":")) =>
                {
                    BTreeSet::from([name.clone()])
                }
                _ => BTreeSet::new(),
            })
            .collect()
    }

    /// The tokens with each word of `locals` as a local, except after a `.` (a field or a method).
    fn localize(tokens: Vec<Tok>, locals: &BTreeSet<String>) -> Vec<Tok> {
        tokens.into_iter().fold(Vec::new(), |mut out, token| {
            let after_dot = matches!(out.last(), Some(Tok::Word(mark)) if mark == ".");
            out.push(match token {
                Tok::Word(name) if !after_dot && locals.contains(&name) => Tok::Local(name),
                Tok::Group(open, inner) => Tok::Group(open, Self::localize(inner, locals)),
                other => other,
            });
            out
        })
    }

    /// [R110.3-3] The bindings when a local binds the first token of the code: one name, the
    /// same name at each use, and a name that no other local binds.
    fn fit_local(name: &str, rest: &[Tok], code: &[Tok], binds: Binds) -> Option<Binds> {
        let (Tok::Word(word), tail) = code.split_first()? else {
            return None;
        };
        Self::is_name(word).then_some(())?;
        let key = local_key(name);
        match binds.get(&key) {
            Some(known) if known != word => return None,
            None if binds.iter().any(|(other, value)| other.starts_with('\'') && value == word) => return None,
            _ => {}
        }
        let mut next = binds;
        next.insert(key, word.clone());
        Self::fit(rest, tail, next)
    }

    /// True for a token that ends a value: a hole never binds over it.
    pub(in crate::astmap) fn separates(&self) -> bool {
        matches!(self, Tok::Word(word) if matches!(word.as_str(), "," | ";" | "=>"))
    }

    /// True when a token of the pattern names the token of the code. A path of the pattern
    /// (with the version) names a path of the code whose parts end it, after `crate`, `self`,
    /// `super`, or `Self`; pass B gives the definitions.
    fn names(&self, code: &Tok) -> bool {
        let own = |segments: &[String]| -> Vec<String> {
            let mut rest: Vec<String> = segments.to_vec();
            if rest.first().is_some_and(|first| matches!(first.as_str(), "before" | "after")) {
                rest.remove(0);
            }
            rest
        };
        match (self, code) {
            (Tok::Path(pattern), Tok::Path(segments)) => {
                let code_part: Vec<String> = segments
                    .iter()
                    .skip_while(|segment| matches!(segment.as_str(), "crate" | "self" | "super" | "Self"))
                    .cloned()
                    .collect();
                !code_part.is_empty() && own(pattern).ends_with(&code_part)
            }
            (Tok::Path(pattern), Tok::Word(word)) => own(pattern).last() == Some(word),
            (Tok::Word(a), Tok::Word(b)) => a == b,
            _ => false,
        }
    }

    /// The tokens inside an `unsafe` block at the start of a list, with the rest of the list.
    fn unsafe_block(tokens: &[Tok]) -> Option<Vec<Tok>> {
        match tokens {
            [Tok::Word(word), Tok::Group('{', inner), rest @ ..] if word == "unsafe" => Some(inner.iter().chain(rest).cloned().collect()),
            _ => None,
        }
    }

    /// [R106.18-1] True when the pattern fits a run of tokens of the code, at any depth of its
    /// groups.
    pub(in crate::astmap) fn fits_in(pattern: &[Tok], code: &[Tok]) -> bool {
        let here = (0..code.len()).any(|start| (start + 1..=code.len()).any(|end| Self::fit(pattern, &code[start..end], Binds::new()).is_some()));
        here || code
            .iter()
            .any(|token| matches!(token, Tok::Group(_, inner) if Self::fits_in(pattern, inner)))
    }

    /// [R106.17-1] The bindings of the holes when the pattern fits the code, with `binds` given.
    /// An `unsafe` block on one side only does not change the fit (as for the compiled code,
    /// R107.7-1).
    pub(in crate::astmap) fn fit(pattern: &[Tok], code: &[Tok], binds: Binds) -> Option<Binds> {
        let Some((first, rest)) = pattern.split_first() else {
            return code.is_empty().then_some(binds);
        };
        let marks = [pattern, code].map(|tokens| matches!(tokens.first(), Some(Tok::Word(word)) if word == "unsafe"));
        if marks[0] != marks[1] {
            // [R110.3-2] `unsafe { … }` on one side also fits a plain block `{ … }` of the other
            // side: the two are one block expression.
            return match (Self::unsafe_block(pattern), Self::unsafe_block(code)) {
                (Some(inner), _) => Self::fit(&inner, code, binds.clone()).or_else(|| Self::fit(&pattern[1..], code, binds)),
                (_, Some(inner)) => Self::fit(pattern, &inner, binds.clone()).or_else(|| Self::fit(pattern, &code[1..], binds)),
                _ => None,
            };
        }
        match first {
            Tok::Hole(name) => (1..=code.len()).take_while(|count| !code[count - 1].separates()).find_map(|count| {
                let text = Self::text(&code[..count]);
                if binds.get(name).is_some_and(|known| *known != text) {
                    return None;
                }
                let mut next = binds.clone();
                next.insert(name.clone(), text);
                Self::fit(rest, &code[count..], next)
            }),
            Tok::Local(name) => Self::fit_local(name, rest, code, binds),
            Tok::Group(open, inner) => match code.split_first() {
                Some((Tok::Group(other, inside), tail)) if open == other => {
                    Self::fit(inner, inside, binds).and_then(|binds| Self::fit(rest, tail, binds))
                }
                _ => None,
            },
            _ => {
                let (head, tail) = code.split_first()?;
                first.names(head).then_some(())?;
                Self::fit(rest, tail, binds)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Binds, Tok};

    /// The bindings of a closure body with the holes `holes` at the code `code`.
    fn fit(closure: &str, holes: &[&str], code: &str) -> Option<Binds> {
        let holes: BTreeSet<String> = holes.iter().map(ToString::to_string).collect();
        let pattern = Tok::with_locals(Tok::list(closure, &holes)?);
        Tok::fit(&pattern, &Tok::list(code, &BTreeSet::new())?, Binds::new())
    }

    #[test]
    fn a_local_of_a_closure_binds_one_name_of_the_code() {
        // [R110.3-3] The name of an arm binding and of a `let` is a local: another name of the
        // code fits, with the same name at each use.
        let arm = "match o { Some(v) => v, None => 0 }";
        assert!(fit(arm, &["o"], "match lookup(k) { Some(value) => value, None => 0 }").is_some());
        assert!(fit("{ let t = x + 1; t * 2 }", &["x"], "{ let tmp = a + 1; tmp * 2 }").is_some());
        // Negative: two uses of one local that bind two names, and two locals with one name.
        assert!(fit(arm, &["o"], "match o { Some(value) => other, None => 0 }").is_none());
        assert!(fit("{ let a = x; let b = x; a + b }", &["x"], "{ let n = y; let n = y; n + n }").is_none());
        // Negative: a local binds a name, never an expression.
        assert!(fit("{ let t = x; t }", &["x"], "{ let t = y; t + 1 }").is_none());
        // [R110.3-2] An `unsafe` block of the closure fits a plain block of the code.
        assert!(fit("unsafe { let t = r; t.get() }", &["r"], "{ let value = f(a); value.get() }").is_some());
        assert!(fit("unsafe { let t = r; t.get() }", &["r"], "{ let value = f(a); value.put() }").is_none());
        // A field and a method after `.` are no locals.
        assert!(fit("{ let len = x; x.len }", &["x"], "{ let n = y; y.size }").is_none());
    }
}
