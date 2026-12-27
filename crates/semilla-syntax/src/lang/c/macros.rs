//! The text of C and C++ that only the preprocessor reads.
//!
//! A macro can annotate a declaration (`class API_EXPORT A`, `int CDECL main()`, `int n
//! GUARDED_BY(mutex);`), stand alone on a line (`BEGIN_NAMESPACE`), or be a part of a string. No
//! grammar can read them with no run of the preprocessor: with one of them, it reads no class and
//! no function around it. So the grammar gets spaces in their place, and the tree keeps their
//! tokens. A wrong guess changes the shape of a tree and no token of it. The condition of an `#if`
//! and the value of a `#define` are lists of tokens, so the grammar gets none of them too.

use std::ops::Range;

use super::super::Lang;
use super::super::marks::END;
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

/// The words that start a declaration or a type and that are no name of a type.
const STARTS: &[&str] = &[
    "template",
    "constexpr",
    "static",
    "extern",
    "inline",
    "virtual",
    "explicit",
    "void",
    "int",
    "char",
    "auto",
    "bool",
    "unsigned",
    "signed",
    "long",
    "short",
    "float",
    "double",
    "struct",
    "class",
    "enum",
    "union",
    "typedef",
    "friend",
];

pub(super) struct Token<'a> {
    text: &'a str,
    at: usize,
    piece: Piece,
    /// True for the first token of its line.
    pub(super) first: bool,
    /// True for a token of a directive.
    pub(super) directive: bool,
}

impl Token<'_> {
    fn range(&self) -> Range<usize> {
        self.at..self.at + self.text.len()
    }
}

/// The tokens of a text with no spaces and no comments, and for each one true when a declaration
/// or a statement can start with it.
pub(super) struct Tokens<'a>(pub(super) Vec<Token<'a>>, Vec<bool>);

/// The reader of the tokens of a text.
struct Reader<'a> {
    marked: &'a str,
    all: Vec<Token<'a>>,
    /// True when the next token is the first one of its line.
    first: bool,
}

impl Reader<'_> {
    /// Reads the piece of the text at `range`.
    fn read(&mut self, range: Range<usize>, piece: Piece) {
        let text = &self.marked[range.clone()];
        if matches!(piece, Piece::Space | Piece::Comment) {
            self.first |= text.contains('\n');
            return;
        }
        if let Some(colon) = self
            .all
            .last_mut()
            .filter(|last| last.text == ":" && last.range().end == range.start && text == ":")
        {
            colon.text = &self.marked[colon.at..range.end];
            return;
        }
        // An edit can put a directive after other code on one line. A `#` out of a directive has no
        // other meaning.
        let open = self.all.last().is_some_and(|last| last.directive && !last.text.starts_with(END));
        self.all.push(Token {
            text,
            at: range.start,
            piece,
            first: self.first || (text == "#" && !open),
            directive: open || text == "#",
        });
        // The mark at the end of a directive stands for a line break.
        self.first = text.starts_with(END);
    }
}

impl<'a> Tokens<'a> {
    fn new(lang: Lang, marked: &'a str) -> Tokens<'a> {
        let mut scan = Scan::new(lang, marked, 0);
        let mut reader = Reader {
            marked,
            all: Vec::new(),
            first: true,
        };
        while let Some((at, piece)) = scan.step() {
            reader.read(at..scan.at, piece);
        }
        let all = reader.all;
        let count = all.len();
        (0..count).fold(Tokens(all, Vec::with_capacity(count)), |mut tokens, i| {
            tokens.1.push(tokens.can_start(i));
            tokens
        })
    }

    pub(super) fn text(&self, i: usize) -> &'a str {
        self.0.get(i).map_or("", |token| token.text)
    }

    pub(super) fn is_word(&self, i: usize) -> bool {
        self.0.get(i).is_some_and(|token| token.piece == Piece::Word)
    }

