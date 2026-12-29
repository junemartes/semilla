//! JavaScript and TypeScript: one syntax, where a line break can end a statement.

mod ends;
mod expressions;
mod jsx;
mod statements;

use super::ends::Ends;
use super::lower::Lower;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Layout, Method, Scopes, Sign, Syntax, Template, Words};
use super::{Lang, Parsed, marks};

pub(super) struct JavaScript;

impl Language for JavaScript {
    const NAME: &'static str = "JavaScript";
    const EXTENSIONS: &'static [&'static str] = &["js", "mjs", "cjs", "jsx"];
    type Syntax = Script;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_javascript::LANGUAGE.into())
    }
}

pub(super) struct TypeScript;

impl Language for TypeScript {
    const NAME: &'static str = "TypeScript";
    const EXTENSIONS: &'static [&'static str] = &["ts", "mts", "cts"];
    type Syntax = Script;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
    }
}

pub(super) struct Tsx;

impl Language for Tsx {
    const NAME: &'static str = "TypeScript";
    const EXTENSIONS: &'static [&'static str] = &["tsx"];
    type Syntax = Script;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_typescript::LANGUAGE_TSX.into())
    }
}

/// The syntax of the two languages.
pub(super) struct Script;

const VALUE: Template = Template { open: "${", formats: false };

/// The words that declare a local.
const LOCALS: &[&str] = &["const", "let", "var"];
/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["function", "=>", "for", "while", "do"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "yield", "await", "this", "arguments"];
/// The comments that hide errors of the compiler.
const UNCHECKED: &[&str] = &["@ts-ignore", "@ts-expect-error", "@ts-nocheck"];

/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "throw", "yield", "assert", "eval", "exec"];

/// The methods of an array that run a function for each item. `sort` runs its function for two items.
const EACH: &[&str] = &[
    "every",
    "filter",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
    "map",
    "reduce",
    "reduceRight",
    "some",
];

impl Syntax for Script {
    const LAYOUT: Layout = Layout::Ends;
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
        scopes: Scopes::Block { hoisted: &["var"] },
        brackets: true,
        cases: Cases {
            falls: Falls::Always,
            breaks: true,
            total: None,
        },
        never: &["never"],
        stops: &[],
    };
    const TEMPLATE: Option<Template> = Some(VALUE);
    const REGEX: bool = true;
    const TYPE_AFTER_NAME: bool = true;

    /// A method of an array or of an iterator, and the `forEach` of each other type.
    fn runs_for_each_item(method: Method<'_>) -> bool {
        let is_list = ["Array", "Iterator", "IteratorObject"].iter().any(|end| method.owner.ends_with(end));
        method.in_library && (method.name == "forEach" || is_list && EACH.contains(&method.name))
    }

    fn parse(lang: Lang, marked: &str) -> Parsed {
        Lower::<Script>::file(lang, marked, &marks::semicolons(marked))
    }

    fn marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        Script::ends(lang, text, &(0..text.len()))
    }

    fn part_marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        <Script as Ends>::part_ends(lang, text)
    }

    fn is_ended(lang: Lang, part: &str) -> bool {
        Lang::has_last_end(part, &Script::all_ends(lang, part))
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        Script::part_frame(lang, &marks::semicolons(code))
    }

    /// `./model.js` is a file of the repository, and `react` is a package.
    fn module(file: &str, name: &str) -> Vec<String> {
        if !name.starts_with('.') {
            return name.split('/').map(str::to_string).collect();
        }
        let up = name.split('/').filter(|part| *part == "..").count();
        let own = name.split('/').filter(|part| !matches!(*part, "." | ".." | ""));
        let mut parts: Vec<String> = Lang::directory(file, up).chain(own.map(str::to_string)).collect();
        if let Some(last) = parts.last_mut()
            && Lang::of_path(last).is_some()
        {
            *last = last.rsplit_once('.').map_or(last.clone(), |(name, _)| name.to_string());
        }
        // The file `index` is the module of its directory.
        if parts.last().is_some_and(|last| last == "index") {
            parts.pop();
        }
        parts
    }

    /// A script for a browser: its lines have more than 110 bytes on average, the limit of GitHub
    /// Linguist.
    fn is_minified(text: &str) -> bool {
        text.len() > 110 * text.lines().count()
    }

    /// A value of the type `any` has no check, and a comment can hide the errors of a line.
    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        let any = matches!(sign, Sign::Token { text: "any", is_type: true }).then_some("any");
        any.or_else(|| sign.directive(UNCHECKED))
    }

    /// A quote with no end on its line is text of a JSX element (`Don't`).
    fn string(scan: &Scan<'_>) -> Option<usize> {
        let template = Quote {
            template: Some(VALUE),
            ..Quote::lines("`")
        };
        scan.closed(&[Quote::line("\""), Quote::line("'"), template])
    }

    fn is_template(literal: &str) -> bool {
        literal.starts_with('`')
    }
}
