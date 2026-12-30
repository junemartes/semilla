//! C and C++: one syntax, where a line break ends a directive of the preprocessor.

mod alone;
mod branches;
mod declarations;
mod directives;
mod expressions;
mod macros;
mod statements;
#[cfg(test)]
mod tests;

use std::ops::Range;

use super::lower::Lower;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Layout, Scopes, Sign, Syntax, Words};
use super::{Lang, Parsed, marks};
use crate::rs::{SyntaxKind, SyntaxNode};

pub(super) struct Cpp;

/// The grammar of C++ reads the headers of C too, and the name of a header does not tell its
/// language.
impl Language for Cpp {
    const NAME: &'static str = "C++";
    const EXTENSIONS: &'static [&'static str] = &["cpp", "cc", "cxx", "h", "hpp", "hh", "hxx", "ipp", "inl", "tpp", "tcc"];
    type Syntax = CFamily;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_cpp::LANGUAGE.into())
    }

    /// A header of the standard library has no extension: `/usr/include/c++/14/vector`.
    fn has_folder_of(path: &str) -> bool {
        path.contains("/include/c++/")
    }
}

pub(super) struct C;

impl Language for C {
    const NAME: &'static str = "C";
    const EXTENSIONS: &'static [&'static str] = &["c"];
    type Syntax = CFamily;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_c::LANGUAGE.into())
    }
}

/// The syntax of the two languages.
pub(super) struct CFamily;

/// The text around a part of a source that makes it a whole file (see [`super::part`]).
const FRAMES: &[Frame] = &[
    ("", "\n"),
    ("void _() {", "\n}"),
    ("struct _ {", "\n};"),
    ("void _() {", "\n;}"),
    ("void _() { _(", "\n); }"),
    ("void _(", "\n);"),
    ("void _() { switch (_) {", "\n} }"),
    ("enum _ {", "\n};"),
    ("_ _ = {", "\n};"),
    ("", " _;"),
    ("void _() { if (_) {} ", "\n}"),
    ("void _() { try {} ", "\n}"),
    ("class _ ", "\n{};"),
    ("template <", "> void _();"),
    ("void _() ", "\n{}"),
];

/// The words that declare a local with no type.
const LOCALS: &[&str] = &["auto"];
/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["for", "while", "do"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "goto", "this", "co_return", "co_yield", "co_await"];
/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "throw", "goto", "assert", "reinterpret_cast", "const_cast", "delete", "free"];

impl Syntax for CFamily {
    const LAYOUT: Layout = Layout::Ends;
    const COMMENTS: Comments = Comments {
        line: "//",
        block: true,
        stars: true,
        docs: Docs::Doxygen,
        above: &["template", "[["],
    };
    const WORDS: Words = Words {
        locals: LOCALS,
        function: None,
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: false,
    };
    const FLOW: Flow = Flow {
        scopes: Scopes::Block { hoisted: &[] },
        brackets: true,
        cases: Cases {
            falls: Falls::Always,
            breaks: true,
            total: None,
        },
        never: &[],
        stops: &[],
    };

    const STRICT_LISTS: &'static [SyntaxKind] = &[
        SyntaxKind::PARAM_LIST,
        SyntaxKind::ARG_LIST,
        SyntaxKind::GENERIC_PARAM_LIST,
        SyntaxKind::GENERIC_ARG_LIST,
    ];

    fn parse(lang: Lang, marked: &str) -> Parsed {
        let code = CFamily::with_no_macros(lang, marked, &marks::lines(marked));
        Lower::<CFamily>::file(lang, marked, &code)
    }

    fn marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        CFamily::directives(lang, text)
    }

    fn part_marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        Lang::inner_ends(text, CFamily::directives(lang, text).into_iter())
    }

    fn is_ended(lang: Lang, part: &str) -> bool {
        Lang::has_last_end(part, &CFamily::directives(lang, part))
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        lang.best_frame(FRAMES, &marks::lines(code))
    }

    /// The two casts that go around the types.
    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        match sign {
            Sign::Token {
                text: "reinterpret_cast", ..
            } => Some("reinterpret_cast"),
            Sign::Token { text: "const_cast", .. } => Some("const_cast"),
            _ => None,
        }
    }

    /// Each line of the preprocessor that starts with `#if` or `#elif`, also `#ifdef`.
    fn condition(_: SyntaxKind, first: &[&str]) -> Option<&'static str> {
        let word = first.first()?.strip_prefix('#')?.trim_start();
        (word.starts_with("if") || word.starts_with("elif")).then_some("#if")
    }

    /// A raw string `R"x(…)x"` ends with its own mark. The letters before the other quotes are a
    /// part of the string.
    fn string(scan: &Scan<'_>) -> Option<usize> {
        let rest = scan.rest();
        // The `'` in the number `1'000` is no quote.
        let separator = rest.starts_with('\'') && scan.before().is_some_and(char::is_alphanumeric);
        let quoted = |prefix: &&str| {
            rest.strip_prefix(*prefix)
                .is_some_and(|rest| rest.starts_with(['"', '\'']) || rest.starts_with("R\""))
        };
        let prefix = ["u8", "u", "U", "L", ""].into_iter().find(quoted).filter(|_| !separator)?;
        let body = &rest[prefix.len()..];
        if let Some((name, _)) = body.strip_prefix("R\"").and_then(|raw| raw.split_once('(')) {
            let close = format!("){name}\"");
            return body.find(&close).map(|at| scan.at + prefix.len() + at + close.len());
        }
        let inner = scan.after(prefix.len());
        inner.closed(&[Quote::line("\""), Quote::line("'")])
    }

    /// The classes and the namespaces before the name of a member, with no template arguments.
    fn owner(function: &SyntaxNode) -> Vec<String> {
        let path = function.children().filter(|child| child.kind() == SyntaxKind::PATH);
        let segments = path.flat_map(|path| path.children().filter(|node| node.kind() == SyntaxKind::PATH_SEGMENT).collect::<Vec<_>>());
        let names = segments.filter_map(|segment| segment.children().find(|child| child.kind() == SyntaxKind::NAME_REF));
        names.map(|name| name.text().to_string()).collect()
    }

    /// `#include "a/b.h"` names a file from the directory of the file, and `<a.h>` one of a
    /// library.
    fn module(file: &str, name: &str) -> Vec<String> {
        let stem = |name: &str| name.rsplit_once('.').map_or(name.to_string(), |(stem, _)| stem.to_string());
        match name.strip_prefix('<') {
            Some(library) => stem(library.trim_end_matches('>')).split('/').map(str::to_string).collect(),
            None => Lang::directory(file, 0).chain(stem(name).split('/').map(str::to_string)).collect(),
        }
    }

    /// The name of the file: `box.h` in `"kit/box.h"` and in `<kit/box.h>`.
    fn import_name(text: &str) -> Option<Range<usize>> {
        let end = text.len().checked_sub(1)?;
        let start = text.get(1..end)?.rfind('/').map_or(1, |at| at + 2);
        Some(start..end)
    }
}
