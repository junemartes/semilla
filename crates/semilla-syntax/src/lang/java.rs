//! Java: its layout has no meaning.

mod expressions;
mod statements;

use super::lower::Lower;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Scopes, Syntax, Words};
use super::{Lang, Parsed};

pub(super) struct Java;

impl Language for Java {
    const NAME: &'static str = "Java";
    const EXTENSIONS: &'static [&'static str] = &["java"];
    type Syntax = Java;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_java::LANGUAGE.into())
    }
}

/// The text around a part of a source that makes it a whole file (see [`super::part`]).
const FRAMES: &[Frame] = &[
    ("", ""),
    ("class _ {", "\n}"),
    ("", "\n;"),
    ("_(", "\n);"),
    ("class _ { void _(", "\n) {} }"),
    ("switch (_) {", "\n}"),
    ("enum _ {", "\n}"),
    ("interface _ {", "\n}"),
    ("", " _;"),
    ("if (_) {} ", "\n"),
    ("try {} ", "\n"),
    ("class _ ", "\n{}"),
    ("class _ { void _() ", "\n{} }"),
    ("import ", "\n;"),
    ("", "\nclass _ {}"),
];

/// The words that declare a local with no type.
const LOCALS: &[&str] = &["var"];
/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["->", "for", "while", "do"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "yield", "this"];
/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "throw", "yield", "assert", "synchronized"];

impl Syntax for Java {
    const COMMENTS: Comments = Comments {
        line: "//",
        block: true,
        stars: true,
        docs: Docs::Block,
        above: &["@"],
    };
    const WORDS: Words = Words {
        locals: LOCALS,
        function: None,
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: true,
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

    const OVERLOADS: bool = true;

    fn parse(lang: Lang, marked: &str) -> Parsed {
        Lower::<Java>::file(lang, marked, marked)
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        lang.best_frame(FRAMES, code)
    }

    fn string(scan: &Scan<'_>) -> Option<usize> {
        scan.closed(&[Quote::lines("\"\"\""), Quote::line("\""), Quote::line("'")])
    }

    fn module(_: &str, name: &str) -> Vec<String> {
        name.split('.').map(str::to_string).collect()
    }
}
