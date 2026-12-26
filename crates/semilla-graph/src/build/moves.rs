//! The two ends of each block of lines that goes from one member to a different member.

use std::collections::{BTreeSet, HashSet};

use super::block::Block as Lines;
use super::block::Language;
use super::cards::{Card, Cards, Sources};
use super::found::Found;
use super::review::{Block, Change, Review};
use super::row::{Class, Code, Paint, Range, Row, Side};
use super::text::SourceText;
use super::words::{WordDiff, Words};

/// One move. The first end is in the old tree, and the second end is in the new tree.
pub(super) struct Move<'a>(pub(super) [End<'a>; 2]);

pub(super) struct End<'a> {
    pub(super) side: Side,
    pub(super) member: usize,
    pub(super) block: Block<'a>,
    /// The text of the block with the changes on the way.
    pub(super) rows: Vec<Row>,
}

/// A changed line: its tree, its file, and its number.
type Changed<'a> = (Side, &'a str, u32);

impl<'a> Sources<'a, '_> {
    /// The rows of the moves. In the card of each end, the move replaces its lines.
    pub(super) fn moves(self, review: &Review<'a>, found: &[Found<'a>], cards: &mut Cards) -> Vec<Move<'a>> {
        let changed: HashSet<Changed<'a>> = review
            .changed()
            .filter(|code| matches!(code.change, Change::Added | Change::Removed))
            .map(|code| (code.side(), code.file, code.line))
            .collect();
        let moves: Vec<Move<'a>> = found.iter().filter_map(|found| self.moved(found, &changed)).collect();
        let ends = || {
            moves
                .iter()
                .enumerate()
                .flat_map(|(number, one)| one.0.iter().map(move |end| (number, end)))
        };
        ends().for_each(|(number, end)| {
            cards.entry(end.member).and_modify(|card| card.add_move(number, end, &moves));
        });
        for card in ends().map(|(_, end)| end.member).collect::<BTreeSet<_>>() {
            cards.entry(card).and_modify(Card::remove_move_notes);
        }
        moves
    }

    fn moved(self, found: &Found<'a>, changed: &HashSet<Changed<'_>>) -> Option<Move<'a>> {
        let texts = [Side::Old, Side::New].map(|side| {
            let block = &found.blocks[side as usize];
            let lines = self.trees.split(side, block.file);
            let first = (block.first as usize).saturating_sub(1).min(lines.len());
            &lines[first..lines.len().min(block.last as usize).max(first)]
        });
        let ranges = WordDiff::of(&Words::of(texts[0]), &Words::of(texts[1])).alone;
        let end = |side: Side| {
            let at = side as usize;
            Some(End {
                side,
                member: self.project.known_member(found.spots[at])?,
                block: found.blocks[at],
                rows: self.end_rows(side, &found.blocks[at], texts[at], &ranges[at], changed),
            })
        };
        Some(Move([end(Side::Old)?, end(Side::New)?]))
    }

    /// The rows of one end. A line with no change on the way has its own class.
    fn end_rows(self, side: Side, block: &Block<'a>, texts: &[&'a str], ranges: &[Vec<Range>], changed: &HashSet<Changed<'_>>) -> Vec<Row> {
        let laid = Lines::lay(texts, Language::of(block.file));
        let full = laid.iter().flatten().filter(|laid| !laid.text.is_empty());
        let low = full.map(|laid| laid.indent).min().unwrap_or(0);
        let source = block.lines().zip(texts).zip(ranges);
        let rows = source.zip(laid).flat_map(|(((line, text), ranges), laid)| {
            let is_changed = !ranges.is_empty() && changed.contains(&(side, block.file, line));
            let cut = text.indent();
            let ranges: Vec<Range> = ranges.iter().map(|range| range.map(|at| at.saturating_sub(cut))).collect();
            let (own_class, links) = match side {
                Side::Old => (Class::Deleted, Vec::new()),
                Side::New => (Class::Added, self.names.links_of_text(self.trees, block.file, line, text)),
            };
            let paint = Paint {
                text: text.trim(),
                changed: &ranges,
                links: &links,
            };
            let row = move |mut code: Code| {
                code.indent = code.indent.saturating_sub(low);
                Row {
                    class: if is_changed { own_class } else { Class::Moved },
                    code,
                    line,
                    old_line: (side == Side::Old).then_some(line),
                }
            };
            paint.rows(laid).into_iter().map(row)
        });
        rows.collect()
    }
}

impl Row {
    /// True for a note that says where the lines of a move go. The rows of the move show it.
    fn is_move_note(&self) -> bool {
        let texts = ["moved to ", "moved from ", "changed on the way", "kept inside"];
        self.class == Class::Note && texts.iter().any(|text| self.code.text.contains(text))
    }
}

impl End<'_> {
    /// True when a row of the card shows a line of this end. The row of a move shows the lines of
    /// that move.
    fn has(&self, row: &Row) -> bool {
        let line = match (self.side, row.class, row.old_line) {
            (_, Class::Note | Class::Move(_), _) | (Side::New, _, Some(_)) | (Side::Old, _, None) => return false,
            (Side::New, _, None) => row.line,
            (Side::Old, _, Some(line)) => line,
        };
        self.block.lines().contains(&line)
    }
}

impl Card {
    /// The move goes to the first of its lines. An earlier move can have all these lines: then
    /// this move goes after the earlier move.
    fn add_move(&mut self, number: usize, end: &End<'_>, moves: &[Move<'_>]) {
        self.moved[match end.side {
            Side::New => 0,
            Side::Old => 1,
        }] += end.block.size();
        if end.side == Side::New {
            self.arrived.retain(|line| !end.block.lines().contains(line));
        }
        let has_lines = |row: &Row| match row.class {
            Class::Move(other) => moves[other]
                .0
                .iter()
                .any(|other| other.side == end.side && other.block.overlaps(&end.block)),
            _ => false,
        };
        let first = self.rows.iter().position(|row| end.has(row));
        let earlier = self.rows.iter().rposition(has_lines);
        let at = first.or_else(|| Some(earlier? + 1)).unwrap_or(0);
        let near = first.or(earlier).and_then(|row| self.rows.get(row)).or_else(|| self.rows.first());
        let (line, indent) = near.map_or((0, 0), |row| (row.line, row.code.indent));
        self.rows.retain(|row| !end.has(row));
        let row = Row {
            class: Class::Move(number),
            code: Code::plain(indent, String::new()),
            line,
            old_line: None,
        };
        self.rows.insert(at, row);
    }

    fn remove_move_notes(&mut self) {
        self.rows.retain(|row| !row.is_move_note());
    }
}
