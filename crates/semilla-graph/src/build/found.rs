//! The places of the lines that go from one member to a different member.
//!
//! The statements give the old place and the new place of some lines. An item that goes to a
//! different file gives these places too. The lines of one place can have more than one member,
//! so each pair of members gets its own part of the place.

use std::cmp::Reverse;

use super::linediff::{Common, DiffLine, LineDiff};
use super::places::{Places, Spot};
use super::review::{Block, Change, CodeLine, Item, Line, Review, Statement};
use super::row::Side;
use super::trees::Trees;

/// The place of a move before the page has its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found<'a> {
    pub(super) step: usize,
    pub(super) spots: [Spot<'a>; 2],
    pub(super) blocks: [Block<'a>; 2],
}

/// The lines of one side of a place that are not blank.
struct End<'a>(Vec<EndLine<'a>>);

struct EndLine<'a> {
    line: u32,
    spot: Spot<'a>,
    text: &'a str,
    /// The text with no white space.
    key: String,
}

impl<'a> End<'a> {
    fn of(places: &Places<'a, '_>, trees: &Trees<'a>, side: Side, block: Block<'a>) -> Self {
        let texts = block.lines().map_while(|line| Some((line, trees.line(side, block.file, line)?)));
        let lines = texts.filter(|(_, text)| !text.trim().is_empty()).map(|(line, text)| EndLine {
            line,
            spot: places.of_text(side, block.file, line, text),
            text,
            key: text.split_whitespace().collect(),
        });
        End(lines.collect())
    }

    fn lines(&self) -> Vec<DiffLine<'_>> {
        let lines = self.0.iter().map(|line| DiffLine {
            key: &line.key,
            text: line.text,
        });
        lines.collect()
    }
}

impl<'a> Found<'a> {
    /// The moves in the order of the statements, and then the items with a different file. A
    /// move inside one member has no place of its own.
    pub(super) fn all(review: &Review<'a>, places: &Places<'a, '_>, trees: &Trees<'a>) -> Vec<Self> {
        let items = Self::items(&review.items, trees);
        let is_in_item = |blocks: &[Block<'a>; 2]| items.iter().any(|(_, item)| blocks[0].is_in(&item[0]) && blocks[1].is_in(&item[1]));
        let statements = review
            .statements
            .iter()
            .flat_map(|statement| statement.pairs.iter().map(|blocks| (statement.step, *blocks)));
        let blocks = statements.filter(|(_, blocks)| !is_in_item(blocks)).chain(items.iter().copied());
        let found = blocks.flat_map(|(step, blocks)| Self::of(places, trees, step, blocks));
        found.fold(Vec::new(), Self::add)
    }

    /// The step and the two places of each outermost item that goes to a different file.
    fn items(items: &[Item<'a>], trees: &Trees<'a>) -> Vec<(usize, [Block<'a>; 2])> {
        let moved = items.iter().filter_map(|item| {
            let [(_, new), (_, old)] = item.sites[..] else { return None };
            let [old, new] = [(Side::Old, old), (Side::New, new)].map(|(side, site)| Block {
                file: &site.item.file,
                first: trees.first_line(side, &site.item.file, site.first),
                last: site.last,
            });
            (trees.new_path(old.file) != new.file).then_some((item.step?, [old, new]))
        });
        let mut moved: Vec<(usize, [Block<'a>; 2])> = moved.collect();
        moved.sort_by_key(|(_, [_, new])| (new.file, new.first, Reverse(new.last)));
        moved
            .into_iter()
            .fold(Vec::new(), |mut outer: Vec<(usize, [Block<'a>; 2])>, (step, blocks)| {
                let is_inner = outer
                    .last()
                    .is_some_and(|(_, last)| blocks[0].is_in(&last[0]) && blocks[1].is_in(&last[1]));
                if !is_inner {
                    outer.push((step, blocks));
                }
                outer
            })
    }

    /// The parts of a place, one for each pair of members. A part starts and ends at lines with
    /// a common text. Brackets alone are no part.
    fn of(places: &Places<'a, '_>, trees: &Trees<'a>, step: usize, blocks: [Block<'a>; 2]) -> Vec<Self> {
        let [old, new] = [(Side::Old, blocks[0]), (Side::New, blocks[1])].map(|(side, block)| End::of(places, trees, side, block));
        let pairs: Vec<([&EndLine<'a>; 2], Common)> = LineDiff::of(&old.lines(), &new.lines(), true)
            .pairs
            .into_iter()
            .map(|([before, after], common)| ([&old.0[before], &new.0[after]], common))
            .collect();
        let parts = pairs.chunk_by(|(a, _), (b, _)| a[0].spot == b[0].spot && a[1].spot == b[1].spot);
        let parts = parts.filter(|part| part[0].0[0].spot != part[0].0[1].spot && part.iter().any(|(_, common)| *common == Common::Word));
        let found = parts.map(|part| {
            let (first, last) = (part[0].0, part[part.len() - 1].0);
            let block = |side: usize| Block {
                file: blocks[side].file,
                first: first[side].line,
                last: last[side].line,
            };
            Found {
                step,
                spots: first.map(|line| line.spot),
                blocks: [block(0), block(1)],
            }
        });
        found.collect()
    }

    /// This move with a next move, if the next blocks start directly after these blocks.
    fn joined(&self, next: &Self) -> Option<Self> {
        let [old, new] = [0, 1].map(|end| self.blocks[end].joined(&next.blocks[end]));
        (self.step == next.step && self.spots == next.spots).then_some(Found {
            blocks: [old?, new?],
            ..*self
        })
    }

    fn add(mut found: Vec<Self>, next: Self) -> Vec<Self> {
        if found.iter().any(|known| (known.spots, known.blocks) == (next.spots, next.blocks)) {
            return found;
        }
        match found.last_mut().and_then(|last| last.joined(&next).map(|joined| (last, joined))) {
            Some((last, joined)) => *last = joined,
            None => found.push(next),
        }
        found
    }

    /// The lines that leave the old place and the lines that arrive at the new place.
    pub(super) fn statement(&self, trees: &Trees<'a>) -> Statement<'a> {
        let ends = [(Change::Left, self.blocks[0]), (Change::Arrived, self.blocks[1])];
        let lines = ends.into_iter().flat_map(|(change, block)| {
            let texts = block
                .lines()
                .filter_map(move |line| Some((line, trees.line(change.side(), block.file, line)?)));
            let texts = texts.filter(|(_, text)| !text.trim().is_empty());
            texts.map(move |(line, text)| Line::Code(CodeLine::full(change, block.file, line, text)))
        });
        Statement::found(self.step, lines.collect())
    }
}
