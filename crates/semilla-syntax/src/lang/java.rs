//! Java: its layout has no meaning.

mod expressions;
mod statements;

use crate::rs::SyntaxKind;

use super::lower::Lower;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Method, Scopes, Sign, Syntax, Words};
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

/// The methods of a stream that run a function for each item. `sorted` runs its function for two items.
const EACH: &[&str] = &[
    "allMatch",
    "anyMatch",
    "dropWhile",
    "filter",
    "flatMap",
    "flatMapToDouble",
    "flatMapToInt",
    "flatMapToLong",
    "forEachOrdered",
    "map",
    "mapMulti",
    "mapToDouble",
    "mapToInt",
    "mapToLong",
    "mapToObj",
    "noneMatch",
    "peek",
    "reduce",
    "takeWhile",
];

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

    const STRICT_LISTS: &'static [SyntaxKind] = &[
        SyntaxKind::PARAM_LIST,
        SyntaxKind::ARG_LIST,
        SyntaxKind::GENERIC_PARAM_LIST,
        SyntaxKind::GENERIC_ARG_LIST,
    ];
    const OVERLOADS: bool = true;

    /// A method of a stream, and the methods of a collection that take a function.
    fn runs_for_each_item(method: Method<'_>) -> bool {
        let owner = |ends: &[&str]| ends.iter().any(|end| method.owner.ends_with(end));
        let is_each = match method.name {
            "forEach" | "removeIf" => true,
            // A text has a method with this name too, and it takes no function.
            "replaceAll" => owner(&["List", "Map"]),
            name => owner(&["Stream"]) && EACH.contains(&name),
        };
        method.in_library && is_each
    }

    fn parse(lang: Lang, marked: &str) -> Parsed {
        Lower::<Java>::file(lang, marked, marked)
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        lang.best_frame(FRAMES, code)
    }

    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        matches!(
            sign,
            Sign::Token {
                text: "SuppressWarnings",
                ..
            }
        )
        .then_some("@SuppressWarnings")
    }

    fn string(scan: &Scan<'_>) -> Option<usize> {
        scan.closed(&[Quote::lines("\"\"\""), Quote::line("\""), Quote::line("'")])
    }

    fn module(_: &str, name: &str) -> Vec<String> {
        name.split('.').map(str::to_string).collect()
    }
}
