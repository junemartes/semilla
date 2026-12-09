//! The alignment of the old and the new tokens of one site of a statement by the syntax trees.
//!
//! The local diff of a site (see `holes.rs`) pairs the tokens that a statement writes on its two
//! sides with equal text: they are its context, and the other tokens are its changed tokens. The
//! alignment comes from the trees of the two sides, from the smallest node that holds the tokens
//! of the site on each side:
//!
//! - Two lists of elements (the children of two nodes) pair their elements with equal tokens in
//!   order (one longest common run of the element texts). Each token of the site in such a pair
//!   is context.
//! - Between two such pairs, one old and one new node: when the text of one of them equals a
//!   child of the other (a node that wraps it), that child is its pair. Else, two nodes of the
//!   same kind are a pair: their children align by the same rule. A child at the same place of
//!   two nodes of the same kind is the case of a list of one element.
//! - Each other run between two such pairs aligns by one longest common run of its token
//!   texts. A run with elements of one side only changes as a whole: a whole added or removed
//!   element is one run of changed tokens with its separator.
//!
//! The alignment applies when the tokens of each side of the site are in one file and in the
//! order of the file, and when it pairs as many tokens as one longest common run of the token
//! texts of the site (a chain of calls nests to the left, so a tree can pair less); else the
//! site aligns by that longest common run.

use std::collections::BTreeMap;

use semilla_syntax::rs::{NodeOrToken, SyntaxElement};

use crate::source::Source;
use crate::stmttokens::Align;

/// The tree alignment of one site: the sources of the two sides and the place of each token of
/// the site in its list.
pub(crate) struct TreeAlign<'s> {
    old: &'s Source,
    new: &'s Source,
    /// The place in the old list of the site of each old token, by its index in the file.
    old_at: BTreeMap<usize, usize>,
    /// The place in the new list of the site of each new token, by its index in the file.
    new_at: BTreeMap<usize, usize>,
    /// The pairs of the alignment: (place in the new list, place in the old list), in order.
    pairs: Vec<(usize, usize)>,
}

/// One element of a list: its token range and the element.
type Element = ((usize, usize), SyntaxElement);

impl<'s> TreeAlign<'s> {
    /// The pairs (place in the new list, place in the old list) of the tokens of a site with
    /// equal text, by the trees; `None` when a side is not one run of one file in order.
    pub(crate) fn pairs((old, new): (&'s Source, &'s Source), (old_toks, new_toks): (&[usize], &[usize])) -> Option<Vec<(usize, usize)>> {
        let ordered = |toks: &[usize]| toks.windows(2).all(|pair| pair[0] < pair[1]);
        if !ordered(old_toks) || !ordered(new_toks) {
            return None;
        }
        let (old_first, old_last) = (*old_toks.first()?, *old_toks.last()?);
        let (new_first, new_last) = (*new_toks.first()?, *new_toks.last()?);
        let mut align = TreeAlign {
            old,
            new,
            old_at: old_toks.iter().enumerate().map(|(k, tok)| (*tok, k)).collect(),
            new_at: new_toks.iter().enumerate().map(|(k, tok)| (*tok, k)).collect(),
            pairs: Vec::new(),
        };
        let root = |src: &Source, (lo, hi): (usize, usize)| {
            let element = src.covering(lo, hi);
            vec![(src.tok_range(&element), element)]
        };
        align.lists(&root(old, (old_first, old_last + 1)), &root(new, (new_first, new_last + 1)));
        Some(align.pairs)
    }

