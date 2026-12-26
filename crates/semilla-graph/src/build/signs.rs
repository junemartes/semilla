//! The signs of the rows: what the page shows in place of some characters.

use std::collections::{HashMap, HashSet};

use super::Flows;
use super::names::Names;
use super::packages::SourcePath;
use super::row::{Range, Row, Side};
use super::text::SourceText;
use crate::flow::{FileFlow, Sign, Spot};

/// What the page shows in place of `size` characters after `at`. A size that goes past the end
/// of the row says that the sign has more rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RowSign<'a> {
    pub(super) at: usize,
    pub(super) size: usize,
    pub(super) letter: char,
    pub(super) more: More<'a>,
}

/// The third part of a sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum More<'a> {
    Nothing,
    /// The word that the page shows.
    Word(&'a str),
    /// The text that the page shows: a row, and the characters in it.
    Pieces(Vec<(usize, Range)>),
}

impl RowSign<'_> {
    /// The row continues the row before it when the page has the space.
    pub(super) const JOIN: RowSign<'static> = RowSign::on([0, 0], 'j');

    pub(super) const fn on([first, last]: Range, letter: char) -> Self {
        RowSign {
            at: first,
            size: last - first,
            letter,
            more: More::Nothing,
        }
    }

    /// The sign of a row with the positions of the page.
    fn in_units(self, row: &Row, rows: &[Row]) -> Self {
        let [first, last] = row.code.units([self.at, self.at + self.size]);
        let units = |(row, range): (usize, Range)| (row, rows[row].code.units(range));
        RowSign {
            at: first,
            size: last - first,
            more: match self.more {
                More::Pieces(pieces) => More::Pieces(pieces.into_iter().map(units).collect()),
                more => more,
            },
            ..self
        }
    }
}

/// The signs that some rows do not get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeftOut {
    Nothing,
    /// A card with no boxes keeps the words of the control flow, of the chains, and of the types.
    NoBoxes,
    /// The rows of a move have no boxes, but a chain in them has its signs.
    NewMove,
    /// A type in the old text has no name to tap.
    OldMove,
}

impl LeftOut {
    pub(super) fn has(self, letter: char) -> bool {
        match self {
            LeftOut::Nothing => "",
            LeftOut::NoBoxes => "rRxycmt",
            LeftOut::NewMove => "rRx",
            LeftOut::OldMove => "rRxt",
        }
        .contains(letter)
    }
}

/// The macros that take a format string, by the name and the number of the argument.
///
/// A macro takes a format string when, in each call of the project, the places in the string
/// match the arguments after it, and one call has a place.
pub(super) struct Formats<'a>(HashSet<(&'a str, u32)>);

impl<'a> Formats<'a> {
    pub(super) fn of(flows: &'a Flows) -> Self {
        let project = flows.new.iter().filter(|(path, _)| !path.in_library());
        let strings = || {
            project
                .clone()
                .flat_map(|(_, flow)| &flow.strings)
                .map(|string| ((string.name.as_str(), string.argument), string))
        };
        let different: HashSet<_> = strings()
            .filter(|(_, string)| string.places != string.after)
            .map(|(key, _)| key)
            .collect();
        let used = strings().filter(|(key, string)| string.places > 0 && !different.contains(key));
        Formats(used.map(|(key, _)| key).collect())
    }

    pub(super) fn has(&self, name: &str, argument: u32) -> bool {
        self.0.contains(&(name, argument))
    }
}

/// What gives the signs of the rows of one file.
#[derive(Clone, Copy)]
pub(super) struct Signs<'a, 'r> {
    pub(super) names: &'r Names<'a>,
    pub(super) formats: &'r Formats<'a>,
    pub(super) path: &'a str,
    pub(super) old: Option<&'a FileFlow>,
    pub(super) new: Option<&'a FileFlow>,
    pub(super) left_out: LeftOut,
}

/// A character of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Cell {
    pub(super) row: usize,
    pub(super) column: usize,
}

/// The characters of a source line that are on one row.
struct Segment {
    row: usize,
    /// The count of the characters of the source line before the row, with no white space.
    first: usize,
    /// The column of each character that is not white space.
    solid: Vec<usize>,
    /// The count of the characters of the row.
    size: usize,
}

impl Segment {
    fn cell(&self, at: usize) -> Option<Cell> {
        let column = *self.solid.get(at.checked_sub(self.first)?)?;
        Some(Cell { row: self.row, column })
    }

