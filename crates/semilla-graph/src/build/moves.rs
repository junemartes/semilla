//! The two ends of each block of lines that goes from one member to a different member.

use std::collections::{BTreeSet, HashSet};

use anyhow::{Result, bail};

use super::block::Block as Lines;
use super::block::Language;
use super::cards::{Card, Cards, Sources};
use super::diff::{Sequences, Step};
use super::places::Places;
use super::review::{Block, Review};
use super::row::{Class, Code, Paint, Range, Row, Side};
use super::text::{SourceText, WordChar};

/// One move. The first end is in the old tree, and the second end is in the new tree.
pub(super) struct Move<'a>(pub(super) [End<'a>; 2]);

pub(super) struct End<'a> {
    pub(super) side: Side,
    pub(super) member: usize,
    pub(super) block: Block<'a>,
    /// The text of the block with the changes on the way.
    pub(super) rows: Vec<Row>,
}

/// The place of a move before the page has its rows.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Found<'a> {
    members: [usize; 2],
    blocks: [Block<'a>; 2],
}

impl<'a> Found<'a> {
    /// The move of the two blocks. A move inside one member has no place of its own.
    fn of(sources: Sources<'a, '_>, places: &Places<'a>, blocks: [Block<'a>; 2]) -> Result<Option<Self>> {
        let member = |side, block: &Block<'a>| {
            let home = places.of_line(side, block.file, block.first);
            sources.project.known_member(home, block.file)
        };
        match [member(Side::Old, &blocks[0]), member(Side::New, &blocks[1])] {
            [old, new] if old == new => Ok(None),
            [Some(old), Some(new)] => Ok(Some(Found { members: [old, new], blocks })),
            [old, _] => {
                let block = if old.is_none() { &blocks[0] } else { &blocks[1] };
                bail!("a move at {}:{} has no member with a change", block.file, block.first)
            }
        }
    }

    /// This move with a next move, if the next blocks start directly after these blocks.
    fn joined(&self, next: &Self) -> Option<Self> {
        let [old, new] = [0, 1].map(|end| self.blocks[end].joined(&next.blocks[end]));
        (self.members == next.members).then_some(Found {
            members: self.members,
            blocks: [old?, new?],
        })
    }

    fn add(mut found: Vec<Self>, next: Self) -> Vec<Self> {
        if found.contains(&next) {
            return found;
        }
        match found.last_mut().and_then(|last| last.joined(&next).map(|joined| (last, joined))) {
            Some((last, joined)) => *last = joined,
            None => found.push(next),
        }
        found
    }
}

/// A changed line: its tree, its file, and its number.
type Changed<'a> = (Side, &'a str, u32);

/// The words and the signs of some lines.
struct Words<'a> {
    texts: Vec<&'a str>,
    /// The line and the characters of each word.
    places: Vec<(usize, Range)>,
}

