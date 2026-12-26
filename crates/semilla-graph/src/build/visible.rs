//! [R155-2] The check that the page shows each changed line.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, bail};

use super::cards::{Card, Cards, Sources};
use super::moves::Move;
use super::places::Places;
use super::review::Review;
use super::row::{Class, Row, Side};

/// A line of the old tree or of the new tree.
type SideLine = (Side, u32);

impl Card {
    /// The source lines of the changed rows, and of the rows of a move with its end in the
    /// member.
    fn shown_lines(&self, member: usize, moves: &[Move<'_>]) -> HashSet<SideLine> {
        let lines = self.rows.iter().flat_map(|row| match row.class {
            Class::Added | Class::Deleted => row.source().into_iter().collect(),
            Class::Move(number) => {
                let ends = moves[number].0.iter().filter(|end| end.member == member);
                ends.flat_map(|end| end.rows.iter().filter_map(Row::source)).collect()
            }
            Class::Plain | Class::Note | Class::Moved => Vec::new(),
        });
        lines.collect()
    }
}

impl<'a> Sources<'a, '_> {
    /// Fails when a changed line has no row on the card of its item.
    pub(super) fn check(self, review: &Review<'a>, places: &Places<'a>, cards: &Cards, moves: &[Move<'_>]) -> Result<()> {
        let shown = cards.iter().map(|(&member, card)| (member, card.shown_lines(member, moves)));
        let shown: BTreeMap<usize, HashSet<SideLine>> = shown.collect();
        let mut lines = review.changed().map(|code| {
            let member = self.project.known_member(places.of_code(code), code.file);
            (member, code)
        });
        let hidden = lines.find(|(member, code)| {
            let shown = member.and_then(|member| shown.get(&member));
            shown.is_none_or(|lines| !lines.contains(&(code.tree(), code.line)))
        });
        let Some((member, code)) = hidden else { return Ok(()) };
        let tree = match code.tree() {
            Side::Old => "old",
            Side::New => "new",
        };
        let name = member.map_or("no item", |member| &self.project.members[member].name);
        bail!(
            "the page does not show the changed line {} of the {tree} text of {}: {name}",
            code.line,
            code.file
        )
    }
}
