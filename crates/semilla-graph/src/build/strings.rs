//! The format strings of a card. Each argument goes to its place in the string.

use std::collections::HashSet;

use super::row::{Class, Range, Side};
use super::signs::{Cell, More, RowSign, Sheet, Signs};
use crate::flow::{MacroString, Span, Spot};

/// The rows and the characters of a format string with its arguments.
struct Places {
    /// Each place in the string with the count of its characters, and its argument.
    arguments: Vec<(Cell, u32, [Cell; 2])>,
    /// The text that goes.
    gone: [Cell; 2],
}

impl Places {
    /// The argument that goes to a place, and the count of the characters that it replaces.
    fn argument_at(&self, cell: Cell) -> Option<(usize, [Cell; 2])> {
        let found = self.arguments.iter().find(|(hole, ..)| *hole == cell);
        found.map(|&(_, size, argument)| (size as usize, argument))
    }

    fn has_gone(&self, cell: Cell) -> bool {
        (self.gone[0]..=self.gone[1]).contains(&cell)
    }
}

impl Sheet<'_, '_> {
    /// The first and the last character of a text.
    pub(super) fn ends(&self, side: Side, span: Span) -> Option<[Cell; 2]> {
        Some([self.cell(side, span.0)?, self.cell_before(side, span.1)?])
    }

    /// The characters of the arguments of a string, if the sheet has all of them.
    fn places(&self, side: Side, string: &MacroString) -> Option<Places> {
        let moves = string.moves.as_ref()?;
        let argument = |&(hole, size, argument): &(Spot, u32, Span)| Some((self.cell(side, hole)?, size, self.ends(side, argument)?));
        Some(Places {
            arguments: moves.places.iter().map(argument).collect::<Option<_>>()?,
            gone: self.ends(side, moves.gone)?,
        })
    }

    /// The characters of a text that are not white space.
    fn characters(&self, [first, last]: [Cell; 2]) -> impl Iterator<Item = (Cell, char)> {
        let of_row = |(row, [start, end]): (usize, Range)| {
            let characters = self.rows[row].code.text.chars().enumerate();
            let cell = move |(column, character)| (Cell { row, column }, character);
            characters.skip(start).take(end - start).map(cell)
        };
        let all = self.ranges(first, last).into_iter().flat_map(of_row);
        all.filter(|(_, character)| !character.is_whitespace())
    }

    /// The name of a macro and the text from its string to its end bracket, with each argument in
    /// its place. The comma at the end has no meaning.
    fn reading(&self, side: Side, string: &MacroString) -> Option<String> {
        let ends = self.ends(side, string.span)?;
        let places = self.places(side, string);
        let mut text = string.name.clone();
        let mut replaced = 0;
        for (cell, character) in self.characters(ends) {
            if let Some((size, argument)) = places.as_ref().and_then(|places| places.argument_at(cell)) {
                text.extend(self.characters(argument).map(|(_, character)| character));
                replaced = size;
            }
            let has_gone = replaced > 0 || places.as_ref().is_some_and(|places| places.has_gone(cell));
            replaced = replaced.saturating_sub(1);
            if !has_gone {
                text.push(character);
            }
        }
        text.pop();
        Some(text.trim_end_matches(',').to_string())
    }

    /// True when all rows of the call have this class.
    fn is_all(&self, class: Class, side: Side, string: &MacroString) -> bool {
        let ends = self.ends(side, string.span);
        ends.is_some_and(|[first, last]| self.has_one_class(first, last) && self.rows[first.row].class == class)
    }

    fn move_arguments(&mut self, places: Places) {
        for (hole, size, [first, last]) in places.arguments {
            let sign = RowSign {
                at: hole.column,
                size: size as usize,
                letter: 'f',
                more: More::Pieces(self.ranges(first, last)),
            };
            self.add(hole.row, sign);
        }
        let [first, last] = places.gone;
        for (row, range) in self.ranges(first, last) {
            self.add(row, RowSign::on(range, 'g'));
        }
    }
}

impl<'a> Signs<'a, '_> {
    /// The format strings of one side.
    fn strings(&self, side: Side) -> impl Iterator<Item = &'a MacroString> {
        let strings = self.flow(side).into_iter().flat_map(|flow| &flow.strings);
        strings.filter(|string| self.formats.has(&string.name, string.argument))
    }

    /// The texts of the changed calls of one side, with each argument in its place.
    fn readings(&self, class: Class, side: Side, sheet: &Sheet<'a, '_>) -> HashSet<String> {
        let changed = self.strings(side).filter(|string| sheet.is_all(class, side, string));
        changed.filter_map(|string| sheet.reading(side, string)).collect()
    }

    /// Moves the arguments of each format string, when all rows of the call have one class. A
    /// change from `"{}", name` to `"{name}"` has the same text on the two sides after the move,
    /// so these arguments stay.
    pub(super) fn add_strings(&self, sheet: &mut Sheet<'a, '_>) {
        let old = self.readings(Class::Deleted, Side::Old, sheet);
        let new = self.readings(Class::Added, Side::New, sheet);
        let stays: HashSet<_> = old.intersection(&new).collect();
        for side in [Side::New, Side::Old] {
            self.strings(side).for_each(|string| sheet.add_string(side, string, &stays));
        }
    }
}

impl Sheet<'_, '_> {
    fn add_string(&mut self, side: Side, string: &MacroString, stays: &HashSet<&String>) {
        let ends = self.ends(side, string.span).filter(|&[first, last]| self.has_one_class(first, last));
        let Some([first, _]) = ends else { return };
        if string.places > 0 && string.moves.is_none() {
            return;
        }
        if string.argument == 0 && first.column == 0 && first.row > 0 {
            // The string goes on the row of its macro.
            self.add(first.row, RowSign::JOIN);
        }
        let places = self.places(side, string).filter(|_| string.places > 0);
        let stays = |sheet: &Self| sheet.reading(side, string).is_some_and(|text| stays.contains(&text));
        if let Some(places) = places.filter(|_| !stays(self)) {
            self.move_arguments(places);
        }
    }
}
