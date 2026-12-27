//! The lowering of JSX elements.

use tree_sitter::Node;

use super::super::lower::Lower;
use super::super::{ELEMENT, JSX_TEXT};
use super::Script;
use crate::rs::SyntaxKind;

impl Lower<'_, Script> {
    /// `<a b={c}>…</a>`: the children are a list, as the elements of an array.
    pub(super) fn element(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        self.wrap(ELEMENT, self.start(node), |me| {
            let (open, rest) = all.split_first().map_or((None, &[][..]), |(first, rest)| (Some(first.1), rest));
            let (close, inner) = rest.split_last().map_or((None, &[][..]), |(last, inner)| (Some(last.1), inner));
            if let Some(tag) = open {
                me.tag_parts(tag);
            }
            // The spaces before the first child and after the last one are text of the element.
            me.wrap_text(SyntaxKind::ARRAY_EXPR, |me| {
                for (_, child) in inner {
                    me.space_text(me.start(*child));
                    me.any(*child);
                }
                me.space_text(close.map_or(me.at, |tag| me.start(tag)));
            });
            if let Some(tag) = close {
                me.tag_parts(tag);
            }
        });
    }

    fn wrap_text(&mut self, kind: SyntaxKind, inner: impl FnOnce(&mut Self)) {
        self.wrap(kind, self.at, inner);
    }

    /// The text between two children of an element. A run of spaces on one line is text that
    /// the page shows; a run with a new line is layout.
    fn space_text(&mut self, to: usize) {
        let gap = &self.text[self.at..to];
        if !gap.is_empty() && !gap.contains('\n') && gap.trim().is_empty() {
            self.raw(JSX_TEXT, to);
        } else {
            self.gap(to);
        }
    }

    pub(super) fn text(&mut self, node: Node<'_>) {
        let text = self.source(node);
        if text.trim().is_empty() && text.contains('\n') {
            self.raw(SyntaxKind::WHITESPACE, self.end(node));
        } else {
            self.raw(JSX_TEXT, self.end(node));
        }
    }

    pub(super) fn tag(&mut self, node: Node<'_>) {
        self.wrap(ELEMENT, self.start(node), |me| me.tag_parts(node));
    }

    /// The name and the attributes of a tag: the attributes are a list.
    fn tag_parts(&mut self, node: Node<'_>) {
        let all = Self::children(node);
        let attribute = |(field, _): &(Option<&str>, Node<'_>)| *field == Some("attribute");
        let first = all.iter().position(attribute).unwrap_or(all.len());
        let last = all.iter().rposition(attribute).map_or(first, |at| at + 1);
        all[..first].iter().for_each(|(_, child)| self.any(*child));
        if first < last {
            self.wrap(SyntaxKind::ARG_LIST, self.start(all[first].1), |me| {
                all[first..last].iter().for_each(|(_, child)| me.attribute(*child));
            });
        }
        all[last..].iter().for_each(|(_, child)| self.any(*child));
    }

    fn attribute(&mut self, node: Node<'_>) {
        if node.kind() != "jsx_attribute" {
            return self.any(node);
        }
        self.wrap(SyntaxKind::RECORD_EXPR_FIELD, self.start(node), |me| me.inside(node));
    }
}
