//! The statement ends of JavaScript and TypeScript that only the layout gives, and the frame that
//! makes a part of a source a whole program.

use std::collections::BTreeSet;
use std::ops::{ControlFlow, Range};

use tree_sitter::Node;

use super::Lang;
use super::marks::END;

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
const FRAMES: &[(&str, &str)] = &[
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
const JSX_FRAMES: &[(&str, &str)] = &[("<>", "</>"), ("<_ ", "\n/>")];

/// The nodes of a tree, each one before the nodes in it.
struct Nodes<'t>(Vec<Node<'t>>);

impl<'t> Nodes<'t> {
    fn children(node: Node<'t>) -> Vec<Node<'t>> {
        node.children(&mut node.walk()).collect()
    }
}

impl<'t> Iterator for Nodes<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Node<'t>> {
        let node = self.0.pop()?;
        self.0.extend(Nodes::children(node).into_iter().rev());
        Some(node)
    }
}

/// The search for the statement ends of a text with no marks.
struct Ends<'a> {
    text: &'a str,
}

impl Ends<'_> {
    /// True for a node after which the layout gives the end.
    fn needs_mark(&self, node: Node<'_>) -> bool {
        // The parser finds a sibling by a walk from the root of the tree: only a member asks for it.
        let separated = |node: Node<'_>| node.next_sibling().is_some_and(|next| matches!(next.kind(), ";" | ","));
        let member = MEMBERS.contains(&node.kind()) && !separated(node);
        let namespace = node.child(0).is_some_and(|inner| inner.kind() == "internal_module");
        // An `export` of names or of a value ends as a statement, and one of a declaration does not.
        let exports = node.kind() == "export_statement" && node.child_by_field_name("declaration").is_none();
        let own = (ENDED.contains(&node.kind()) && !namespace) || exports;
        let semi = Nodes::children(node).pop().filter(|last| last.kind() == ";");
        (member || (own && semi.is_none_or(|semi| self.leads(semi)))) && node.end_byte() > node.start_byte()
    }

    /// True for the `;` of a line `;[a].b()` or `;(a)()`: code with no `;` at the end of its
    /// statements has one there, so that the line does not continue the statement above it. That
    /// statement has its own end, and the `;` is an empty statement.
    fn leads(&self, semi: Node<'_>) -> bool {
        let before = self.text[..semi.start_byte()].rsplit_once('\n');
        let first = before.is_some_and(|(_, line)| line.trim().is_empty());
        let after = &self.text[semi.end_byte()..];
        first && after.starts_with(['(', '[', '`', '/', '+', '-']) && semi.parent().is_none_or(|node| !Ends::in_for(node))
    }

    /// True for the first part of the head of a `for`: its `;` is a token of the head.
    fn in_for(node: Node<'_>) -> bool {
        let head = node.next_sibling().is_some_and(|next| next.kind() != "statement_block");
        head && node.parent().is_some_and(|parent| parent.kind() == "for_statement")
    }

    /// The end of the last token of a node that is no `;`: a comment at the end of a statement is
    /// no part of it.
    fn last(node: Node<'_>) -> usize {
        let code = |child: &Node<'_>| !child.kind().ends_with("comment") && child.kind() != ";" && child.end_byte() > child.start_byte();
        let last = Nodes::children(node).into_iter().rfind(code);
        last.map_or_else(|| node.end_byte(), Ends::last)
    }
}

impl Lang {
    /// The place of each [`END`] mark in `range` of a JavaScript or TypeScript text.
    pub(super) fn ends(self, text: &str, range: &Range<usize>) -> Vec<(usize, char)> {
        let tree = self.tree(text);
        let ends = Ends { text };
        let nodes = Nodes(vec![tree.root_node()]).filter(|node| ends.needs_mark(*node));
        let places: BTreeSet<usize> = nodes.map(Ends::last).collect();
        let inside = places.into_iter().filter(|end| *end > range.start && *end <= range.end);
        inside.map(|end| (end, END)).collect()
    }

    /// The place of each [`END`] mark of a part of a source.
    pub(super) fn part_ends(self, part: &str) -> Vec<(usize, char)> {
        let code = super::part::plain(self, part);
        let (head, tail) = self.frame(&code);
        let text = format!("{head}{code}{tail}");
        let found = self.ends(&text, &(head.len()..head.len() + code.len()));
        found.into_iter().map(|(at, mark)| (at - head.len(), mark)).collect()
    }

    /// The frame in which a JavaScript or TypeScript part parses with the fewest errors.
    pub(super) fn frame(self, code: &str) -> (&'static str, &'static str) {
        // Each text is a text of an element, and each run of names is a list of attributes, so
        // these frames fit only code with a tag or with the value of an attribute.
        let has = |marks: &[&str]| self != Lang::TypeScript && marks.iter().any(|mark| code.contains(mark));
        let fits = [has(&["</", "/>"]), has(&["=\"", "='", "={"])];
        let jsx = JSX_FRAMES.iter().zip(fits).filter(|(_, fits)| *fits).map(|(frame, _)| frame);
        // `{x}` is a value in an element or a block of one statement. A block needs no `;` before
        // its `}`, and a value takes none, so the reading as a value is right for the two.
        let braced = self != Lang::TypeScript && code.trim_start().starts_with('{') && code.trim_end().ends_with('}');
        let value = JSX_FRAMES.iter().take(usize::from(braced));
        let best = value.chain(FRAMES).chain(jsx).try_fold((usize::MAX, FRAMES[0]), |best, frame| {
            match self.cost(&format!("{}{code}{}", frame.0, frame.1)) {
                0 => ControlFlow::Break((0, *frame)),
                cost if cost < best.0 => ControlFlow::Continue((cost, *frame)),
                _ => ControlFlow::Continue(best),
            }
        });
        let (ControlFlow::Break((_, frame)) | ControlFlow::Continue((_, frame))) = best;
        frame
    }

    /// The size of the errors of a text: one for each error node, and the length of its text.
    fn cost(self, text: &str) -> usize {
        let tree = self.tree(text);
        let root = Some(tree.root_node()).filter(Node::has_error);
        let errors = Nodes(root.into_iter().collect()).filter(|node| node.is_error() || node.is_missing());
        errors.map(|node| 1 + node.end_byte() - node.start_byte()).sum()
    }
}
