//! The place of a source line on the map.

use std::collections::HashMap;

use super::review::{CodeLine, ItemKey, Kind, Review};
use super::row::Side;
use super::trees::Trees;

/// The place of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Home {
    /// The member of the innermost item.
    Member(usize),
    /// The lines of an `impl` block that no item in it has.
    Node(usize),
    /// The lines of a file that no item has.
    File,
}

/// The place of a line, and the file of its card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Spot<'a> {
    pub(super) home: Home,
    /// The path in the new tree, or the path of a removed file.
    pub(super) file: &'a str,
}

/// The members and the nodes of the items of the checked diff.
#[derive(Default)]
pub(super) struct ItemHomes<'a> {
    pub(super) members: HashMap<ItemKey<'a>, usize>,
    pub(super) nodes: HashMap<ItemKey<'a>, usize>,
}

/// The lines of one item in one tree.
#[derive(Clone, Copy, Debug)]
struct Span<'a> {
    first: u32,
    last: u32,
    kind: Kind,
    item: ItemKey<'a>,
}

/// The items of each file of the two trees.
///
/// An item that goes to a different file has only its new place: its old lines belong to what
/// was around it.
pub(super) struct Places<'a, 'r> {
    pub(super) trees: &'r Trees<'a>,
    homes: ItemHomes<'a>,
    spans: HashMap<(Side, &'a str), Vec<Span<'a>>>,
}

impl Span<'_> {
    fn has(&self, line: u32) -> bool {
        self.first <= line && line <= self.last
    }

    /// True when the other item is around this item.
    fn is_in(&self, outer: &Self) -> bool {
        outer.first <= self.first && self.last <= outer.last
    }
}

impl<'a, 'r> Places<'a, 'r> {
    /// The most lines between a comment and the item under it.
    const COMMENT: u32 = 40;

    pub(super) fn of(review: &Review<'a>, homes: ItemHomes<'a>, trees: &'r Trees<'a>) -> Self {
        let sites = review.items.iter().flat_map(|item| item.sites.iter().map(move |site| (item, site)));
        let sites = sites.filter(|(item, (side, site))| *side == Side::New || trees.new_path(&site.item.file) == item.file());
        let mut spans: HashMap<_, Vec<_>> = HashMap::new();
        sites.for_each(|(item, (side, site))| {
            spans.entry((*side, site.item.file.as_str())).or_default().push(Span {
                first: site.first,
                last: site.last,
                kind: site.kind,
                item: item.key(),
            });
        });
        Places { trees, homes, spans }
    }

    pub(super) fn of_code(&self, code: &CodeLine<'a>) -> Spot<'a> {
        self.of_text(code.side(), code.file, code.line, code.text)
    }

    /// The place of a line with this text.
    pub(super) fn of_text(&self, side: Side, file: &'a str, line: u32, text: &str) -> Spot<'a> {
        let text = text.trim_start();
        let above_item = (text.starts_with("//") || text.starts_with("#[")) && !text.starts_with("//!");
        let home = if above_item {
            self.under_comment(self.spans(side, file), line)
        } else {
            None
        };
        home.map_or_else(|| self.of_line(side, file, line), |home| self.spot(side, file, home))
    }

    fn spot(&self, side: Side, file: &'a str, home: Home) -> Spot<'a> {
        let file = match side {
            Side::Old => self.trees.new_path(file),
            Side::New => file,
        };
        Spot { home, file }
    }

    fn spans(&self, side: Side, file: &'a str) -> &[Span<'a>] {
        self.spans.get(&(side, file)).map_or(&[], Vec::as_slice)
    }

    fn member(&self, span: &Span<'a>) -> Option<usize> {
        self.homes.members.get(&span.item).copied()
    }

    /// The place of an item on the map.
    fn home(&self, span: &Span<'a>) -> Option<Home> {
        let node = || self.homes.nodes.get(&span.item).copied().map(Home::Node);
        self.member(span).map(Home::Member).or_else(node)
    }

    /// The place of a comment or an attribute: the item with a card around it, or else the next
    /// item in the same block. A line above a field belongs to the type of the field.
    fn under_comment(&self, spans: &[Span<'a>], line: u32) -> Option<Home> {
        let around = spans.iter().filter(|span| span.has(line) && span.kind != Kind::Inner);
        // The first of the innermost items: `max_by_key` gives the last one.
        let around = around.rev().max_by_key(|span| span.first);
        let below = || {
            let near = |span: &&Span<'a>| span.first > line && span.first - line <= Self::COMMENT;
            let below = spans.iter().filter(near).min_by_key(|span| span.first);
            below
                .filter(|span| around.is_none_or(|around| span.is_in(around)))
                .and_then(|span| self.home(span))
        };
        around.and_then(|span| self.member(span)).map(Home::Member).or_else(below)
    }

    /// The place of the innermost item with a place on the map.
    pub(super) fn of_line(&self, side: Side, file: &'a str, line: u32) -> Spot<'a> {
        let spans = self.spans(side, file);
        let innermost = spans
            .iter()
            .enumerate()
            .filter(|(_, span)| span.has(line))
            .max_by_key(|(_, span)| span.first);
        // Each step goes to a wider item, or to an earlier item with the same lines.
        let outer = |&(at, inner): &(usize, &'_ Span<'a>)| {
            let wider = |&(other, span): &(usize, &Span<'a>)| inner.is_in(span) && (!span.is_in(inner) || other < at);
            spans.iter().enumerate().filter(wider).rev().max_by_key(|(_, span)| span.first)
        };
        let home = std::iter::successors(innermost, outer)
            .find_map(|(_, span)| self.home(span))
            .unwrap_or(Home::File);
        self.spot(side, file, home)
    }
}
