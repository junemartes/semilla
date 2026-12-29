//! Go: a line break after the last token of a statement ends it.

mod expressions;
mod statements;

use std::ops::Range;

use tree_sitter::Node;

use super::ends::Ends;
use super::lower::Lower;
use super::part::Nodes;
use super::scan::{Quote, Scan};
use super::spec::{Cases, Comments, Docs, Falls, Flow, Frame, Language, Layout, Scopes, Sign, Syntax, Words};
use super::{Lang, Parsed, marks};
use crate::rs::{SyntaxKind, SyntaxNode};

pub(super) struct Go;

impl Language for Go {
    const NAME: &'static str = "Go";
    const EXTENSIONS: &'static [&'static str] = &["go"];
    type Syntax = Go;

    fn grammar() -> Option<tree_sitter::Language> {
        Some(tree_sitter_go::LANGUAGE.into())
    }
}

/// The text around the members of a struct.
const MEMBERS: Frame = ("type _ struct {", "\n}");

/// The text around a part of a source that makes it a whole file (see [`super::part`]).
const FRAMES: &[Frame] = &[
    ("", "\n"),
    ("_(", ")"),
    MEMBERS,
    ("func _(", ") {}"),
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
        above: &[],
    };
    const WORDS: Words = Words {
        locals: &[],
        function: Some("func"),
        heads: HEADS,
        control: CONTROL,
        notable: NOTABLE,
        dollar: false,
    };
    const FLOW: Flow = Flow {
        scopes: Scopes::Block { hoisted: &[] },
        brackets: false,
        cases: Cases {
            falls: Falls::Word("fallthrough"),
            breaks: true,
            total: Some("select"),
        },
        never: &[],
        stops: &["panic"],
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

    fn is_ended(lang: Lang, part: &str) -> bool {
        Lang::has_last_end(part, &Go::all_ends(lang, part))
    }

    fn frame(lang: Lang, code: &str) -> Frame {
        // `B *C` is a member and a product. A product alone is no statement, so with a comment above
        // it the part is a member.
        let documented = code.trim_start().starts_with('/');
        let members = documented.then_some(&MEMBERS);
        lang.best_frame(members.into_iter().chain(FRAMES), &marks::semicolons(code))
    }

    /// The functions of the package `unsafe` go around the types.
    fn unchecked(sign: Sign<'_>) -> Option<&'static str> {
        matches!(sign, Sign::Token { text: "unsafe", .. }).then_some("unsafe")
    }

    /// The type of the receiver, with no `*` and no type parameters.
    fn owner(function: &SyntaxNode) -> Vec<String> {
        let receiver = function.children().find(|child| child.kind() == SyntaxKind::SELF_PARAM);
        let ty = receiver.and_then(|receiver| receiver.descendants().find(|node| node.kind() == SyntaxKind::PATH_TYPE));
        let name = ty.and_then(|ty| ty.descendants().find(|node| node.kind() == SyntaxKind::NAME_REF));
        name.iter().map(|name| name.text().to_string()).collect()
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

    /// The last part of the path that is not a version: `shop` in `"example.com/shop/v2"`.
    fn import_name(text: &str) -> Option<Range<usize>> {
        let path = text.get(1..text.len().checked_sub(1)?)?;
        let is_version = |part: &str| part.strip_prefix('v').is_some_and(|number| number.parse::<u32>().is_ok());
        let versioned = path.rsplit_once('/').filter(|(_, last)| is_version(last));
        let end = versioned.map_or(path, |(above, _)| above).len();
        let start = path[..end].rfind('/').map_or(0, |at| at + 1);
        Some(start + 1..end + 1)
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
    /// True for a statement, a declaration, or a member: each one has an end, also after the last
    /// `}` of a block.
    fn has_end(node: Node<'_>) -> bool {
        let code = !matches!(node.kind(), "empty_statement" | "comment" | "ERROR");
        code && node.is_named() && node.end_byte() > node.start_byte()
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
