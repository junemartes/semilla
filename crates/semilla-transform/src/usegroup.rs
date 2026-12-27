//! The braces of a `use` group follow the count of its leaves.
//!
//! A leaf of a `use` tree is a list element also when the tree has one leaf and no braces
//! (`use a::B;`). An `add` of a leaf next to such a leaf makes the group: `{` before the old
//! leaf, the new leaf after or before it with its `,`, and `}` after it. After each statement
//! of a scope, a group that keeps one plain leaf (no `self`, no `*`, no group of its own) and
//! gets no new leaf loses its braces: `use a::{B, C, D};` with two removed leaves becomes
//! `use a::B;`. So the braces follow the count of the leaves of the result, as an end `,`
//! follows the place of an element.

use std::collections::BTreeMap;

use semilla_syntax::rs::{NodeOrToken, SyntaxKind, SyntaxNode};

use crate::edits::Part;
use crate::elems::Els;
use crate::eval::Eval;
use crate::scope::Place;
use crate::source::Source;

/// A leaf that a `remove` takes from an old `use` group with braces (`removed`: the byte
/// range of its cut), or that an `add` writes into it (`removed` is `None`). `open` is the
/// byte of the `{` of the group.
pub(crate) struct UseLeaf {
    pub(crate) place: Place,
    pub(crate) open: usize,
    pub(crate) stmt: usize,
    pub(crate) removed: Option<(usize, usize)>,
    /// For the removed last leaf of a group: the byte where the `,` before it starts its cut.
    pub(crate) sep: Option<usize>,
}