    /// The characters of a sign from its first character. A sign with its last character on a
    /// row below goes past the end of this row.
    fn range(&self, sign: &Sign) -> Option<Range> {
        let first = self.cell(sign.at as usize)?.column;
        let end = |size: usize| self.cell(sign.at as usize + size - 1).map_or(self.size + 1, |cell| cell.column + 1);
        Some([first, if sign.size == 0 { first } else { end(sign.size as usize) }])
    }
}

/// Some rows with their signs.
pub(super) struct Sheet<'a, 'r> {
    pub(super) rows: &'r [Row],
    segments: HashMap<(Side, u32), Vec<Segment>>,
    signs: Vec<Vec<RowSign<'a>>>,
}

impl<'a> Signs<'a, '_> {
    pub(super) fn flow(&self, side: Side) -> Option<&'a FileFlow> {
        match side {
            Side::Old => self.old,
            Side::New => self.new,
        }
    }

    /// The signs of each row.
    pub(super) fn of(&self, rows: &[Row]) -> Vec<Vec<RowSign<'a>>> {
        let mut sheet = Sheet {
            rows,
            segments: HashMap::new(),
            signs: Vec::with_capacity(rows.len()),
        };
        for row in rows {
            let signs = self.of_row(row, &mut sheet);
            sheet.signs.push(signs);
        }
        self.add_strings(Side::New, &mut sheet);
        self.add_strings(Side::Old, &mut sheet);
        if !self.left_out.has('t') {
            self.hide_types(&mut sheet);
        }
        let signs = sheet.signs.into_iter().zip(rows);
        let in_units = |(signs, row): (Vec<RowSign<'a>>, &Row)| signs.into_iter().map(|sign| sign.in_units(row, rows)).collect();
        signs.map(in_units).collect()
    }

    /// The signs of the syntax tree on one row. The row becomes the next segment of its line.
    fn of_row(&self, row: &Row, sheet: &mut Sheet<'a, '_>) -> Vec<RowSign<'a>> {
        let found = row.source().and_then(|(side, line)| Some((side, line, self.flow(side)?)));
        let Some((side, line, flow)) = found else {
            return Vec::new();
        };
        let segments = sheet.segments.entry((side, line)).or_default();
        let segment = Segment {
            row: sheet.signs.len(),
            first: segments.last().map_or(0, |last| last.first + last.solid.len()),
            solid: row.code.text.solid(),
            size: row.code.size(),
        };
        let start = u32::try_from(segment.first).map(|at| Spot { line, at });
        let patterns = flow.patterns.get(&line).into_iter().flatten();
        let splits_pattern = !segment.solid.is_empty() && start.is_ok_and(|start| patterns.clone().any(|span| span.0 < start && start < span.1));
        let signs = flow.signs.get(&line).into_iter().flatten().filter(|sign| !self.left_out.has(sign.letter));
        let signs = signs.filter_map(|sign| {
            Some(RowSign {
                more: sign.word.as_deref().map_or(More::Nothing, More::Word),
                ..RowSign::on(segment.range(sign)?, sign.letter)
            })
        });
        let signs = splits_pattern.then_some(RowSign::JOIN).into_iter().chain(signs).collect();
        segments.push(segment);
        signs
    }
}

impl<'a> Sheet<'a, '_> {
    /// The character at a place of the source.
    pub(super) fn cell(&self, side: Side, spot: Spot) -> Option<Cell> {
        self.segments
            .get(&(side, spot.line))?
            .iter()
            .find_map(|segment| segment.cell(spot.at as usize))
    }

    /// The character before a place of the source.
    pub(super) fn cell_before(&self, side: Side, spot: Spot) -> Option<Cell> {
        let at = spot.at.checked_sub(1)?;
        self.cell(side, Spot { at, ..spot })
    }

    pub(super) fn add(&mut self, row: usize, sign: RowSign<'a>) {
        self.signs[row].push(sign);
    }

    /// The rows from the first character to the last character, with the characters on each row.
    pub(super) fn ranges(&self, first: Cell, last: Cell) -> Vec<(usize, Range)> {
        let start = |row| if row == first.row { first.column } else { 0 };
        let end = |row: usize| if row == last.row { last.column + 1 } else { self.rows[row].code.size() };
        (first.row..=last.row).map(|row| (row, [start(row), end(row)])).collect()
    }

    /// True when the rows from the first character to the last character have one class. The
    /// text of a different class between them must stay apart.
    pub(super) fn has_one_class(&self, first: Cell, last: Cell) -> bool {
        let rows = self.rows.get(first.row..=last.row);
        rows.is_some_and(|rows| rows.windows(2).all(|rows| rows[0].class == rows[1].class))
    }
}