    /// The text of the tokens of a range, joined by a space.
    fn text(src: &Source, (lo, hi): (usize, usize)) -> String {
        src.tokens.toks[lo..hi].iter().map(|tok| tok.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// The children of an element that hold a token, with their token ranges.
    fn children(src: &Source, element: &SyntaxElement) -> Vec<Element> {
        let NodeOrToken::Node(node) = element else {
            return Vec::new();
        };
        let children = node.children_with_tokens().map(|child| (src.tok_range(&child), child));
        children.filter(|((lo, hi), _)| hi > lo).collect()
    }

    /// Aligns two lists of elements: equal elements pair, and each run between them aligns by
    /// [`TreeAlign::run`].
    fn lists(&mut self, olds: &[Element], news: &[Element]) {
        let texts = |src: &Source, list: &[Element]| -> Vec<String> { list.iter().map(|(range, _)| TreeAlign::text(src, *range)).collect() };
        let (old_texts, new_texts) = (texts(self.old, olds), texts(self.new, news));
        let (old_refs, new_refs): (Vec<&str>, Vec<&str>) = (
            old_texts.iter().map(String::as_str).collect(),
            new_texts.iter().map(String::as_str).collect(),
        );
        let equal = Align::pairs(&new_refs, &old_refs);
        let ends = equal.iter().copied().map(Some).chain(std::iter::once(None));
        ends.fold((0, 0), |(new_from, old_from), end| {
            let (new_to, old_to) = end.unwrap_or((news.len(), olds.len()));
            self.run(&olds[old_from..old_to], &news[new_from..new_to]);
            if let Some((n, o)) = end {
                self.same(olds[o].0, news[n].0);
            }
            (new_to + 1, old_to + 1)
        });
    }

    /// Aligns a run of elements between two equal elements. One old and one new node: when the
    /// text of one of them equals a child of the other (a node that wraps it), that child is
    /// its pair; else two nodes of the same kind align their children. Each other run with
    /// elements on its two sides aligns by one longest common run of its token texts.
    fn run(&mut self, olds: &[Element], news: &[Element]) {
        match (olds, news) {
            ([], _) | (_, []) => {}
            ([(old_range, old @ NodeOrToken::Node(old_node))], [(new_range, new @ NodeOrToken::Node(new_node))]) => {
                let (old_kids, new_kids) = (TreeAlign::children(self.old, old), TreeAlign::children(self.new, new));
                let (old_text, new_text) = (TreeAlign::text(self.old, *old_range), TreeAlign::text(self.new, *new_range));
                let holds = |src: &Source, kids: &[Element], text: &str| kids.iter().any(|(range, _)| TreeAlign::text(src, *range) == text);
                if holds(self.new, &new_kids, &old_text) {
                    self.lists(olds, &new_kids);
                } else if holds(self.old, &old_kids, &new_text) {
                    self.lists(&old_kids, news);
                } else if old_node.kind() == new_node.kind() {
                    self.lists(&old_kids, &new_kids);
                } else {
                    self.tokens(*old_range, *new_range);
                }
            }
            _ => {
                let span = |list: &[Element]| (list[0].0.0, list[list.len() - 1].0.1);
                self.tokens(span(olds), span(news));
            }
        }
    }

    /// Pairs the tokens of two elements with equal text, one by one.
    fn same(&mut self, (old_lo, old_hi): (usize, usize), (new_lo, _): (usize, usize)) {
        let pairs = (0..old_hi - old_lo).filter_map(|k| Some((*self.new_at.get(&(new_lo + k))?, *self.old_at.get(&(old_lo + k))?)));
        let pairs: Vec<(usize, usize)> = pairs.collect();
        self.pairs.extend(pairs);
    }

    /// Pairs the tokens of the site in two token ranges by one longest common run of their texts.
    fn tokens(&mut self, (old_lo, old_hi): (usize, usize), (new_lo, new_hi): (usize, usize)) {
        let mine =
            |at: &BTreeMap<usize, usize>, (lo, hi): (usize, usize)| -> Vec<(usize, usize)> { at.range(lo..hi).map(|(tok, k)| (*tok, *k)).collect() };
        let (olds, news) = (mine(&self.old_at, (old_lo, old_hi)), mine(&self.new_at, (new_lo, new_hi)));
        let texts =
            |src: &'s Source, list: &[(usize, usize)]| -> Vec<&'s str> { list.iter().map(|(tok, _)| src.tokens.toks[*tok].text.as_str()).collect() };
        let pairs = Align::pairs(&texts(self.new, &news), &texts(self.old, &olds));
        self.pairs.extend(pairs.into_iter().map(|(n, o)| (news[n].1, olds[o].1)));
    }
}
