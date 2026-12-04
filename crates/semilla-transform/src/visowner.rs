//! The owner of a visibility: the item or the field whose head holds it.
//!
//! A visibility is a part of the head of its owner. The owner is the nearest node that is a
//! named item, an impl, a record field, or a tuple field. The twin of an item is the item of
//! its kind and name; the twin of a field is the one field in the scope with the same key in an
//! item of the same kind and name. The key of a field is the name of its variant (if any) and its own name, or for a
//! tuple field its position in its list.

use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode, ast, ast::AstNode, ast::HasName};

use crate::eval::Eval;
use crate::scope::{ItemScope, Scope};
use crate::source::Source;

/// A node that can own a visibility.
pub(crate) struct Owner {
    pub(crate) node: SyntaxNode,
}

impl Owner {
    /// The owner of a node: the node itself or its nearest ancestor that owns a visibility.
    pub(crate) fn of(src: &Source, node: Option<SyntaxNode>) -> Option<Owner> {
        std::iter::successors(node, SyntaxNode::parent)
            .find(|node| Owner::owns(src, node))
            .map(|node| Owner { node })
    }

    /// True if a node is a named item, an impl, or a field.
    fn owns(src: &Source, node: &SyntaxNode) -> bool {
        matches!(node.kind(), SyntaxKind::RECORD_FIELD | SyntaxKind::TUPLE_FIELD) || ItemScope::of(src, node.clone()).is_some()
    }

    /// The owner whose head (its first token after the docs and the attributes) is token `tok`.
    pub(crate) fn at_head(src: &Source, tok: usize) -> Option<Owner> {
        src.root
            .descendants()
            .filter(|node| Owner::owns(src, node))
            .find(|node| src.past_attrs(src.tok_range(&NodeOrToken::Node(node.clone())).0) == tok)
            .map(|node| Owner { node })
    }

    /// The token range of the owner.
    pub(crate) fn range(&self, src: &Source) -> (usize, usize) {
        src.tok_range(&NodeOrToken::Node(self.node.clone()))
    }

    /// The token range of the twin of the owner in a different tree, in a scope of that tree.
    pub(crate) fn twin(&self, from: &Source, to: &Source, scope: &Scope) -> Option<(usize, usize)> {
        let (a, b) = self.range(from);
        if ItemScope::of(from, self.node.clone()).is_some() {
            return Eval::twin((from, (a, b, self.node.kind())), to, scope);
        }
        let key = (Owner::item_of(from, &self.node), Owner::key(&self.node));
        let fields: Vec<(usize, usize)> = to
            .root
            .descendants()
            .filter(|node| node.kind() == self.node.kind())
            .map(|node| (to.tok_range(&NodeOrToken::Node(node.clone())), node))
            .filter(|((lo, hi), _)| scope.lo <= *lo && *hi <= scope.hi)
            .filter(|(_, node)| (Owner::item_of(to, node), Owner::key(node)) == key)
            .map(|(range, _)| range)
            .collect();
        match fields.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// The kind and the name of the nearest named item around a field.
    fn item_of(src: &Source, field: &SyntaxNode) -> Option<(&'static str, String)> {
        std::iter::successors(field.parent(), SyntaxNode::parent)
            .find_map(|node| ItemScope::of(src, node))
            .map(|item| (item.kind, item.name))
    }

    /// The key of a field: the name of its variant and its name, or its position in its list.
    fn key(field: &SyntaxNode) -> (Option<String>, String) {
        let variant = std::iter::successors(field.parent(), SyntaxNode::parent)
            .find_map(ast::Variant::cast)
            .and_then(|variant| variant.name())
            .map(|name| name.text().to_string());
        let own = ast::RecordField::cast(field.clone()).and_then(|record| record.name()).map_or_else(
            || {
                field
                    .parent()
                    .map_or(0, |list| list.children().position(|child| child == *field).unwrap_or(0))
                    .to_string()
            },
            |name| name.text().to_string(),
        );
        (variant, own)
    }
}