impl<'a> Words<'a> {
    fn of(lines: &[&'a str]) -> Self {
        let words = lines
            .iter()
            .enumerate()
            .flat_map(|(line, text)| Self::of_line(text).into_iter().map(move |(range, word)| (word, (line, range))));
        let (texts, places) = words.unzip();
        Words { texts, places }
    }

    /// Each word, and each other character that is not white space.
    fn of_line(line: &'a str) -> Vec<(Range, &'a str)> {
        let runs = line.runs().flat_map(|run| {
            let is_word = run.starts_with(WordChar::in_word);
            let parts: Vec<&str> = if is_word {
                vec![run]
            } else {
                run.split_inclusive(|_: char| true).collect()
            };
            parts
        });
        let placed = runs.scan(0, |end, part| {
            let start = *end;
            *end += part.chars().count();
            Some(([start, *end], part))
        });
        placed.filter(|(_, part)| !part.trim().is_empty()).collect()
    }

    /// The changed characters of each line.
    fn changed(&self, lines: usize, steps: impl Iterator<Item = std::ops::Range<usize>>) -> Vec<Vec<Range>> {
        let mut changed = vec![Vec::new(); lines];
        for (line, range) in steps.flatten().map(|word| self.places[word]) {
            changed[line].push(range);
        }
        changed
    }
}

impl<'a> Sources<'a, '_> {
    /// The moves of the statements. In the card of each end, the move replaces its lines.
    pub(super) fn moves(self, review: &Review<'a>, places: &Places<'a>, cards: &mut Cards) -> Result<Vec<Move<'a>>> {
        let blocks = review.statements.iter().flat_map(|statement| &statement.moves);
        let found = blocks
            .filter_map(|blocks| Found::of(self, places, *blocks).transpose())
            .collect::<Result<Vec<_>>>()?;
        let changed: HashSet<Changed<'a>> = review.changed().map(|code| (code.tree(), code.file, code.line)).collect();
        let found = found.into_iter().fold(Vec::new(), Found::add);
        let moves: Vec<Move<'a>> = found.iter().map(|found| self.moved(found, &changed)).collect();
        let ends = || {
            moves
                .iter()
                .enumerate()
                .flat_map(|(number, one)| one.0.iter().map(move |end| (number, end)))
        };
        ends().try_for_each(|(number, end)| match cards.get_mut(&end.member) {
            Some(card) => {
                card.add_move(number, end);
                Ok(())
            }
            None => bail!("a move at {}:{} has a member with no change", end.block.file, end.block.first),
        })?;
        // A later move can use a note of an earlier move as its place.
        for card in ends().map(|(_, end)| end.member).collect::<BTreeSet<_>>() {
            cards.entry(card).and_modify(Card::remove_move_notes);
        }
        Ok(moves)
    }

    fn moved(self, found: &Found<'a>, changed: &HashSet<Changed<'_>>) -> Move<'a> {
        let [before, after] = [Side::Old, Side::New].map(|side| {
            let block = &found.blocks[side as usize];
            let lines = self.trees.split(side, block.file);
            let first = (block.first as usize).saturating_sub(1).min(lines.len());
            &lines[first..lines.len().min(block.last as usize).max(first)]
        });
        let (old, new) = (Words::of(before), Words::of(after));
        let steps = Sequences::new(&old.texts, &new.texts).steps();
        let different = || {
            steps.iter().filter_map(|step| match step {
                Step::Equal(_) => None,
                Step::Change(old, new) => Some((old.clone(), new.clone())),
            })
        };
        let ranges = [
            old.changed(before.len(), different().map(|(old, _)| old)),
            new.changed(after.len(), different().map(|(_, new)| new)),
        ];
        let end = |side: Side, lines: &[&'a str]| End {
            side,
            member: found.members[side as usize],
            block: found.blocks[side as usize],
            rows: self.end_rows(side, &found.blocks[side as usize], lines, &ranges[side as usize], changed),
        };
        Move([end(Side::Old, before), end(Side::New, after)])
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
    /// True when a row of the card shows a line of this end.
    fn has(&self, row: &Row) -> bool {
        let line = match (self.side, row.class, row.old_line) {
            (_, Class::Note, _) | (Side::New, _, Some(_)) | (Side::Old, _, None) => return false,
            (Side::New, _, None) => row.line,
            (Side::Old, _, Some(line)) => line,
        };
        self.block.lines().contains(&line)
    }
}

impl Card {
    /// The move goes to the first of its lines, or else to its first note.
    fn add_move(&mut self, number: usize, end: &End<'_>) {
        self.moved[match end.side {
            Side::New => 0,
            Side::Old => 1,
        }] += end.block.size();
        let first = self.rows.iter().position(|row| end.has(row));
        let at = first.or_else(|| self.rows.iter().position(Row::is_move_note)).unwrap_or(0);
        let (line, indent) = self.rows.get(at).map_or((0, 0), |row| (row.line, row.code.indent));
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
