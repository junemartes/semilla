//! The control flow boxes of a card, with the rows that each box shows.
//!
//! A flow has places of the source. This module changes the places to rows. When two boxes
//! share a row, each box gets a piece of the row, and the piece has a number after the numbers
//! of the rows.

use std::collections::HashMap;

use super::row::{Class, Range, Row};
use super::text::SourceText;
use crate::flow::{BoxKind, Exit, FlowBox, FunctionFlow, HeadChain, Lane, Span, Spot};

/// The boxes of a card. A list of rows has pairs: the first row and the last row.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CardFlow<'a> {
    /// The rows of the head of the function.
    pub(super) entry: Vec<usize>,
    pub(super) boxes: Vec<RowBox<'a>>,
    /// The rows with a `return` of an inner function that has no box.
    pub(super) inner_returns: Vec<usize>,
    /// Each piece of a row: the row, and its characters in units of UTF-16.
    pub(super) pieces: Vec<(usize, Range)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RowBox<'a> {
    pub(super) kind: BoxKind,
    pub(super) head: Vec<usize>,
    pub(super) lanes: Vec<RowLane<'a>>,
    pub(super) exit: Exit,
    pub(super) chains: Vec<RowChain<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RowLane<'a> {
    pub(super) label: &'a str,
    pub(super) head: Vec<usize>,
    pub(super) boxes: Vec<RowBox<'a>>,
    pub(super) ends: bool,
    pub(super) falls: bool,
    pub(super) tail: Vec<usize>,
    pub(super) chains: Vec<RowChain<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RowChain<'a> {
    pub(super) calls: Vec<RowLane<'a>>,
    pub(super) after: Vec<usize>,
}

/// Some characters of a row, without the white space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    row: usize,
    first: usize,
    last: usize,
    /// The count of the characters of the full row.
    size: usize,
}

/// A row with a place in the new text.
struct Placed {
    row: usize,
    first: Spot,
    last: Spot,
    /// The boxes have the characters before this place.
    done: Spot,
    /// The characters with no white space.
    text: Vec<char>,
}

/// The number of a list of pieces.
type List = usize;

/// The same boxes with lists of pieces.
struct Taken<'a> {
    kind: BoxKind,
    head: List,
    lanes: Vec<TakenLane<'a>>,
    exit: Exit,
    chains: Vec<TakenChain<'a>>,
}

struct TakenLane<'a> {
    label: &'a str,
    head: List,
    boxes: Vec<Taken<'a>>,
    ends: bool,
    falls: bool,
    tail: List,
    chains: Vec<TakenChain<'a>>,
}

struct TakenChain<'a> {
    calls: Vec<TakenLane<'a>>,
    after: List,
}

/// The way from the places of a flow to the rows of a card.
struct Boxes<'r> {
    rows: &'r [Row],
    /// The rows with a place, in the order of the places.
    placed: Vec<Placed>,
    lists: Vec<Vec<Piece>>,
    /// The lists that have a piece of a row, in the order of the pieces.
    homes: HashMap<usize, Vec<(List, Piece)>>,
}

impl Piece {
    /// A row with no place of its own.
    fn whole(row: usize) -> Piece {
        Piece {
            row,
            first: 0,
            last: 0,
            size: 0,
        }
    }
}

impl Placed {
    /// The rows with a place in the new text. A deleted line, a note, and a move have no place.
    fn of(rows: &[Row]) -> Vec<Placed> {
        let mut ends: HashMap<u32, u32> = HashMap::new();
        let shown = rows.iter().enumerate().filter(|(_, row)| !row.has_no_place());
        let placed = shown.filter_map(|(number, row)| {
            let text: Vec<char> = row.code.text.chars().filter(|ch| !ch.is_whitespace()).collect();
            let end = ends.entry(row.line).or_default();
            let first = Spot { line: row.line, at: *end };
            *end = end.checked_add(u32::try_from(text.len()).ok()?)?;
            Some(Placed {
                row: number,
                first,
                last: Spot { line: row.line, at: *end },
                done: first,
                text,
            })
        });
        let mut placed: Vec<Placed> = placed.filter(|placed| !placed.text.is_empty()).collect();
        placed.sort_by_key(|placed| (placed.first, placed.last, placed.row));
        placed
    }

    /// The count of the characters before a place in the row.
    fn column(&self, spot: Spot) -> usize {
        // The place is in the row, so it is not before the first place of the row.
        (spot.at - self.first.at) as usize
    }

