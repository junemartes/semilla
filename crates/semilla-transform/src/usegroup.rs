//! The braces of a `use` group follow the count of its leaves.
//!
//! A leaf of a `use` tree is a list element also when the tree has one leaf and no braces
//! (`use a::B;`). An `add` of a leaf next to such a leaf makes the group: `{` before the old
//! leaf, the new leaf after or before it with its `,`, and `}` after it. A `remove` of a leaf
//! from a group of two leaves takes the braces away when the leaf that stays is a plain path
//! (no `self`, no `*`, no group of its own): `use a::{B, C};` becomes `use a::B;`. So the braces
//! follow the count of the leaves, as an end `,` follows the place of an element.

use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode};

use crate::edits::Part;
use crate::elems::Els;
use crate::source::Source;

/// The old leaf of a `use` tree with no braces next to an added leaf: the byte range of the
/// leaf, and true when the added leaf goes after it.
pub(crate) type BareLeaf = ((usize, usize), bool);

impl Source {
    /// The leaf of a `use` tree with no braces whose end (or whose start) is at byte `point`,
    /// up to the space between two tokens.
    pub(crate) fn bare_use_leaf(&self, point: usize) -> Option<BareLeaf> {
        let toks = &self.tokens.toks;
        let next = toks.partition_point(|tok| tok.end <= point);
        let at = |i: usize| self.leaf_of_tok(i);
        let after = next.checked_sub(1).and_then(at).filter(|(_, hi)| *hi == next);
        let before = at(next).filter(|(lo, _)| *lo == next);
        let (range, is_after) = after.map(|leaf| (leaf, true)).or(before.map(|leaf| (leaf, false)))?;
        Some((self.tokens.bytes(range.0, range.1), is_after))
    }

    /// True if the tokens `lo..hi` are the leaf of a `use` tree with no braces.
    pub(crate) fn is_bare_use_leaf(&self, lo: usize, hi: usize) -> bool {
        hi > lo && self.leaf_of_tok(lo) == Some((lo, hi))
    }

    /// The token range of the bare leaf of a `use` tree that holds token `tok`.
    fn leaf_of_tok(&self, tok: usize) -> Option<(usize, usize)> {
        let node = self.covering(tok, tok + 1);
        let tree = node.ancestors().find(|node| node.kind() == SyntaxKind::USE_TREE)?;
        Els::use_leaf(self, &NodeOrToken::Node(tree)).filter(|(lo, hi)| (*lo..*hi).contains(&tok))
    }

    /// The cuts of a `use` group of two leaves that loses the leaf `lo..hi`, when the other leaf
    /// is a plain path: from the `{` to the other leaf, and from the other leaf to the `}`. The
    /// two cuts hold the removed leaf with its `,` and the braces.
    pub(crate) fn lone_group_cuts(&self, (lo, hi): (usize, usize)) -> Option<[(usize, usize); 2]> {
        let list = self.list_of(lo, hi).filter(|list| list.kind() == SyntaxKind::USE_TREE_LIST)?;
        let leaves: Vec<SyntaxNode> = list.children().filter(|node| node.kind() == SyntaxKind::USE_TREE).collect();
        let [one, two] = leaves.as_slice() else { return None };
        let own = |node: &SyntaxNode| self.tok_range(&NodeOrToken::Node(node.clone())) == (lo, hi);
        let other = if own(one) { two } else { one };
        let plain = other
            .children()
            .all(|part| part.kind() == SyntaxKind::PATH || part.kind() == SyntaxKind::RENAME)
            && other.children_with_tokens().all(|part| part.kind() != SyntaxKind::COLON2)
            && !other.text().to_string().split("::").any(|segment| segment.trim() == "self");
        let braces: Vec<(usize, usize)> = list
            .children_with_tokens()
            .filter(|part| matches!(part.kind(), SyntaxKind::L_CURLY | SyntaxKind::R_CURLY))
            .map(|part| part.text_range())
            .map(|range| (usize::from(range.start()), usize::from(range.end())))
            .collect();
        let [open, close] = braces.as_slice() else { return None };
        let range = other.text_range();
        plain.then_some([(open.0, usize::from(range.start())), (usize::from(range.end()), close.1)])
    }

    /// The parts of a leaf added next to a bare leaf, and the insert at the other end of the
    /// old leaf: `, C }` after the leaf with `{` before it, or `{ C,` before it with `}` after it.
    pub(crate) fn group_parts(((start, end), is_after): BareLeaf, part: Part) -> (Vec<Part>, (usize, &'static str)) {
        let text = |text: &str| Part::Text(text.to_string());
        if is_after {
            (vec![text(", "), part, text("}")], (start, "{"))
        } else {
            (vec![text("{"), part, text(", ")], (end, "}"))
        }
    }
}
