//! Rule 2 of the quality notes: a comment that a statement removes and a different statement
//! writes again in the same file.

use std::collections::BTreeMap;

use crate::intent::Op;
use crate::notes::{Note, NoteRule, Notes, Spot};

/// A comment unit of one side, with the statement that removes or writes it.
struct Unit<'a> {
    stmt: usize,
    spot: &'a Spot,
    text: String,
}

impl Notes<'_> {
    /// The text of a comment unit of one side (`true`: old), each line with no indent.
    pub(crate) fn unit_text(&self, old: bool, (file, i): &Spot) -> String {
        let src = if old {
            self.pairs.map.old.get(file)
        } else {
            self.pairs.map.new.get(file)
        };
        let text = src.and_then(|src| {
            let (start, end) = *src.tokens.comment_units().get(*i)?;
            src.tokens.text.get(start..end).map(str::to_string)
        });
        text.unwrap_or_default().lines().map(str::trim).collect::<Vec<_>>().join("\n")
    }

    fn units<'s>(&self, old: bool, all: &'s BTreeMap<usize, Vec<Spot>>) -> Vec<Unit<'s>> {
        let units = all.iter().flat_map(|(stmt, spots)| spots.iter().map(move |spot| (*stmt, spot)));
        units
            .map(|(stmt, spot)| Unit {
                stmt,
                spot,
                text: self.unit_text(old, spot),
            })
            .collect()
    }

    /// The count of each text among the units.
    fn counts(units: &[Unit]) -> BTreeMap<String, usize> {
        units.iter().fold(BTreeMap::new(), |mut counts, unit| {
            *counts.entry(unit.text.clone()).or_default() += 1;
            counts
        })
    }

    /// Rule 2: a plain comment unit that a `comment "X" => ""` or a `remove` removes, when one
    /// new comment unit of the file (or of its new path) has the same text with no indent and
    /// a statement writes it, and the text occurs one time among the removed units and one time
    /// among the written units. The comment moved or stayed.
    pub(crate) fn moved_comments(&self) -> Vec<Note> {
        let removed = self.units(true, &self.effects.removed_units);
        let made = self.units(false, &self.effects.made_units);
        let (gone, written) = (Notes::counts(&removed), Notes::counts(&made));
        let removing = |stmt: usize| {
            self.stmts.get(&stmt).is_some_and(|stated| {
                matches!(&stated.stmt.op, Op::Comment { to, .. } if to.is_empty()) || matches!(stated.stmt.op, Op::Remove { .. } | Op::RemoveItem(_))
            })
        };
        let unique = |unit: &&Unit| gone.get(&unit.text) == Some(&1) && written.get(&unit.text) == Some(&1) && !unit.text.is_empty();
        (removed.iter().filter(|unit| removing(unit.stmt)).filter(unique))
            .filter_map(|unit| {
                let file = self.pairs.renames.get(&unit.spot.0).unwrap_or(&unit.spot.0);
                let twin = made.iter().find(|new| new.text == unit.text && &new.spot.0 == file)?;
                Some(self.comment_note(unit, twin))
            })
            .collect()
    }

    fn comment_note(&self, old: &Unit, new: &Unit) -> Note {
        let first = old.text.lines().next().unwrap_or_default();
        let lines = old.text.lines().count();
        let shown = if lines > 1 {
            format!("`{first}` ({lines} lines)")
        } else {
            format!("`{first}`")
        };
        let text = format!(
            "the comment {shown} at {} that this statement removes is in the new tree at {}, and statement {} writes it again: the comment moved or stayed; say `move comment \"…\" to …` (or `keep comment` on a `remove`) and leave out the statement that writes it",
            self.place(true, (&old.spot.0, old.spot.1), true),
            self.place(false, (&new.spot.0, new.spot.1), true),
            new.stmt
        );
        self.note(NoteRule::MovedComment, old.stmt, text)
    }
}
