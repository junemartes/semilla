//! Python: a line ends a statement, and an indent makes a block.

mod expressions;
mod layout;
mod statements;

use self::layout::{Laid, Lines};
use super::lower::Lower;
use super::marks::END;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Layout, Scopes, Sign, Syntax, Template, Words};
use super::{Lang, Parsed};
use crate::rs::SyntaxKind;

pub(super) struct Python;

impl Language for Python {
    const NAME: &'static str = "Python";
    const EXTENSIONS: &'static [&'static str] = &["py", "pyi"];
    type Syntax = Python;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_python::LANGUAGE.into())
    }
}

const VALUE: Template = Template { open: "{", formats: true };

/// The frames of a part (see [`super::part`]).
const FRAMES: &[Frame] = &[
    ("", ""),
    ("_(", ")"),
    ("def _(", "): pass"),
    ("{", "}"),
    ("match _:\u{EFFFE}", "\u{EFFFF}"),
    ("try: pass\u{10FFFE}", ""),
    ("if _: pass\u{10FFFE}", ""),
    ("", "\u{10FFFE}def _(): pass"),
    ("from _ import ", ""),
    ("_[", "]"),
    ("with ", ": pass"),
    ("for ", " in _: pass"),
    ("lambda ", ": 0"),
    ("match _:\u{EFFFE}case ", ": pass\u{10FFFE}\u{EFFFF}"),
];

/// The types of the result of a function that does not return.
const NEVER: &[&str] = &["Never", "NoReturn"];
/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["def", "lambda", "for", "while"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "yield", "await"];
/// The comments that hide errors of a type checker.
const UNCHECKED: &[&str] = &["type: ignore", "pyright: ignore", "ty: ignore", "mypy: ignore-errors", "pyre-ignore"];

/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "raise", "yield", "assert", "eval", "exec"];

impl Syntax for Python {
    const LAYOUT: Layout = Layout::Blocks;
    const TYPE_AFTER_NAME: bool = true;
    const COMMENTS: Comments = Comments {
        line: "#",
        block: false,
        stars: false,
        docs: Docs::Text,
        above: &["@"],
    };
    const WORDS: Words = Words {
        locals: &[],
        function: Some("def"),
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: false,
    };
    const FLOW: Flow = Flow {
        scopes: Scopes::Function,
        brackets: false,
        cases: Cases {
            falls: Falls::Never,
            breaks: false,
            total: None,
        },
        never: NEVER,
        stops: &[],
    };
    const TEMPLATE: Option<Template> = Some(VALUE);

    fn parse(_: Lang, marked: &str) -> Parsed {
        let laid = Laid::of(marked);
        let tree = Lang::Python.tree(&laid.text);
        let mut low: Lower<'_, Python> = Lower::new(Lang::Python, marked, Some(&laid.places));
        for at in &laid.stray {
            low.error(*at, "the indent fits no open block".to_string());
        }
        low.wrap(SyntaxKind::SOURCE_FILE, 0, |low| {
            low.module(tree.root_node());
            low.gap(marked.len());
        });
        low.finish(tree.root_node())
    }

    fn marks(_: Lang, text: &str) -> Vec<(usize, char)> {
        Lines::of(text, false).marks()
    }

    fn part_marks(_: Lang, text: &str) -> Vec<(usize, char)> {
        Lines::of(text, true).marks()
    }

    /// A statement with a block ends with the edge of the block.
    fn is_ended(_: Lang, part: &str) -> bool {
        Lines::of(part, false).marks().last().is_some_and(|(_, mark)| *mark == END)
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        let errors = |(head, tail): &Frame| lang.parse(&format!("{head}{code}{tail}")).errors.len();
        FRAMES
            .iter()
            .find(|frame| errors(frame) == 0)
            .or_else(|| FRAMES.iter().min_by_key(|frame| errors(frame)))
            .copied()
            .unwrap_or_default()
    }

    /// A value of the type `Any` has no check, and a comment can hide the errors of a line.
    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        let any = matches!(sign, Sign::Token { text: "Any", is_type: true }).then_some("Any");
        any.or_else(|| sign.directive(UNCHECKED))
    }

    fn string(scan: &Scan<'_>) -> Option<usize> {
        let rest = scan.rest();
        let head = rest.find(|c: char| !c.is_ascii_alphabetic()).filter(|len| *len <= 2)?;
        let prefix = rest[..head].to_ascii_lowercase();
        if !matches!(
            prefix.as_str(),
            "" | "r" | "u" | "b" | "f" | "t" | "br" | "rb" | "fr" | "rf" | "tr" | "rt"
        ) {
            return None;
        }
        let template = Self::is_template(rest).then_some(VALUE);
        let quotes = [Quote::lines("\"\"\""), Quote::lines("'''"), Quote::line("\""), Quote::line("'")];
        let quote = quotes.into_iter().find(|quote| rest[head..].starts_with(quote.mark))?;
        Some(scan.quoted(scan.at + head, &Quote { template, ..quote }))
    }

    /// The prefix of the string says if it holds values.
    fn is_template(literal: &str) -> bool {
        let prefix = literal.chars().take_while(|c| !matches!(c, '"' | '\''));
        prefix.into_iter().any(|c| matches!(c.to_ascii_lowercase(), 'f' | 't'))
    }

    /// `..model` starts at the parent of the package of the file: one dot is that package.
    fn module(file: &str, name: &str) -> Vec<String> {
        let own = name.trim_start_matches('.');
        let dots = name.len() - own.len();
        let names = own.split('.').filter(|part| !part.is_empty()).map(str::to_string);
        match dots.checked_sub(1) {
            None => names.collect(),
            Some(up) => Lang::directory(file, up).chain(names).collect(),
        }
    }

    fn render(marked: &str) -> String {
        Lines::render(marked)
    }
}
