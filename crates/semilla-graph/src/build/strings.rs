//! The format strings of a card. Each argument goes to its place in the string.

use super::row::Side;
use super::signs::{Cell, More, RowSign, Sheet, Signs};
use crate::flow::{MacroString, Span, Spot};

/// The rows and the characters of a format string with its arguments.
struct Places {
    /// Each place in the string with the count of its characters, and its argument.
    arguments: Vec<(Cell, u32, [Cell; 2])>,
    /// The text that goes.
    gone: [Cell; 2],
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
    /// Moves the arguments of each format string of one side, when all rows of the call have one
    /// class.
    pub(super) fn add_strings(&self, side: Side, sheet: &mut Sheet<'a, '_>) {
        let strings = self.flow(side).into_iter().flat_map(|flow| &flow.strings);
        for string in strings.filter(|string| self.formats.has(&string.name, string.argument)) {
            sheet.add_string(side, string);
        }
    }
}

impl Sheet<'_, '_> {
    fn add_string(&mut self, side: Side, string: &MacroString) {
        let ends = self.ends(side, string.span).filter(|&[first, last]| self.has_one_class(first, last));
        let Some([first, _]) = ends else { return };
        if string.places > 0 && string.moves.is_none() {
            return;
        }
        if string.argument == 0 && first.column == 0 && first.row > 0 {
            // The string goes on the row of its macro.
            self.add(first.row, RowSign::JOIN);
        }
        if let Some(places) = self.places(side, string).filter(|_| string.places > 0) {
            self.move_arguments(places);
        }
    }
}