impl Eval<'_> {
    /// The removed last leaf of a group takes the `,` before it when the leaf before it stays
    /// (no other removed leaf takes that `,`), so the group keeps no `,` at its end.
    fn last_leaf_seps(&mut self) {
        let cuts: Vec<(String, usize, (usize, usize))> = self
            .use_leaves
            .iter()
            .filter_map(|leaf| Some((leaf.place.file.clone(), leaf.open, leaf.removed?)))
            .collect();
        for leaf in &mut self.use_leaves {
            let (Some(sep), Some((start, end))) = (leaf.sep, leaf.removed) else {
                continue;
            };
            let taken = cuts
                .iter()
                .any(|(file, open, (lo, hi))| *file == leaf.place.file && *open == leaf.open && *lo <= sep && sep < *hi);
            if taken {
                continue;
            }
            let file = &leaf.place.file;
            let stmt = leaf.stmt;
            for edit in self
                .edits
                .iter_mut()
                .filter(|edit| edit.stmt == stmt && &edit.file == file && (edit.start, edit.end) == (start, end))
            {
                edit.start = sep;
            }
            leaf.removed = Some((sep, end));
        }
    }

    /// The braces of each old `use` group whose leaves the statements change follow the count
    /// of the leaves of the result: a group that keeps one plain leaf, with no new leaf, loses
    /// its braces. The cut of the braces belongs to the first statement that changes the group.
    pub(crate) fn use_braces(&mut self) {
        self.last_leaf_seps();
        let mut groups: BTreeMap<(String, usize), Vec<&UseLeaf>> = BTreeMap::new();
        for leaf in &self.use_leaves {
            groups.entry((leaf.place.file.clone(), leaf.open)).or_default().push(leaf);
        }
        let cuts: Vec<crate::edits::Edit> = groups
            .into_iter()
            .filter(|(_, leaves)| leaves.iter().all(|leaf| leaf.removed.is_some()))
            .filter_map(|((file, open), leaves)| {
                let removed: Vec<(usize, usize)> = leaves.iter().filter_map(|leaf| leaf.removed).collect();
                let braces = self.trees.old.get(&file)?.lone_braces(open, &removed)?;
                let first = leaves.iter().min_by_key(|leaf| leaf.stmt)?;
                Some(
                    braces
                        .into_iter()
                        .map(|range| Eval::cut(&first.place, range, first.stmt))
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();
        self.edits.extend(cuts);
    }
}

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
        // Only a `use` of Rust gets braces for a second name.
        if self.lang != semilla_syntax::lang::Lang::Rust {
            return None;
        }
        let node = self.covering(tok, tok + 1);
        let tree = node.ancestors().find(|node| node.kind() == SyntaxKind::USE_TREE)?;
        Els::use_leaf(self, &NodeOrToken::Node(tree)).filter(|(lo, hi)| (*lo..*hi).contains(&tok))
    }

    /// True if a leaf of a `use` tree is a plain path (no `self`, no `*`, no group of its own),
    /// so it can stand with no braces.
    fn plain_leaf(leaf: &SyntaxNode) -> bool {
        leaf.children()
            .all(|part| part.kind() == SyntaxKind::PATH || part.kind() == SyntaxKind::RENAME)
            && leaf.children_with_tokens().all(|part| part.kind() != SyntaxKind::COLON2)
            && !leaf.text().to_string().split("::").any(|segment| segment.trim() == "self")
    }

    /// The byte of the `{` of the `use` group with braces whose leaf is the token range
    /// `lo..hi`.
    pub(crate) fn group_of_leaf(&self, lo: usize, hi: usize) -> Option<usize> {
        let list = self.list_of(lo, hi).filter(|list| list.kind() == SyntaxKind::USE_TREE_LIST)?;
        Some(usize::from(list.text_range().start()))
    }

    /// The byte of the `{` of the innermost `use` group with braces that holds byte `point`
    /// between its braces.
    pub(crate) fn group_at(&self, point: usize) -> Option<usize> {
        let at = self
            .tokens
            .toks
            .partition_point(|tok| tok.end <= point)
            .min(self.tokens.toks.len().checked_sub(1)?);
        let NodeOrToken::Token(tok) = self.covering(at, at + 1) else {
            return None;
        };
        let list = std::iter::successors(tok.parent(), SyntaxNode::parent).find(|node| node.kind() == SyntaxKind::USE_TREE_LIST)?;
        let range = list.text_range();
        (usize::from(range.start()) < point && point < usize::from(range.end())).then(|| usize::from(range.start()))
    }

    /// The byte after the token before the `,` before the leaf `lo..hi` of a `use` group,
    /// when the leaf is the last one: no `,` follows it.
    pub(crate) fn sep_before_leaf(&self, lo: usize, hi: usize) -> Option<usize> {
        let toks = &self.tokens.toks;
        let comma = |i: usize| toks.get(i).is_some_and(|tok| tok.text == ",");
        (!comma(hi) && lo >= 2 && comma(lo - 1)).then(|| toks[lo - 2].end)
    }

    /// The cuts of the braces of the `use` group whose `{` is at byte `open`, when the `remove`
    /// cuts `removed` (byte ranges) leave one leaf and no leaf comes in: the braces follow the
    /// count of the leaves of the result, so a group of one plain leaf loses them. The cuts take
    /// the bytes between the braces and the leaf that no removed leaf takes.
    pub(crate) fn lone_braces(&self, open: usize, removed: &[(usize, usize)]) -> Option<Vec<(usize, usize)>> {
        let at = self.tokens.toks.partition_point(|tok| tok.start < open);
        let NodeOrToken::Token(tok) = self.covering(at, at + 1) else {
            return None;
        };
        let list = tok.parent().filter(|node| node.kind() == SyntaxKind::USE_TREE_LIST)?;
        let gone = |byte: usize| removed.iter().any(|(start, end)| *start <= byte && byte < *end);
        let stays: Vec<SyntaxNode> = list
            .children()
            .filter(|node| node.kind() == SyntaxKind::USE_TREE && !gone(usize::from(node.text_range().start())))
            .collect();
        let [leaf] = stays.as_slice() else { return None };
        let range = leaf.text_range();
        let close = usize::from(list.text_range().end());
        let outside = |(lo, hi): (usize, usize)| {
            let mut cuts: Vec<(usize, usize)> = removed.iter().copied().filter(|(start, end)| lo <= *start && *end <= hi).collect();
            cuts.sort_unstable();
            let ends = std::iter::once(lo).chain(cuts.iter().map(|(_, end)| *end));
            let starts = cuts.iter().map(|(start, _)| *start).chain(std::iter::once(hi));
            ends.zip(starts).filter(|(from, to)| from < to).collect::<Vec<_>>()
        };
        let cuts = outside((open, usize::from(range.start())))
            .into_iter()
            .chain(outside((usize::from(range.end()), close)));
        Source::plain_leaf(leaf).then(|| cuts.collect())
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
