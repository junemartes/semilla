//! The ends of the statements that only the layout of a file gives: the search in the tree of the
//! grammar, for a language that names the nodes with such an end.

use std::collections::BTreeSet;
use std::ops::Range;

use tree_sitter::Node;

use super::Lang;
use super::marks::{self, END};
use super::part::{self, Nodes};
use super::spec::Syntax;

/// A language in whose files a line break can end a statement.
pub(super) trait Ends: Syntax {
    /// The nodes that end with the last token of `node` or of one of its children, and that have
    /// no `;` after them.
    fn ended<'t>(text: &str, node: Node<'t>) -> Vec<Node<'t>>;

    /// The place of each [`END`] mark in `range` of a text.
    fn ends(lang: Lang, text: &str, range: &Range<usize>) -> Vec<(usize, char)> {
        let tree = lang.tree(text);
        let nodes = Nodes(vec![tree.root_node()]).flat_map(|node| Self::ended(text, node));
        let places: BTreeSet<usize> = nodes.map(Lang::last_token).collect();
        let inside = places.into_iter().filter(|end| *end > range.start && *end <= range.end);
        inside.map(|end| (end, END)).collect()
    }

    /// The place of each [`END`] mark of a part of a source, with the one at its end.
    fn all_ends(lang: Lang, part: &str) -> Vec<(usize, char)> {
        let code = part::plain(lang, part);
        let (head, tail) = Self::frame(lang, &code);
        let text = format!("{head}{code}{tail}");
        let found = Self::ends(lang, &text, &(head.len()..head.len() + code.len()));
        found.into_iter().map(|(at, mark)| (at - head.len(), mark)).collect()
    }

    /// The place of each [`END`] mark in a part of a source.
    fn part_ends(lang: Lang, part: &str) -> Vec<(usize, char)> {
        Lang::inner_ends(part, Self::all_ends(lang, part).into_iter())
    }
}

impl Lang {
    /// The end of the last token of a node that is no `;`: a comment at the end of a statement is
    /// no part of it.
    fn last_token(node: Node<'_>) -> usize {
        let code = |child: &Node<'_>| !child.kind().ends_with("comment") && child.kind() != ";" && child.end_byte() > child.start_byte();
        let last = Nodes::children(node).into_iter().rfind(code);
        last.map_or_else(|| node.end_byte(), Lang::last_token)
    }

    /// True if the last one of the marks `ends` of a part is at its end.
    pub(super) fn has_last_end(part: &str, ends: &[(usize, char)]) -> bool {
        ends.last().is_some_and(|(at, _)| *at >= part.trim_end().len())
    }

    /// The marks of a part that are not at its end and not after a run `$..x` that stands alone
    /// (see [`marks::mark_part`]).
    pub(super) fn inner_ends(part: &str, ends: impl Iterator<Item = (usize, char)>) -> Vec<(usize, char)> {
        let last = part.trim_end().len();
        ends.filter(|(at, _)| *at < last && !marks::run_before(part, *at)).collect()
    }
}