    /// True when a part of the row has only closing brackets, or only the word `else` with its
    /// brackets: the frame of a box shows them.
    fn is_closing(&self, first: Spot, last: Spot) -> bool {
        let text: String = self.text[self.column(first)..self.column(last)].iter().collect();
        let rest = text.trim_start_matches(|ch| "])};,".contains(ch));
        rest.is_empty() || matches!(rest.strip_prefix("else"), Some("" | "{" | ":"))
    }

    /// Takes the characters in a range that no box has. The characters before the range go with
    /// them, except closing brackets.
    fn take(&mut self, Span(from, to): Span) -> Option<(Piece, bool)> {
        let from = self.done.max(from);
        let last = self.last.min(to);
        if from >= last {
            return None;
        }
        let first = if self.is_closing(self.done, from) { from } else { self.done };
        self.done = last;
        let piece = Piece {
            row: self.row,
            first: self.column(first),
            last: self.column(last),
            size: self.text.len(),
        };
        Some((piece, self.is_closing(first, last)))
    }
}

impl Row {
    fn has_no_place(&self) -> bool {
        matches!(self.class, Class::Deleted | Class::Note | Class::Move(_))
    }
}

impl<'a> CardFlow<'a> {
    pub(super) fn of(flow: &'a FunctionFlow, rows: &[Row]) -> Self {
        let mut boxes = Boxes {
            rows,
            placed: Placed::of(rows),
            lists: Vec::new(),
            homes: HashMap::new(),
        };
        let head = Span(Spot { line: 0, at: 0 }, flow.body);
        let entry = boxes.take(&[head]);
        let mut taken = boxes.flow(&flow.boxes);
        let rest = boxes.add_others();
        if !rest.is_empty() {
            taken.push(Taken {
                kind: BoxKind::Run,
                head: boxes.list(rest),
                lanes: Vec::new(),
                exit: Exit::Next,
                chains: Vec::new(),
            });
        }
        let mut numbers = Numbers {
            boxes: &boxes,
            pieces: Vec::new(),
        };
        CardFlow {
            entry: numbers.list(entry),
            boxes: numbers.boxes(taken),
            inner_returns: (0..rows.len()).filter(|&row| flow.inner_returns.contains(&rows[row].line)).collect(),
            pieces: numbers
                .pieces
                .into_iter()
                .map(|(row, range)| (row, rows[row].code.units(range)))
                .collect(),
        }
    }
}

impl Boxes<'_> {
    fn list(&mut self, pieces: Vec<Piece>) -> List {
        self.lists.push(pieces);
        self.lists.len() - 1
    }

    /// The pieces of the rows in some ranges. A closing bracket at the start stays out: the
    /// frame of the box above shows it.
    fn take(&mut self, ranges: &[Span]) -> List {
        let list = self.lists.len();
        let taken: Vec<(Piece, bool)> = ranges.iter().flat_map(|&range| self.take_range(range)).collect();
        let pieces: Vec<Piece> = taken
            .into_iter()
            .skip_while(|(_, is_closing)| *is_closing)
            .map(|(piece, _)| piece)
            .collect();
        for piece in &pieces {
            self.homes.entry(piece.row).or_default().push((list, *piece));
        }
        self.list(pieces)
    }

    /// The pieces in one range, and if each one has only closing brackets.
    fn take_range(&mut self, range: Span) -> Vec<(Piece, bool)> {
        // The row before the first place can have a part in the range.
        let start = self.placed.partition_point(|placed| placed.first < range.0).saturating_sub(1);
        let rows = self.placed[start..].iter_mut().take_while(|placed| placed.first < range.1);
        rows.filter_map(|placed| placed.take(range)).collect()
    }

    /// Two boxes can share a row, so the order of the calls gives the order of the pieces: the
    /// head, the chains in it, the inner boxes, and the tail.
    fn flow<'a>(&mut self, flow: &'a [FlowBox]) -> Vec<Taken<'a>> {
        let taken = flow.iter().map(|one| {
            let head = self.take(&one.head);
            let chains = self.chains(&one.chains);
            Taken {
                kind: one.kind,
                head,
                chains,
                lanes: self.lanes(&one.lanes),
                exit: one.exit,
            }
        });
        taken.collect()
    }

    fn lanes<'a>(&mut self, lanes: &'a [Lane]) -> Vec<TakenLane<'a>> {
        let taken = lanes.iter().map(|lane| {
            let head = self.take(&lane.head);
            let chains = self.chains(&lane.chains);
            let boxes = self.flow(&lane.boxes);
            TakenLane {
                label: &lane.label,
                head,
                boxes,
                ends: lane.ends,
                falls: lane.falls,
                tail: self.take(&lane.tail),
                chains,
            }
        });
        taken.collect()
    }

    fn chains<'a>(&mut self, chains: &'a [HeadChain]) -> Vec<TakenChain<'a>> {
        let taken = chains.iter().map(|chain| {
            let calls = self.lanes(&chain.calls);
            TakenChain {
                calls,
                after: self.take(&chain.after),
            }
        });
        taken.collect()
    }

    /// Puts each row with no place next to its line. Returns the rows that no box has.
    fn add_others(&mut self) -> Vec<Piece> {
        let others: Vec<usize> = (0..self.rows.len()).filter(|&row| self.rows[row].has_no_place()).collect();
        let mut rest: Vec<usize> = others.into_iter().filter(|&row| !self.add_other(row)).collect();
        let left = self
            .placed
            .iter()
            .filter(|placed| placed.done < placed.last && !placed.is_closing(placed.done, placed.last));
        rest.extend(left.map(|placed| placed.row));
        rest.into_iter()
            .map(|row| Piece {
                last: 1,
                size: 1,
                ..Piece::whole(row)
            })
            .collect()
    }

    /// Puts a row before the next row with the same line, or after the last row in a box. Returns
    /// false when no box has a row before it.
    fn add_other(&mut self, row: usize) -> bool {
        let line = self.rows[row].line;
        let mut same_line = (row + 1..self.rows.len()).take_while(|&next| self.rows[next].line == line);
        let next = same_line.find_map(|next| self.homes.get(&next)?.first());
        let before = || (0..row).rev().find_map(|before| self.homes.get(&before)?.last());
        let next = next.map(|&(list, piece)| (list, piece, 0));
        let Some((list, piece, after)) = next.or_else(|| before().map(|&(list, piece)| (list, piece, 1))) else {
            return false;
        };
        let pieces = &mut self.lists[list];
        let at = pieces.iter().position(|other| *other == piece).map_or(pieces.len(), |at| at + after);
        pieces.insert(at, Piece::whole(row));
        self.homes.insert(row, vec![(list, Piece::whole(row))]);
        true
    }
}

