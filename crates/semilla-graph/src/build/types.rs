//! The explicit type of a variable, which a tap on the name of the variable shows.

use std::collections::{HashMap, HashSet};

use super::row::{Class, Side};
use super::signs::{Cell, RowSign, Sheet, Signs};
use super::text::WordChar;
use crate::facts::Local;
use crate::flow::ExplicitType;

/// A type with all its characters on the rows of a card.
struct Shown<'a> {
    side: Side,
    explicit: &'a ExplicitType,
    first: Cell,
    last: Cell,
    /// The `=` before the value.
    equal: Option<Cell>,
}

/// The types of each pattern on each side.
type Types<'a> = HashMap<(Side, &'a str), HashSet<&'a str>>;

impl Local {
    /// True when the text has a type that is known.
    fn has_type(&self) -> bool {
        self.text.match_indices(':').any(|(at, _)| {
            let after = self.text[at..].lines().next().unwrap_or_default();
            !after.contains("{unknown}") && after.contains(WordChar::in_word)
        })
    }
}

impl<'a> Signs<'a, '_> {
    /// Hides the type of a variable when a tap on its name shows the type, and the type has no
    /// change.
    pub(super) fn hide_types(&self, sheet: &mut Sheet<'a, '_>) {
        let shown: Vec<Shown<'a>> = [Side::New, Side::Old]
            .into_iter()
            .flat_map(|side| self.shown_types(side, sheet))
            .collect();
        let mut types = Types::new();
        for Shown { side, explicit, .. } in &shown {
            types.entry((*side, &explicit.pattern)).or_default().insert(&explicit.text);
        }
        let hidden: Vec<Shown<'a>> = shown.into_iter().filter(|shown| self.can_hide(shown, &types, sheet)).collect();
        for shown in &hidden {
            sheet.hide(shown);
        }
    }

    fn shown_types(&self, side: Side, sheet: &Sheet<'a, '_>) -> Vec<Shown<'a>> {
        let types = self.flow(side).into_iter().flat_map(|flow| &flow.types);
        let shown = types.filter_map(|explicit| {
            let [first, last] = sheet.ends(side, explicit.span)?;
            Some(Shown {
                side,
                explicit,
                first,
                last,
                equal: explicit.equal.and_then(|equal| sheet.cell(side, equal)),
            })
        });
        shown.collect()
    }

    fn can_hide(&self, shown: &Shown<'a>, types: &Types<'a>, sheet: &Sheet<'a, '_>) -> bool {
        let pattern = shown.explicit.pattern.as_str();
        let other = |side| types.get(&(side, pattern));
        let is_same = |other: &HashSet<&str>| other.len() == 1 && other.contains(shown.explicit.text.as_str());
        let has_name = match shown.side {
            // A deleted type has no name to tap: the row of the new type has it.
            Side::Old => other(Side::New).is_some_and(is_same),
            Side::New => {
                let is_added = sheet.rows[shown.first.row].class == Class::Added;
                (!is_added || other(Side::Old).is_none_or(is_same)) && self.names_have_type(shown.explicit)
            }
        };
        let is_changed = || {
            let ranges = sheet.ranges(shown.first, shown.last);
            ranges.into_iter().any(|(row, range)| sheet.rows[row].code.is_changed_in(range))
        };
        has_name && sheet.has_one_class(shown.first, shown.last) && !is_changed()
    }

    /// True when a tap on each name of the pattern shows a type.
    fn names_have_type(&self, explicit: &ExplicitType) -> bool {
        let has_type = |&(line, column): &(u32, u32)| self.names.variable_at(self.path, line, column).is_some_and(Local::has_type);
        !explicit.names.is_empty() && explicit.names.iter().all(has_type)
    }
}

impl Sheet<'_, '_> {
    fn hide(&mut self, shown: &Shown<'_>) {
        for (row, range) in self.ranges(shown.first, shown.last) {
            self.add(row, RowSign::on(range, 't'));
        }
        for row in shown.first.row + 1..=shown.last.row {
            self.add(row, RowSign::JOIN);
        }
        if let Some(equal) = shown.equal {
            self.join_value(shown, equal);
        }
    }

    /// The value comes to the row of the name.
    fn join_value(&mut self, shown: &Shown<'_>, equal: Cell) {
        if equal.row > shown.last.row {
            self.add(equal.row, RowSign::JOIN);
        }
        let after = equal.row + 1;
        let is_same_text = self.rows.get(after).is_some_and(|row| row.class == self.rows[shown.first.row].class);
        let is_last = self.rows[equal.row].code.text.chars().skip(equal.column + 1).all(char::is_whitespace);
        if is_same_text && is_last {
            self.add(after, RowSign::JOIN);
        }
    }
}