    /// True for a name in capital letters.
    pub(super) fn is_macro(&self, i: usize) -> bool {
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
    pub(super) fn before_brackets(&self, i: usize) -> Option<usize> {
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

    /// The token after a type that starts at `i`, with no `*` and no `&` of it: `a::b<c>`.
    fn type_end(&self, i: usize) -> usize {
        let part = |at: usize| match self.text(at + 1) {
            "::" if self.is_word(at + 2) => Some(at + 2),
            _ => None,
        };
        let name = std::iter::successors(Some(i), |at| part(*at)).last().unwrap_or(i);
        if self.text(name + 1) == "<" {
            self.close_angle(name + 1) + 1
        } else {
            name + 1
        }
    }

    /// The `>` of the `<` at `open`, or `open` when a statement ends before it.
    fn close_angle(&self, open: usize) -> usize {
        let mut depth = 0_usize;
        let ends = |at: &usize| !matches!(self.text(*at), ";" | "{" | "}" | "");
        let close = (open..self.0.len()).take_while(ends).find(|at| {
            depth = match self.text(*at) {
                "<" => depth + 1,
                ">" => depth.saturating_sub(1),
                _ => depth,
            };
            depth == 0
        });
        close.unwrap_or(open)
    }

    /// True when a declaration or a statement can start at token `i`: the starts before it are known.
    fn can_start(&self, i: usize) -> bool {
        let Some(last) = i.checked_sub(1) else { return true };
        let section = self.text(last) == ":" && matches!(self.text(last.saturating_sub(1)), "public" | "private" | "protected");
        // A macro before a declaration, or on a line of its own.
        let head = if self.text(last) == ")" {
            self.before_brackets(last)
        } else {
            Some(last)
        };
        let after_macro = head.is_some_and(|head| self.is_macro(head) && self.1[head]);
        matches!(self.text(last), ";" | "}" | "{") || self.0[last].piece == Piece::Mark || section || after_macro
    }

    /// True for a type and the start of the name after it: `Status f`, `const T* p`.
    fn is_typed(&self, i: usize) -> bool {
        let start = i + usize::from(self.text(i) == "const");
        let next = self.type_end(start);
        // `BOOL CDECL main(`: the first name is the type, and the next one is the macro.
        let calls = self.is_macro(start) && self.text(next + 1) == "(";
        let name = self.is_word(next) && !self.is_macro(next) && !calls;
        STARTS.contains(&self.text(start)) || (self.is_word(start) && (name || matches!(self.text(next), "*" | "&")))
    }

    /// `class API A {`: a macro between the word of a class and its name.
    fn names_class(&self, i: usize, end: usize) -> bool {
        let word = i
            .checked_sub(1)
            .is_some_and(|last| matches!(self.text(last), "class" | "struct" | "union" | "enum"));
        let base = self.text(end + 1) == ":";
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
        let words = (0..i)
            .rev()
            .find(|at| !matches!(self.text(*at), "const" | "override" | "noexcept" | "final"));
        let name = words.filter(|at| self.text(*at) == ")").and_then(|at| self.before_brackets(at));
        let typed = |name: usize| {
            let last = name.checked_sub(1)?;
            let word = self.is_word(last) && !matches!(self.text(last), "return" | "else" | "new" | "throw" | "case");
            Some(word || matches!(self.text(last), "*" | "&" | ">" | ":" | "::" | "~"))
        };
        let next = matches!(self.text(end), ";" | "{") || self.is_macro(end);
        // The values of the members of a constructor.
        let values = self.text(end) == ":" && self.is_word(end + 1);
        name.filter(|name| self.is_word(*name))
            .is_some_and(|name| values || (next && typed(name) == Some(true)))
    }

    /// `int n GUARDED_BY(mutex);`: a macro with arguments after the name of a variable.
    fn follows_variable(&self, i: usize, end: usize) -> bool {
        let name = |at: usize| self.is_word(at) && !BEFORE_TYPE.contains(&self.text(at));
        let typed = |at: usize| matches!(self.text(at), "*" | "&" | ">" | "const") || name(at);
        let list = i >= 1 && self.text(i - 1) == "]";
        let named = i >= 2 && name(i - 1) && typed(i - 2);
        end > i + 1 && (list || named) && matches!(self.text(end), ";" | "=" | "{")
    }

    /// `BEGIN_NAMESPACE`: a macro on a line of its own, where a declaration can start.
    fn stands_alone(&self, i: usize, end: usize) -> bool {
        let first = |at: usize| self.0.get(at).is_none_or(|token| token.first || token.piece == Piece::Mark);
        let next = self.is_word(end) || matches!(self.text(end), "#" | "" | "}" | "~" | "[");
        let member = self.text(i.saturating_sub(1)) == "{" && self.text(end) == "}";
        self.text(i).contains('_') && first(i) && first(end) && self.1[i] && next && !member
    }

    /// `f(a),`, `OTHERS`, `f(b),`: a macro on a line of its own that gives elements of a list, with
    /// no `,` before the next element.
    fn gives_elements(&self, i: usize, end: usize) -> bool {
        let first = |at: usize| self.0.get(at).is_some_and(|token| token.first);
        let code = |at: &usize| !self.0[*at].directive;
        let last = (0..i).rev().find(code).is_some_and(|last| self.text(last) == ",");
        let next = (end..self.0.len()).find(code).filter(|next| first(*next));
        last && first(i) && first(end) && next.is_some_and(|next| self.is_word(next) || self.text(next) == "{")
    }

    /// `API_EXPORT Status open(`: a macro before a declaration, or before the block of a statement.
    fn leads(&self, i: usize, end: usize) -> bool {
        let template = |last: usize| self.text(last) == ">" && self.is_template(last);
        let word = |last: usize| {
            matches!(
                self.text(last),
                "(" | "," | "friend" | "static" | "extern" | "inline" | "virtual" | "explicit"
            )
        };
        let inside = i.checked_sub(1).is_some_and(|last| template(last) || word(last));
        let start = self.1[i] || inside;
        // `API Name() : a(1) {}`: a constructor has no type.
        let constructor = || {
            let close = self.end(end);
            let values = self.text(close + usize::from(self.text(close) == "noexcept")) == ":";
            let explicit = i.checked_sub(1).is_some_and(|last| self.text(last) == "explicit");
            self.is_word(end) && self.text(end + 1) == "(" && (values || explicit)
        };
        start && (self.is_typed(end) || self.text(end) == "~" || constructor() || (self.1[i] && end == i + 1 && self.text(end) == "{"))
    }

    /// `METHOD(int*, name)`: true when an argument of the macro at `i` is a type or a statement.
    fn takes_code(&self, i: usize, end: usize) -> bool {
        let edge = |at: usize| matches!(self.text(at), "," | "(");
        let part = |at: usize| match self.text(at) {
            "*" | "&" => matches!(self.text(at + 1), "," | ")"),
            "throw" | "return" | "typename" => edge(at - 1),
            word => STARTS.contains(&word) && edge(at - 1),
        };
        let words = self.is_word(i + 2) && self.is_word(i + 3) && !matches!(self.text(i + 2), "new" | "sizeof" | "not" | "delete" | "co_await");
        words || (i + 2..end).any(part)
    }

    /// True for a token between the `<` and the `>` of `template <…>`, and for its `>`.
    fn is_template(&self, i: usize) -> bool {
        let head = (0..i)
            .rev()
            .take_while(|at| !matches!(self.text(*at), ";" | "{" | "}"))
            .find(|at| self.text(*at) == "template");
        head.is_some_and(|head| self.close_angle(head + 1) >= i)
    }

    /// `"a" PRIu64 "b"`: a name between the parts of a string.
    fn joins_string(&self, i: usize) -> bool {
        let is_string = |at: usize| {
            self.0
                .get(at)
                .is_some_and(|token| token.piece == Piece::Literal && token.text.ends_with('"'))
        };
        let last = i.checked_sub(1).filter(|last| is_string(*last));
        let spaced = last.is_some_and(|last| self.0[last].range().end < self.0[i].at);
        spaced && self.is_word(i) && (is_string(i + 1) || matches!(self.text(i + 1), "," | ")" | ";"))
    }

    /// The tokens of a macro at `i` that the grammar cannot read.
    fn unread(&self, i: usize) -> Vec<Range<usize>> {
        let end = self.end(i);
        let whole = || {
            self.names_class(i, end)
                || self.follows_function(i, end)
                || self.follows_variable(i, end)
                || self.stands_alone(i, end)
                || self.gives_elements(i, end)
                || self.leads(i, end)
                || (self.text(i.saturating_sub(1)) == "("
                    && self.text(i + 1) == "*"
                    && self.is_word(i + 2)
                    && self.text(i + 3) == ")"
                    && self.text(i + 4) == "(")
        };
        let one = |range: Range<usize>| vec![range];
        // `if CONSTEXPR (a) {}`.
        let condition = i.checked_sub(1).is_some_and(|last| self.text(last) == "if");
        if self.joins_string(i) || (self.is_macro(i) && (condition || self.names_function(i))) {
            one(i..i + 1)
        } else if !self.is_macro(i) {
            Vec::new()
        } else if whole() {
            one(i..end)
        } else if end > i + 1 && self.1[i] && self.is_word(end) && self.text(end + 1) == "(" {
            // `API(int) f();`: the argument is the type of the function.
            vec![i..i + 2, end - 1..end]
        } else if end > i + 1 && matches!(self.text(end), "," | ">" | "=") && self.is_template(i) {
            // `template <typename T, ENABLE_IF(a<T>())>`: the name alone is a parameter.
            one(i + 1..end)
        } else if end > i + 2 && self.takes_code(i, end) {
            one(i + 2..end - 1)
        } else {
            Vec::new()
        }
    }

    /// The end of the directive whose `#` is at `i`: the token of its mark.
    pub(super) fn line_end(&self, i: usize) -> usize {
        (i..self.0.len()).find(|at| self.text(*at).starts_with(END)).unwrap_or(self.0.len())
    }

    /// The bytes of the directive whose `#` is at `i` that are no part of its form, and the text
    /// that the grammar gets in their place: a line break directly after the name of a macro.
    fn directive(&self, i: usize) -> Option<(Range<usize>, &'static str)> {
        let end = self.line_end(i);
        let glued = |at: usize| self.text(at) == "(" && self.0[at - 1].range().end == self.0[at].at;
        let (start, code) = match self.text(i + 1) {
            "if" | "elif" => (i + 2, "1"),
            "define" if i + 3 < end && glued(i + 3) => (self.end(i + 2), "\n"),
            "define" => (i + 3, "\n"),
            _ => return None,
        };
        let first = if code == "1" {
            self.0.get(start)?.at
        } else {
            self.0.get(start - 1)?.range().end
        };
        (start < end).then(|| (first..self.0[end - 1].range().end, code))
    }

    /// `extern "C" {` and its `}`, each one in an `#if` of its own for C++.
    fn linkage(&self, i: usize) -> Option<Range<usize>> {
        let opens = self.text(i) == "extern" && self.text(i + 1) == "\"C\"" && self.text(i + 2) == "{" && self.text(i + 3) == "#";
        let closes = self.text(i) == "}" && self.text(i + 1) == "#" && self.text(i + 2) == "endif";
        let cpp = || {
            (0..i)
                .rev()
                .take_while(|at| self.text(*at) != "#")
                .any(|at| self.text(at) == "__cplusplus")
        };
        (opens || closes)
            .then(cpp)
            .filter(|cpp| *cpp)
            .map(|_| if opens { i..i + 3 } else { i..i + 1 })
    }

    /// The tokens of a pointer at `i` that the grammar does not read: the `*` in `new Node*[n]` and
    /// `(node->*method)()`, the `->*` in `node->*(method)()`, and the class in
    /// `int (Node::*method)()`.
    fn pointer(&self, i: usize) -> Option<Range<usize>> {
        let last = |back: usize| i.checked_sub(back).map_or("", |at| self.text(at));
        let part = |at: &usize| self.is_word(*at) || matches!(self.text(*at), "::" | "*");
        let array = || matches!(self.text(i + 1), "[" | "*") && (0..i).rev().take_while(part).any(|at| self.text(at) == "new");
        // The `10.` of `10. * a` is a number.
        let dot = || last(1) == "." && !last(2).starts_with(|c: char| c.is_ascii_digit());
        // The `-` of `a-- > *b` is a part of the `--` before it.
        let arrow = || last(1) == ">" && last(2) == "-" && last(3) != "-";
        let member = || (dot() || arrow()) && self.is_word(i + 1);
        match self.text(i) {
            "*" if last(1) == "::" => {
                let start = (0..i).rev().take_while(|at| self.is_word(*at) || self.text(*at) == "::").last();
                start.map(|start| start..i)
            }
            "*" if array() || member() => Some(i..i + 1),
            "*" if self.text(i + 1) == "(" && arrow() => Some(i - 2..i + 1),
            "*" if self.text(i + 1) == "(" && dot() => Some(i - 1..i + 1),
            _ => None,
        }
    }

    /// The bytes that the grammar does not get, each with the text in their place, in their order.
    /// A range comes before the ranges in it.
    fn hidden(&self) -> Vec<(Range<usize>, &'static str)> {
        let bytes = |tokens: Range<usize>| self.0[tokens.start].at..self.0[tokens.end - 1].range().end;
        let macros = (0..self.0.len())
            .filter(|i| !self.0[*i].directive)
            .flat_map(|i| self.unread(i).into_iter().chain(self.linkage(i)).chain(self.pointer(i)));
        let macros: Vec<Range<usize>> = macros.collect();
        let first = |i: &usize| self.0[*i].first && self.text(*i) == "#";
        let directives = (0..self.0.len()).filter(first).filter_map(|i| self.directive(i));
        let branches = self.split_branches(&macros).into_iter();
        let mut all: Vec<_> = branches.chain(macros).map(|tokens| (bytes(tokens), "")).chain(directives).collect();
        all.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
        all
    }
}

impl CFamily {
    /// The code `code` of a marked text with spaces in the place of the text that the grammar
    /// cannot read. Each byte keeps its place.
    pub(super) fn with_no_macros(lang: Lang, marked: &str, code: &str) -> String {
        let hidden = Tokens::new(lang, marked).hidden();
        let mut out = hidden.into_iter().fold(String::with_capacity(code.len()), |out, (range, with)| {
            // A range in a longer one is hidden with it.
            if range.end > out.len() {
                Self::hide(out, code, &range, with)
            } else {
                out
            }
        });
        out.push_str(&code[out.len()..]);
        out
    }

    /// The code `out` with the rest of `code` up to the end of `range`, which `with` and spaces hide.
    fn hide(mut out: String, code: &str, range: &Range<usize>, with: &str) -> String {
        let blank = |byte: &u8| if *byte == b'\n' { '\n' } else { ' ' };
        out.push_str(&code[out.len()..range.start.max(out.len())]);
        out.push_str(with);
        out.extend(code.as_bytes()[out.len()..range.end].iter().map(blank));
        out
    }
}