/// The numbers of the rows and of the pieces.
struct Numbers<'b, 'r> {
    boxes: &'b Boxes<'r>,
    pieces: Vec<(usize, Range)>,
}

impl Numbers<'_, '_> {
    /// The rows of a list as pairs: the first row and the last row.
    fn list(&mut self, list: List) -> Vec<usize> {
        let rows: Vec<usize> = self.boxes.lists[list].iter().map(|piece| self.number(piece)).collect();
        rows.chunk_by(|a, b| a + 1 == *b).flat_map(|run| [run[0], run[run.len() - 1]]).collect()
    }

    fn number(&mut self, piece: &Piece) -> usize {
        if piece.first == 0 && piece.last == piece.size {
            return piece.row;
        }
        let code = &self.boxes.rows[piece.row].code;
        let solid = code.text.solid();
        let first = if piece.first == 0 { 0 } else { solid[piece.first] };
        let last = if piece.last == piece.size {
            code.size()
        } else {
            solid[piece.last - 1] + 1
        };
        self.pieces.push((piece.row, [first, last]));
        self.boxes.rows.len() + self.pieces.len() - 1
    }

    /// A box with no row is not on the page: a move shows its code.
    fn boxes<'a>(&mut self, boxes: Vec<Taken<'a>>) -> Vec<RowBox<'a>> {
        let numbered = boxes.into_iter().map(|taken| RowBox {
            kind: taken.kind,
            head: self.list(taken.head),
            lanes: self.lanes(taken.lanes),
            exit: taken.exit,
            chains: self.chains(taken.chains),
        });
        numbered
            .filter(|shown| !shown.head.is_empty() || shown.lanes.iter().any(|lane| !lane.head.is_empty() || !lane.boxes.is_empty()))
            .collect()
    }

    fn lanes<'a>(&mut self, lanes: Vec<TakenLane<'a>>) -> Vec<RowLane<'a>> {
        let numbered = lanes.into_iter().map(|lane| RowLane {
            label: lane.label,
            head: self.list(lane.head),
            boxes: self.boxes(lane.boxes),
            ends: lane.ends,
            falls: lane.falls,
            tail: self.list(lane.tail),
            chains: self.chains(lane.chains),
        });
        numbered.collect()
    }

    fn chains<'a>(&mut self, chains: Vec<TakenChain<'a>>) -> Vec<RowChain<'a>> {
        let numbered = chains.into_iter().map(|chain| RowChain {
            calls: self.lanes(chain.calls),
            after: self.list(chain.after),
        });
        numbered.collect()
    }
}
