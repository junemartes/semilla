//! The macros of C and C++ that annotate a declaration (`class API_EXPORT A`, `int CDECL main()`,
//! `void f() REQUIRES(mutex);`) or that stand alone on a line (`BEGIN_NAMESPACE`).
//!
//! No grammar can read them with no run of the preprocessor: with one of them, it reads no class
//! and no function around it. So the grammar gets spaces in their place, and the tree keeps their
//! tokens. A wrong guess changes the shape of a tree and no token of it.

use super::super::Lang;
use super::super::scan::{Piece, Scan};
use super::CFamily;

/// The words before a name in capital letters that can be a type (`static HANDLE open()`).
const BEFORE_TYPE: &[&str] = &[
    "static",
    "const",
    "constexpr",
    "extern",
    "inline",
    "virtual",
    "volatile",
    "register",
    "typedef",
    "typename",
    "struct",
    "class",
    "enum",
    "union",
    "friend",
    "explicit",
    "return",
    "else",
    "new",
    "throw",
    "case",
    "goto",
    "public",
    "private",
    "protected",
    "operator",
    "delete",
    "using",
    "namespace",
];

struct Token<'a> {
    text: &'a str,
    at: usize,
    piece: Piece,
    /// True for the first token of its line.
    first: bool,
}

/// The tokens of a text with no spaces and no comments.
struct Tokens<'a>(Vec<Token<'a>>);

impl<'a> Tokens<'a> {
    fn new(lang: Lang, marked: &'a str) -> Tokens<'a> {
        let mut scan = Scan::new(lang, marked, 0);
        let mut all = Vec::new();
        let mut first = true;
        while let Some((at, piece)) = scan.step() {
            let text = &marked[at..scan.at];
            if matches!(piece, Piece::Space | Piece::Comment) {
                first |= text.contains('\n');
            } else {
                all.push(Token { text, at, piece, first });
                first = false;
            }
        }
        Tokens(all)
    }

    fn text(&self, i: usize) -> &'a str {
        self.0.get(i).map_or("", |token| token.text)
    }

    fn is_word(&self, i: usize) -> bool {
        self.0.get(i).is_some_and(|token| token.piece == Piece::Word)
    }

    /// True for a name in capital letters.
    fn is_macro(&self, i: usize) -> bool {
        let text = self.text(i);
        let capital = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        self.is_word(i) && text.len() > 2 && text.chars().all(capital) && text.starts_with(|c: char| !c.is_ascii_digit())
    }

    /// The token after the macro at `i` and its arguments.
    fn end(&self, i: usize) -> usize {
        if self.text(i + 1) != "(" {
            return i + 1;
        }
        let depths = (i + 1..self.0.len()).scan(0_usize, |depth, at| {
            *depth = match self.text(at) {
                "(" => *depth + 1,
                ")" => depth.saturating_sub(1),
                _ => *depth,
            };
            Some((at, *depth))
        });
        let mut depths = depths;
        depths.find(|(_, depth)| *depth == 0).map_or(self.0.len(), |(at, _)| at + 1)
    }

    /// The token before the brackets that end at `i`.
    fn before_brackets(&self, i: usize) -> Option<usize> {
        let mut depth = 0_usize;
        let open = (0..=i).rev().find(|at| {
            depth = match self.text(*at) {
                ")" => depth + 1,
                "(" => depth.saturating_sub(1),
                _ => depth,
            };
            depth == 0
        })?;
        open.checked_sub(1)
    }

    /// `class API A {`: a macro between the word of a class and its name.
    fn names_class(&self, i: usize, end: usize) -> bool {
        let word = i.checked_sub(1).is_some_and(|last| matches!(self.text(last), "class" | "struct" | "union" | "enum"));
        let base = self.text(end + 1) == ":" && self.text(end + 2) != ":";
        word && self.is_word(end) && (base || matches!(self.text(end + 1), "{" | "final"))
    }

    /// `int API main(`: a macro between the type of a function and its name.
    fn names_function(&self, i: usize) -> bool {
        let of_type = |last: usize| matches!(self.text(last), "*" | "&" | ">") || (self.is_word(last) && !BEFORE_TYPE.contains(&self.text(last)));
        i.checked_sub(1).is_some_and(of_type) && self.is_word(i + 1) && self.text(i + 2) == "("
    }

    /// `void f() API;`: a macro after the parameters of a declaration. The name of a declaration
    /// has a type before it, and the name of a call has none.
    fn follows_function(&self, i: usize, end: usize) -> bool {
        let words = (0..i).rev().find(|at| !matches!(self.text(*at), "const" | "override" | "noexcept" | "final"));
        let name = words.filter(|at| self.text(*at) == ")").and_then(|at| self.before_brackets(at));
        let typed = |name: usize| {
            let last = name.checked_sub(1)?;
            let word = self.is_word(last) && !matches!(self.text(last), "return" | "else" | "new" | "throw" | "case");
            Some(word || matches!(self.text(last), "*" | "&" | ">" | ":"))
        };
        name.filter(|name| self.is_word(*name)).and_then(typed) == Some(true) && (matches!(self.text(end), ";" | "{") || self.is_macro(end))
    }

    /// `BEGIN_NAMESPACE`: a macro on a line of its own, where a declaration can start.
    fn stands_alone(&self, i: usize, end: usize) -> bool {
        let first = |at: usize| self.0.get(at).is_none_or(|token| token.first || token.piece == Piece::Mark);
        let start = i.checked_sub(1).is_none_or(|last| matches!(self.text(last), ";" | "}" | "{") || self.0[last].piece == Piece::Mark);
        let next = self.is_word(end) || matches!(self.text(end), "#" | "" | "}" | "~" | "[");
        let member = self.text(i.saturating_sub(1)) == "{" && self.text(end) == "}";
        self.text(i).contains('_') && first(i) && first(end) && start && next && !member
    }
}

impl CFamily {
    /// The code `code` of a marked text with spaces in the place of each macro that the grammar
    /// cannot read. Each byte keeps its place.
    pub(super) fn with_no_macros(lang: Lang, marked: &str, code: &str) -> String {
        let tokens = Tokens::new(lang, marked);
        let skipped = (0..tokens.0.len()).filter(|i| tokens.is_macro(*i)).filter_map(|i| {
            let end = tokens.end(i);
            let skip = tokens.names_class(i, end) || tokens.names_function(i) || tokens.follows_function(i, end) || tokens.stands_alone(i, end);
            let end = if tokens.names_function(i) { i } else { end - 1 };
            let last = &tokens.0[end];
            skip.then(|| tokens.0[i].at..last.at + last.text.len())
        });
        skipped.fold(code.to_string(), |mut code, range| {
            let blank: String = code[range.clone()]
                .chars()
                .map(|c| if c == '\n' { "\n".to_string() } else { " ".repeat(c.len_utf8()) })
                .collect();
            code.replace_range(range, &blank);
            code
        })
    }
}
