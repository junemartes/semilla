//! [R119-1] The changed ranges of a step: the source nodes of each edit of pass A.
//!
//! An edit of a node has the range of its node. An edit of a part of an item (its visibility,
//! its attributes, its docs and comments, its member list, the head of a declaration, a body on
//! one side) has the item as its anchor: its ranges are the nodes of that part in the item node
//! of the parser library. An added or a removed item has the range of the item. [R119-7] The
//! changed range of a macro definition is its changed tokens.

use semilla_core::Anchor;
use semilla_syntax::rs::{self, AstNode, Edition, SyntaxElement, SyntaxKind, SyntaxNode, TextRange, TextSize};
use semilla_syntax::{Edit, EditKind, Item, Workspace};

use super::Lines;

/// One edit of pass A on one side of the step.
pub(super) struct Part<'e> {
    pub(super) trees: [&'e Workspace; 2],
    pub(super) edit: &'e Edit,
    pub(super) side: usize,
}

impl Part<'_> {
    /// The file and the changed byte ranges of the edit on its side (none: the part is only on
    /// the other side, such as a new attribute). `None`: the edit has no node on this side.
    pub(super) fn ranges(&self) -> Option<(String, Vec<(usize, usize)>)> {
        let (file, range) = Lines::edit(self.trees[self.side], self.edit, self.side)?;
        let whole = Self::anchor(self.edit, self.side)?.path.is_empty() && !matches!(self.edit.kind, EditKind::ItemAdded | EditKind::ItemRemoved);
        if !whole {
            return Some((file, vec![range]));
        }
        let parts = self.parts(&file, range).unwrap_or_else(|| vec![range]);
        Some((file, parts))
    }

    fn anchor(edit: &Edit, side: usize) -> Option<&Anchor> {
        if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }
    }

    /// The item of the edit on a side.
    fn item(&self, side: usize) -> Option<&Item> {
        self.trees[side].items.get(&Self::anchor(self.edit, side)?.item)
    }

    /// The node of the parser library with the byte range of the item. [R119-23] The range of an
    /// item is the range of its code (`rs::code_range`): a leading comment is a part of the node
    /// and not of the range, so the node is the innermost one whose code has the range.
    fn node(&self, file: &str, (start, end): (usize, usize)) -> Option<SyntaxNode> {
        let text = self.trees[self.side].rust_files.get(file)?;
        let (source, _) = rs::parse_checked(text, Edition::CURRENT);
        let range = TextRange::new(TextSize::try_from(start).ok()?, TextSize::try_from(end).ok()?);
        let covering = match source.syntax().covering_element(range) {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(token) => token.parent(),
        }?;
        covering.ancestors().find(|node| rs::code_range(node) == (start..end))
    }

    /// The byte ranges of the changed part of the item.
    fn parts(&self, file: &str, range: (usize, usize)) -> Option<Vec<(usize, usize)>> {
        let node = self.node(file, range)?;
        let span = |element: &SyntaxElement| {
            let range = element.text_range();
            (usize::from(range.start()), usize::from(range.end()))
        };
        let children = || node.children_with_tokens();
        let kinds = |wanted: &[SyntaxKind]| -> Vec<(usize, usize)> {
            children()
                .filter(|child| wanted.contains(&child.kind()))
                .map(|child| span(&child))
                .collect()
        };
        let definition = [0, 1].iter().all(|side| self.item(*side).is_some_and(|item| item.macro_definition));
        let parts = match self.edit.kind {
            EditKind::Visibility => kinds(&[SyntaxKind::VISIBILITY]),
            EditKind::Attrs => self.attributes(&node),
            EditKind::Docs | EditKind::Comment => node
                .descendants_with_tokens()
                .filter(|element| element.kind() == SyntaxKind::COMMENT)
                .map(|element| span(&element))
                .collect(),
            _ if definition => self.definition_tokens(&node)?,
            EditKind::Members => kinds(&[SyntaxKind::RECORD_FIELD_LIST, SyntaxKind::TUPLE_FIELD_LIST, SyntaxKind::VARIANT_LIST]),
            EditKind::Signature if self.edit.node_before == Some("body") || self.edit.node_after == Some("body") => {
                kinds(&[SyntaxKind::BLOCK_EXPR, SyntaxKind::SEMICOLON])
            }
            _ => children()
                .filter(|child| !Self::outside_head(child.kind()))
                .map(|child| span(&child))
                .collect(),
        };
        Some(parts)
    }

    /// [R119-7] The changed tokens of a macro definition: each token of the parser library that
    /// the list diff of pass A pairs with no token of the definition on the other side. An
    /// edit of the layout or of a comment only has no changed token.
    fn definition_tokens(&self, node: &SyntaxNode) -> Option<Vec<(usize, usize)>> {
        let other = Part {
            trees: self.trees,
            edit: self.edit,
            side: 1 - self.side,
        };
        let (file, range) = Lines::edit(self.trees[other.side], self.edit, other.side)?;
        let other_node = other.node(&file, range)?;
        let tokens = |node: &SyntaxNode| -> Vec<(String, (usize, usize))> {
            node.descendants_with_tokens()
                .filter_map(SyntaxElement::into_token)
                .filter(|token| !token.kind().is_trivia())
                .map(|token| {
                    let range = token.text_range();
                    (token.text().to_string(), (usize::from(range.start()), usize::from(range.end())))
                })
                .collect()
        };
        let mut lists = [tokens(node), tokens(&other_node)];
        if self.side == 1 {
            lists.swap(0, 1);
        }
        let common = semilla_syntax::diff::lcs(&lists[0], &lists[1], |one, other| one.0 == other.0);
        let kept: std::collections::BTreeSet<usize> = common.iter().map(|pair| if self.side == 0 { pair.0 } else { pair.1 }).collect();
        Some(
            lists[self.side]
                .iter()
                .enumerate()
                .filter(|(index, _)| !kept.contains(index))
                .map(|(_, (_, range))| *range)
                .collect(),
        )
    }

    /// True for a part of an item that is not in the head of its declaration: an attribute, a
    /// comment, the layout, the visibility, the member list, and the body.
    fn outside_head(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::ATTR
                | SyntaxKind::COMMENT
                | SyntaxKind::WHITESPACE
                | SyntaxKind::VISIBILITY
                | SyntaxKind::RECORD_FIELD_LIST
                | SyntaxKind::TUPLE_FIELD_LIST
                | SyntaxKind::VARIANT_LIST
                | SyntaxKind::ASSOC_ITEM_LIST
                | SyntaxKind::BLOCK_EXPR
        )
    }

    /// The attributes of the item node that the item of the other side does not have (the
    /// tokens of the attribute decide).
    fn attributes(&self, node: &SyntaxNode) -> Vec<(usize, usize)> {
        let other = self.item(1 - self.side).map_or_default(|item| item.attrs.clone());
        node.children()
            .filter_map(rs::ast::Attr::cast)
            .filter(|attr| {
                !other
                    .iter()
                    .any(|text| semilla_syntax::marked::same_tokens(&attr.syntax().text().to_string(), text))
            })
            .map(|attr| {
                let range = attr.syntax().text_range();
                (usize::from(range.start()), usize::from(range.end()))
            })
            .collect()
    }
}
