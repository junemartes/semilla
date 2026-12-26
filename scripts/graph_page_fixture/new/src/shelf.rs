//! The shelf and its notes.

use std::collections::BTreeMap;

use crate::note::{Kind, Note};
use crate::text::{collapse, split_day};

/// The reason why a shelf does not take a note.
#[derive(Debug, PartialEq, Eq)]
pub enum ShelfError {
    Full { limit: usize },
    Twice(String),
}

/// The notes, with a limit.
#[derive(Debug, Default)]
pub struct Shelf {
    notes: Vec<Note>,
    limit: Option<usize>,
}

impl Shelf {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit: Some(limit),
            ..Self::default()
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Note> {
        self.notes.iter()
    }

    /// Add a note, and give its place.
    pub fn add(&mut self, note: Note) -> Result<usize, ShelfError> {
        if let Some(limit) = self.limit {
            if self.notes.len() >= limit {
                return Err(ShelfError::Full { limit });
            }
        }
        // Two notes can have the same title and a different kind.
        if self.notes.contains(&note) {
            return Err(ShelfError::Twice(note.title));
        }
        self.notes.push(note);
        Ok(self.notes.len() - 1)
    }

    /// Read the lines of a text. The line `---` ends the notes.
    pub fn parse(text: &str) -> Self {
        let mut shelf = Self::default();
        for line in text.lines() {
            let line = collapse(line);
            if line == "---" {
                break;
            }
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            let Some(rest) = line.strip_prefix("- [") else {
                shelf.notes.push(Note::from(line.as_str()));
                continue;
            };
            let Some((sign, rest)) = rest.split_once("] ") else { continue };
            let (day, title) = split_day(rest);
            shelf.notes.push(Note::new(title, Kind::Task { day, done: sign == "x" }));
        }
        shelf
    }

    /// The most urgent open note, after the first `skip` ones.
    pub fn next(&self, today: u32, skip: usize) -> Option<&Note> {
        let is_open = |note: &&Note| !matches!(note.kind, Kind::Task { done: true, .. });
        let mut open: Vec<_> = self.notes.iter().filter(is_open).collect();
        open.sort_by_key(|note| note.urgency(today));
        open.get(skip).copied()
    }

    /// The titles by their first letter.
    pub fn index(&self) -> BTreeMap<char, Vec<String>> {
        let mut index: BTreeMap<char, Vec<String>> = BTreeMap::new();
        self.notes
            .iter()
            .filter_map(|note| {
                let first = note.title.chars().next()?;
                Some((first.to_lowercase().next()?, &note.title))
            })
            .for_each(|(first, title)| index.entry(first).or_default().push(title.clone()));
        index
    }

    /// The first two notes with the same words.
    pub fn twins(&self) -> Option<(usize, usize)> {
        let mut twins = None;
        'first: for (i, first) in self.notes.iter().enumerate() {
            for (k, second) in self.notes.iter().enumerate().skip(i + 1) {
                if first.kind != second.kind || first.tags != second.tags {
                    continue;
                }
                if first.title == second.title {
                    twins = Some((i, k));
                    break 'first;
                }
            }
        }
        twins
    }

    /// Remove the notes from the end until the shelf has room.
    pub fn trim(&mut self) -> usize {
        let mut count = 0;
        while let Some(limit) = self.limit {
            if self.notes.len() <= limit {
                break;
            }
            self.notes.pop();
            count += 1;
        }
        count
    }

    /// The words of all titles, each with the places of its notes.
    pub fn words(&self) -> Vec<(String, Vec<usize>)> {
        let places = |word: &str| {
            self.notes
                .iter()
                .enumerate()
                .filter(|(_, note)| note.title.split(' ').any(|other| other == word))
                .map(|(place, _)| place)
                .collect::<Vec<_>>()
        };
        self.notes
            .iter()
            .flat_map(|note| note.title.split(' ').map(|word| (word.to_owned(), places(word))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_done_task_is_not_next() {
        let shelf = Shelf::parse("- [x] 1 Old\n- [ ] 2 New");
        assert_eq!(shelf.next(1, 0).map(|note| note.title.as_str()), Some("New"));
        assert_eq!(shelf.next(1, 1), None);
    }
}
