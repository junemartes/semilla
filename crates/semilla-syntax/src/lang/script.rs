//! JavaScript and TypeScript: one syntax, where a line break can end a statement.

mod ends;
mod expressions;
mod jsx;
mod statements;

use super::lower::Lower;
use super::scan::{Quote, Scan};
use super::spec::{Comments, Docs, Flow, Frame, Language, Layout, Scopes, Switch, Syntax, Template, Words};
use super::{Lang, Parsed, marks};
use crate::rs::SyntaxKind;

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
/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "throw", "yield", "assert", "eval", "exec"];

impl Syntax for Script {
    const LAYOUT: Layout = Layout::Ends;
    const COMMENTS: Comments = Comments {
        line: "//",
        block: true,
        stars: true,
        docs: Docs::Block,
    };
    const WORDS: Words = Words {
        locals: LOCALS,
        receivers: &["self", "this"],
        function: None,
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: true,
    };
    const FLOW: Flow = Flow {
        switch: Switch::FallThrough,
        scopes: Scopes::Block { hoisted: &["var"] },
        brackets: true,
        catches_all: true,
        binds_all: false,
    };
    const TEMPLATE: Option<Template> = Some(VALUE);
    const REGEX: bool = true;

    fn parse(lang: Lang, marked: &str) -> Parsed {
        let tree = lang.tree(&marks::semicolons(marked));
        let mut low: Lower<'_, Script> = Lower::new(lang, marked, None);
        // The root starts at the first byte: it holds the comments above the first node.
        low.wrap(SyntaxKind::SOURCE_FILE, 0, |low| {
            low.program(tree.root_node());
            low.gap(marked.len());
        });
        low.finish()
    }

    fn marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        Script::ends(lang, text, &(0..text.len()))
    }

    fn part_marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        let last = text.trim_end().len();
        let ends = Script::part_ends(lang, text).into_iter();
        ends.filter(|(at, _)| *at < last && !marks::run_before(text, *at)).collect()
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
