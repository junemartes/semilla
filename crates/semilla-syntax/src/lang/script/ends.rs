//! The statement ends of JavaScript and TypeScript that only the layout gives, and the frame that
//! makes a part of a source a whole program.

use tree_sitter::Node;

use super::super::Lang;
use super::super::ends::Ends;
use super::super::part::Nodes;
use super::super::spec::Frame;
use super::Script;

/// The nodes that end with a `;` or with the automatic semicolon.
const ENDED: &[&str] = &[
    "expression_statement",
    "lexical_declaration",
    "variable_declaration",
    "return_statement",
    "throw_statement",
    "break_statement",
    "continue_statement",
    "debugger_statement",
    "do_statement",
    "import_statement",
    "type_alias_declaration",
    "import_alias",
    "function_signature",
];

/// The members of a class or an interface body with a `;` or a `,` after them.
const MEMBERS: &[&str] = &[
    "field_definition",
    "public_field_definition",
    "abstract_method_signature",
    "method_signature",
    "property_signature",
    "call_signature",
    "construct_signature",
    "index_signature",
];

/// A text around a part of a source that makes it a whole program: a part is code of any
/// place (members, properties, parameters, cases, a type, attributes).
const FRAMES: &[Frame] = &[
    ("", ""),
    ("class _ {", "\n}"),
    ("({", "\n})"),
    ("_(", "\n)"),
    ("(", "\n) => 0"),
    ("switch (_) {", "\n}"),
    ("type _ = ", "\n;"),
    ("interface _ {", "\n}"),
    ("enum _ {", "\n}"),
    ("import {", "\n} from ''"),
    ("let ", "\n;"),
    ("if (_) {} ", "\n"),
    ("try {} ", "\n"),
    ("async function* _() {", "\n}"),
    ("function _() {}", "\n"),
    ("function _", "\n"),
    ("class _ ", "\n{}"),
];

/// The frames of JSX parts.
const JSX_FRAMES: &[Frame] = &[("<>", "</>"), ("<_ ", "\n/>")];

impl Ends for Script {
    fn ended<'t>(text: &str, node: Node<'t>) -> Vec<Node<'t>> {
        Some(node).filter(|node| Script::needs_mark(text, *node)).into_iter().collect()
    }
}

impl Script {
    /// True for a node after which the layout gives the end.
    fn needs_mark(text: &str, node: Node<'_>) -> bool {
        // The parser finds a sibling by a walk from the root of the tree: only a member asks for it.
        let separated = |node: Node<'_>| node.next_sibling().is_some_and(|next| matches!(next.kind(), ";" | ","));
        let member = MEMBERS.contains(&node.kind()) && !separated(node);
        let namespace = node.child(0).is_some_and(|inner| inner.kind() == "internal_module");
        // An `export` of names or of a value ends as a statement, and one of a declaration does not.
        let exports = node.kind() == "export_statement" && node.child_by_field_name("declaration").is_none();
        let own = (ENDED.contains(&node.kind()) && !namespace) || exports;
        let semi = Nodes::children(node).pop().filter(|last| last.kind() == ";");
        (member || (own && semi.is_none_or(|semi| Script::leads(text, semi)))) && node.end_byte() > node.start_byte()
    }

    /// True for the `;` of a line `;[a].b()` or `;(a)()`: code with no `;` at the end of its
    /// statements has one there, so that the line does not continue the statement above it. That
    /// statement has its own end, and the `;` is an empty statement.
    fn leads(text: &str, semi: Node<'_>) -> bool {
        let before = text[..semi.start_byte()].rsplit_once('\n');
        let first = before.is_some_and(|(_, line)| line.trim().is_empty());
        let after = &text[semi.end_byte()..];
        first && after.starts_with(['(', '[', '`', '/', '+', '-']) && semi.parent().is_none_or(|node| !Script::in_for(node))
    }

    /// True for the first part of the head of a `for`: its `;` is a token of the head.
    fn in_for(node: Node<'_>) -> bool {
        let head = node.next_sibling().is_some_and(|next| next.kind() != "statement_block");
        head && node.parent().is_some_and(|parent| parent.kind() == "for_statement")
    }

    /// The frame in which a JavaScript or TypeScript part parses with the fewest errors.
    pub(super) fn part_frame(lang: Lang, code: &str) -> Frame {
        // Each text is a text of an element, and each run of names is a list of attributes, so
        // these frames fit only code with a tag or with the value of an attribute.
        let has = |marks: &[&str]| lang != Lang::TypeScript && marks.iter().any(|mark| code.contains(mark));
        let fits = [has(&["</", "/>"]), has(&["=\"", "='", "={"])];
        let jsx = JSX_FRAMES.iter().zip(fits).filter(|(_, fits)| *fits).map(|(frame, _)| frame);
        // `{x}` is a value in an element or a block of one statement. A block needs no `;` before
        // its `}`, and a value takes none, so the reading as a value is right for the two.
        let braced = lang != Lang::TypeScript && code.trim_start().starts_with('{') && code.trim_end().ends_with('}');
        let value = JSX_FRAMES.iter().take(usize::from(braced));
        lang.best_frame(value.chain(FRAMES).chain(jsx), code)
    }
}
