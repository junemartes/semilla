//! The lines and the notes of one card, in the order of the file.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::compare::KeptLines;
use super::places::Spot;
use super::review::{Change, CodeLine, Line};

/// The lines and the notes of one card.
#[derive(Default)]
pub(super) struct Lines<'a> {
    new: BTreeMap<u32, CodeLine<'a>>,
    old: BTreeMap<u32, Deleted<'a>>,
    /// The notes above and below a line of the new tree.
    above: BTreeMap<u32, Vec<String>>,
    below: BTreeMap<u32, Vec<String>>,
    /// The deleted lines of the present statement with no line of the new tree after them.
    open: Vec<u32>,
    /// The notes with no line before them.
    first: Vec<String>,
    known: HashSet<String>,
    last: Option<u32>,
}

struct Deleted<'a> {
    code: CodeLine<'a>,
    /// The next line of the new tree in the statements.
    next: Option<u32>,
    /// The notes below the line.
    notes: Vec<String>,
}

/// What a card shows next to one line of the new tree. The last group is after all lines.
#[derive(Default)]
pub(super) struct Group<'a> {
    pub(super) deleted: Vec<CodeLine<'a>>,
    pub(super) above: Vec<String>,
    pub(super) below: Vec<String>,
}

/// The notes of the check name a statement by its number. The page has no such numbers.
trait NoteText {
    fn note(&self) -> String;
}

impl NoteText for str {
    fn note(&self) -> String {
        let mut parts = self.trim().split(" under [");
        let first = parts.next().unwrap_or_default().to_string();
        parts.fold(first, |text, part| {
            let number = part
                .split_once(']')
                .filter(|(number, _)| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()));
            match number {
                Some((_, after)) => text + after,
                None => text + " under [" + part,
            }
        })
    }
}

impl CodeLine<'_> {
    /// Adds the same line of a different statement. A line can come one time as a changed line
    /// and one time as a kept line around a different change: the changed line stays.
    fn add(&mut self, other: &Self) {
        match (self.change, other.change) {
            (known, change) if known == change => self.marks.add(&other.marks),
            (Change::Kept, _) | (Change::Arrived, Change::Added) => *self = other.clone(),
            _ => {}
        }
    }
}

impl<'a> Lines<'a> {
    pub(super) fn add(mut self, line: &Line<'a>) -> Self {
        match line {
            Line::Code(code) if matches!(code.change, Change::Removed | Change::Left) => self.add_old(code),
            Line::Code(code) => self.add_new(code),
            Line::Note(text) => self.add_note(text.note()),
        }
        self
    }

    fn add_old(&mut self, code: &CodeLine<'a>) {
        if let Some(known) = self.old.get_mut(&code.line) {
            known.code.add(code);
            return;
        }
        let deleted = Deleted {
            code: code.clone(),
            next: None,
            notes: std::mem::take(&mut self.first),
        };
        self.old.insert(code.line, deleted);
        self.open.push(code.line);
    }

    fn add_new(&mut self, code: &CodeLine<'a>) {
        for line in self.open.drain(..) {
            self.old.entry(line).and_modify(|deleted| deleted.next = Some(code.line));
        }
        self.above.entry(code.line).or_default().append(&mut self.first);
        self.last = Some(code.line);
        self.new
            .entry(code.line)
            .and_modify(|known| known.add(code))
            .or_insert_with(|| code.clone());
    }

    fn add_note(&mut self, note: String) {
        if !self.known.insert(note.clone()) {
            return;
        }
        let deleted = self.open.last().and_then(|line| self.old.get_mut(line));
        match (deleted, self.last) {
            (Some(deleted), _) => deleted.notes.push(note),
            (None, Some(last)) => self.below.entry(last).or_default().push(note),
            (None, None) => self.first.push(note),
        }
    }

    /// The next lines are under a different statement. They say nothing about the place of the
    /// deleted lines.
    pub(super) fn end_statement(mut self) -> Self {
        self.open.clear();
        self
    }

    pub(super) fn new_line(&self, line: u32) -> Option<&CodeLine<'a>> {
        self.new.get(&line)
    }

    /// The lines of the new tree, in the order of the file.
    pub(super) fn new_lines(&self) -> impl Iterator<Item = &CodeLine<'a>> {
        self.new.values()
    }

    /// The numbers of the lines with one change.
    pub(super) fn with(&self, change: Change) -> BTreeSet<u32> {
        let old = self.old.values().map(|deleted| &deleted.code);
        old.chain(self.new.values())
            .filter(|code| code.change == change)
            .map(|code| code.line)
            .collect()
    }

    /// The deleted lines and the notes at each of the lines of the card. A deleted line is
    /// between its neighbors of the old text. The statements give the place between them.
    pub(super) fn into_groups(self, spot: Spot<'a>, lines: &[u32], kept: &KeptLines<'a, '_>) -> Vec<Group<'a>> {
        let mut groups: Vec<Group<'a>> = Vec::new();
        groups.resize_with(lines.len() + 1, Group::default);
        let at = |line: u32| lines.partition_point(|&other| other < line);
        let mut least = 0;
        for (line, deleted) in self.old {
            if !lines.is_empty() {
                let gap = kept.gap(spot, line);
                let next = deleted.next.filter(|&next| gap.first <= next && next <= gap.end);
                least = next.unwrap_or(gap.best).max(least);
            }
            let group = &mut groups[at(least)];
            group.deleted.push(deleted.code);
            group.above.extend(deleted.notes);
        }
        for (line, notes) in self.above {
            groups[at(line)].above.extend(notes);
        }
        for (line, notes) in self.below {
            groups[at(line)].below.extend(notes);
        }
        // A card with only notes shows them at its start.
        groups[0].above.extend(self.first);
        groups
    }
}
