//! [R155-2] The check that the page shows each changed line.
//!
//! The check reads the rows of the cards and the two texts of each file, and no mark of the
//! checked diff. Each row must have the characters of its source line. Without the lines that
//! the cards show as removed, moved, or new, the old text and the new text of each card must be
//! equal. A card with a different place in its file must say so.

use anyhow::{Context as _, Result, bail, ensure};

use super::cards::{Card, Cards, Sources};
use super::compare::{Compared, ShownLines};
use super::marks::Marks;
use super::moves::Move;
use super::places::Places;
use super::row::{Class, Row, Side};
use super::text::SourceText;

impl Side {
    fn tree(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }
}

impl Marks {
    /// The changed part of a line from the rows that show it. `text` has no white space at its
    /// ends.
    fn of_rows(text: &str, rows: &[&Row]) -> Self {
        let changed: Vec<bool> = rows.iter().flat_map(|row| row.code.solid_marks()).collect();
        if changed.iter().all(|changed| *changed) {
            return Marks::Full;
        }
        let places = text.solid().into_iter().zip(changed);
        Marks::of(places.filter(|(_, changed)| *changed).map(|(at, _)| [at, at + 1]).collect())
    }
}

impl<'a> Sources<'a, '_> {
    /// Fails when the page hides a changed line or shows a wrong text.
    pub(super) fn check(self, places: &Places<'a, '_>, cards: &Cards, moves: &[Move<'a>]) -> Result<()> {
        let mut shown = ShownLines::default();
        for (&member, card) in cards {
            self.read(member, card, moves, &mut shown)?;
        }
        self.trees.changed().into_values().try_for_each(|pair| {
            let compared = Compared::of(places, pair, &shown);
            if let Some(hidden) = compared.hidden.first() {
                bail!(
                    "the page does not show the changed line {} of the {} text of {}",
                    hidden.line,
                    hidden.side.tree(),
                    pair.of(hidden.side)
                );
            }
            compared.misplaced().into_iter().try_for_each(|(spot, [old, _])| {
                let card = self.project.known_member(spot).and_then(|member| cards.get(&member));
                let note = Compared::place_note(old);
                let has_note = card.is_some_and(|card| card.rows.iter().any(|row| row.class == Class::Note && row.code.text == note));
                ensure!(has_note, "the page does not show the new place of the line {old} of {}", pair.old);
                Ok(())
            })
        })
    }

    /// Adds the changed lines of a card.
    fn read(self, member: usize, card: &Card, moves: &[Move<'a>], shown: &mut ShownLines<'a>) -> Result<()> {
        let new = self.project.path(member);
        let old = self.trees.old_path(new);
        let rows: Vec<&Row> = card.rows.iter().collect();
        self.read_rows(&rows, [old, new], shown)?;
        let numbers = card.rows.iter().filter_map(|row| match row.class {
            Class::Move(number) => Some(number),
            _ => None,
        });
        let mut ends = numbers.flat_map(|number| moves[number].0.iter().filter(|end| end.member == member));
        ends.try_for_each(|end| self.read_rows(&end.rows.iter().collect::<Vec<_>>(), [end.block.file; 2], shown))
    }

    fn read_rows(self, rows: &[&Row], files: [&'a str; 2], shown: &mut ShownLines<'a>) -> Result<()> {
        let mut lines = rows.chunk_by(|a, b| a.source() == b.source());
        lines.try_for_each(|rows| {
            let Some((side, line)) = rows[0].source() else { return Ok(()) };
            let file = files[side as usize];
            let place = || format!("the line {line} of the {} text of {file}", side.tree());
            let text = self.trees.line(side, file, line);
            let text = text
                .with_context(|| format!("the page shows {}, but the file ends before it", place()))?
                .trim();
            let on_page = rows.iter().flat_map(|row| row.code.text.split_whitespace()).flat_map(str::chars);
            ensure!(
                on_page.eq(text.split_whitespace().flat_map(str::chars)),
                "the page shows a wrong text for {}",
                place()
            );
            match rows[0].class {
                Class::Added | Class::Deleted => shown.add(side, file, line, &Marks::of_rows(text, rows)),
                Class::Moved => shown.add(side, file, line, &Marks::Full),
                Class::Plain | Class::Note | Class::Move(_) => {}
            }
            Ok(())
        })
    }
}
