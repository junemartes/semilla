//! Go: a line break after the last token of a statement ends it.

mod expressions;
mod statements;

use tree_sitter::Node;

use super::ends::Ends;
use super::lower::Lower;
use super::part::Nodes;
use super::scan::{Quote, Scan};
use super::spec::{Comments, Docs, Flow, Frame, Language, Layout, Scopes, Switch, Syntax, Words};
use super::{Lang, Parsed, marks};
use crate::rs::SyntaxKind;

pub(super) struct Go;

impl Language for Go {
    const NAME: &'static str = "Go";
    const EXTENSIONS: &'static [&'static str] = &["go"];
    type Syntax = Go;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_go::LANGUAGE.into())
    }
}

/// The text around a part of a source that makes it a whole file (see [`super::part`]).
const FRAMES: &[Frame] = &[
    ("", "\n"),
    ("_(", ")"),
    ("func _(", ") {}"),
    ("type _ struct {", "\n}"),
    ("type _ interface {", "\n}"),
    ("switch _ {", "\n}"),
    ("select {", "\n}"),
    ("_ = _{", "}"),
    ("import (", "\n)"),
    ("const (", "\n)"),
    ("type (", "\n)"),
    ("var _ ", "\n"),
    ("if _ {} ", "\n"),
    ("func _() ", "\n"),
    ("func _", "\n"),
    ("for ", " {}\n"),
];

/// The first tokens of the head of a function, a closure, or a loop.
const HEADS: &[&str] = &["func", "for"];
/// The tokens whose meaning comes from the function or the loop around them.
const CONTROL: &[&str] = &["return", "break", "continue", "goto", "fallthrough", "defer"];
/// The tokens of code that a reviewer must not miss in a large item.
const NOTABLE: &[&str] = &["return", "panic", "recover", "defer", "go", "unsafe"];

impl Syntax for Go {
    const LAYOUT: Layout = Layout::Ends;
    const COMMENTS: Comments = Comments {
        line: "//",
        block: true,
        stars: false,
        docs: Docs::Plain,
    };
    const WORDS: Words = Words {
        locals: &[],
        receivers: &[],
        function: Some("func"),
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: false,
    };
    const FLOW: Flow = Flow {
        switch: Switch::GoOn,
        scopes: Scopes::Block { hoisted: &[] },
        brackets: false,
        catches_all: false,
        binds_all: false,
    };

    fn parse(lang: Lang, marked: &str) -> Parsed {
        Lower::<Go>::file(lang, marked, &marks::semicolons(marked))
    }

    fn marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        Go::ends(lang, text, &(0..text.len()))
    }

    fn part_marks(lang: Lang, text: &str) -> Vec<(usize, char)> {
        Go::part_ends(lang, text)
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        lang.best_frame(FRAMES, &marks::semicolons(code))
    }

    fn string(scan: &Scan<'_>) -> Option<usize> {
        let raw = Quote {
            escapes: false,
            ..Quote::lines("`")
        };
        scan.closed(&[Quote::line("\""), Quote::line("'"), raw])
    }

    /// An import names the path of a package, and the last part of the path is its usual name.
    fn module(_: &str, name: &str) -> Vec<String> {
        name.split('/').map(str::to_string).collect()
    }
}

impl Ends for Go {
    fn ended<'t>(_: &str, node: Node<'t>) -> Vec<Node<'t>> {
        let list = match node.kind() {
            "source_file"
            | "statement_list"
            | "import_spec_list"
            | "var_spec_list"
            | "const_declaration"
            | "type_declaration"
            | "field_declaration_list"
            | "interface_type" => Nodes::children(node),
            _ => return Vec::new(),
        };
        let written = |at: usize| list.get(at + 1).is_some_and(|next| next.kind() == ";");
        let ended = list.iter().enumerate().filter(|(at, child)| Go::has_end(**child) && !written(*at));
        ended.map(|(_, child)| *child).collect()
    }
}

impl Go {
    /// True for a statement, a declaration, or a member that needs an end: the last `}` of a block
    /// ends its statement.
    fn has_end(node: Node<'_>) -> bool {
        match node.kind() {
            "if_statement"
            | "for_statement"
            | "expression_switch_statement"
            | "type_switch_statement"
            | "select_statement"
            | "block"
            | "empty_statement"
            | "comment"
            | "ERROR" => false,
            "function_declaration" | "method_declaration" => node.child_by_field_name("body").is_none(),
            "labeled_statement" => Nodes::children(node).pop().is_some_and(Go::has_end),
            _ => node.is_named() && node.end_byte() > node.start_byte(),
        }
    }

    /// The kind of a `for`: with no head, with a condition, or with the parts of a count or a range.
    fn loop_kind(node: Node<'_>) -> SyntaxKind {
        match Nodes::children(node).get(1).map(Node::kind) {
            Some("block") | None => SyntaxKind::LOOP_EXPR,
            Some("for_clause" | "range_clause") => SyntaxKind::FOR_EXPR,
            Some(_) => SyntaxKind::WHILE_EXPR,
        }
    }
}
