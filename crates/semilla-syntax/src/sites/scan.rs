//! The token scan of the places: the tokens of a text, and the open groups and the waits
//! of the scan.

use super::{Frame, Kind, ROOT, Token, Wait, keyword};

/// The tokens of a text with no comments.
pub(super) struct Lexed<'t> {
    pub(super) tokens: Vec<Token<'t>>,
}

impl<'t> Lexed<'t> {
    /// The text of the word at `index`.
    pub(super) fn word(&self, index: Option<usize>) -> Option<&'t str> {
        index
            .and_then(|index| self.tokens.get(index))
            .filter(|token| token.kind == Kind::Word)
            .map(|token| token.text)
    }

    /// True if the token at `index` is the punctuation `text`.
    pub(super) fn punct(&self, index: Option<usize>, text: &str) -> bool {
        index
            .and_then(|index| self.tokens.get(index))
            .is_some_and(|token| token.kind == Kind::Punct && token.text == text)
    }

    /// The segments of the path before the token `index` (`a :: b ::` gives `a::b`). `None`:
    /// the text before `::` is not a plain path (`<T as Tr> ::`, `Vec :: <u8> ::`).
    pub(super) fn qualifier(&self, index: usize) -> Option<String> {
        let mut segments: Vec<&str> = Vec::new();
        let mut at = index;
        while self.punct(at.checked_sub(1), "::") {
            match at.checked_sub(2).map(|before| self.tokens[before]) {
                Some(token) if token.kind == Kind::Word => segments.push(token.text),
                Some(token) if token.kind == Kind::Punct && token.text == ">" => return None,
                _ => {
                    segments.push(ROOT);
                    break;
                }
            }
            at -= 2;
        }
        segments.reverse();
        Some(segments.join("::"))
    }
}

/// The path of a name in a group of a `use` line: the prefix of the group and the qualifier.
pub(super) fn joined(outer: &str, inner: &str) -> String {
    if outer.is_empty() || inner.is_empty() {
        format!("{outer}{inner}")
    } else {
        format!("{outer}::{inner}")
    }
}

/// The open groups and the waits of the scan.
#[derive(Default)]
pub(super) struct Nesting {
    pub(super) stack: Vec<Frame>,
    waits: Vec<(usize, Wait)>,
    /// A `use` line: the depth of its start, and the prefix of each open group.
    pub(super) use_line: Option<(usize, Vec<String>)>,
}

impl Nesting {
    /// The wait at the depth of the open groups.
    fn wait_here(&self) -> Option<Wait> {
        let depth = self.stack.len();
        self.waits.last().copied().filter(|(at, _)| *at == depth).map(|(_, wait)| wait)
    }

    /// Reads the punctuation token at `index`: a group opens or closes, a wait ends.
    pub(super) fn punct(&mut self, lexed: &Lexed<'_>, index: usize, token: &Token<'_>) {
        let before = index.checked_sub(1);
        let depth = self.stack.len();
        match token.text {
            "{" | "(" | "[" => {
                let inherited = self.stack.last().is_some_and(|frame| frame.opaque);
                // `name ! (…)`: the input of a macro call. `macro_rules ! name { … }`: rules.
                let call = lexed.punct(before, "!").then(|| lexed.word(index.checked_sub(2))).flatten();
                let rules = lexed.punct(index.checked_sub(2), "!") && lexed.word(index.checked_sub(3)) == Some("macro_rules");
                let opaque = inherited || rules || call.is_some_and(|name| !semilla_core::names::has_expressions(name));
                if token.text == "{"
                    && !opaque
                    && call.is_none()
                    && let Some((_, prefixes)) = self.use_line.as_mut()
                {
                    // A group of a `use` line: the names of the group follow its prefix.
                    let outer = prefixes.last().cloned().unwrap_or_default();
                    let inner = lexed.qualifier(index).unwrap_or_default();
                    prefixes.push(joined(&outer, &inner));
                    self.stack.push(Frame {
                        literal: false,
                        owner: None,
                        opaque,
                    });
                    return;
                }
                let mut literal = false;
                if token.text == "{" && call.is_none() {
                    let named = lexed.word(before).is_some_and(|word| !keyword(word) || word == "Self") || lexed.punct(before, ">");
                    literal = match self.wait_here() {
                        Some(Wait::Pattern) | None => named,
                        Some(Wait::Condition | Wait::Header) => {
                            self.waits.pop();
                            false
                        }
                    };
                }
                // The path of the literal: the word before `{` with its qualifier.
                let owner = match (literal, before, lexed.word(before)) {
                    (true, Some(at), Some(last)) => lexed
                        .qualifier(at)
                        .map(|path| if path.is_empty() { last.to_string() } else { format!("{path}::{last}") }),
                    _ => None,
                };
                self.stack.push(Frame { literal, owner, opaque });
            }
            "}" | ")" | "]" => {
                self.stack.pop();
                self.waits.retain(|(at, _)| *at <= self.stack.len());
                if token.text == "}"
                    && let Some((_, prefixes)) = self.use_line.as_mut()
                    && prefixes.len() > 1
                {
                    prefixes.pop();
                }
            }
            ";" => {
                self.waits.retain(|(at, _)| *at < depth);
                if self.use_line.as_ref().is_some_and(|(at, _)| *at == depth) {
                    self.use_line = None;
                }
            }
            "=" if self.wait_here() == Some(Wait::Pattern) => self.waits.last_mut().unwrap().1 = Wait::Condition,
            // The guard of a match arm ends at `=>`.
            "=>" if self.wait_here() == Some(Wait::Condition) => {
                self.waits.pop();
            }
            _ => {}
        }
    }

    /// Reads the word token at `index`: a keyword starts a wait or a `use` line.
    pub(super) fn word(&mut self, lexed: &Lexed<'_>, index: usize, token: &Token<'_>, opaque: bool) {
        match token.text {
            "if" | "while" | "match" => self.waits.push((self.stack.len(), Wait::Condition)),
            // `impl Trait for Type` and `for <'a>` are not loops.
            "for" if self.wait_here() != Some(Wait::Header) && !lexed.punct(Some(index + 1), "<") => {
                self.waits.push((self.stack.len(), Wait::Pattern));
            }
            "let" if self.wait_here() == Some(Wait::Condition) => self.waits.last_mut().unwrap().1 = Wait::Pattern,
            "in" if self.wait_here() == Some(Wait::Pattern) => self.waits.last_mut().unwrap().1 = Wait::Condition,
            "fn" | "impl" | "trait" | "struct" | "enum" | "mod" | "union"
                if !opaque && lexed.word(Some(index + 1)).is_some() || token.text == "impl" =>
            {
                self.waits.push((self.stack.len(), Wait::Header));
            }
            "use" if !opaque && self.use_line.is_none() => self.use_line = Some((self.stack.len(), vec![String::new()])),
            _ => {}
        }
    }
}
