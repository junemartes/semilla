//! The report about a shelf.

use std::fmt::Write;

use crate::{Render, Shelf};

const WIDTH: usize = 40;

/// The parts of a report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub notes: usize,
    pub lines: usize,
    pub late: bool,
}

impl Summary {
    pub fn of(shelf: &Shelf, today: u32) -> Self {
        let late = shelf.iter().any(|note| note.urgency(today) == 0);
        Self {
            notes: shelf.iter().count(),
            lines: shelf.lines(),
            late,
        }
    }
}

/// Write the report:
///
/// - the counts
/// - the **next** note, see [the guide](https://example.com/guide)
pub fn summary(shelf: &Shelf, today: u32) -> String {
    let Summary { notes, lines, late } = Summary::of(shelf, today);
    let mut text = format!("{notes} notes, {lines:>3} lines\n");
    if late {
        text.push_str("Some tasks are late!\n");
    }
    if let Some(note) = shelf.next(today, 0) {
        for line in wrap(&note.render(), WIDTH) {
            let _ = writeln!(text, "  {line}");
        }
    }
    text
}

/// Break a text into lines of at most `width` characters.
///
/// A word that is longer than a line stays whole:
///
/// ```text
/// wrap("a long word", 3) = ["a", "long", "word"]
/// ```
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().unwrap();
        if line.is_empty() {
            line.push_str(word);
        } else if line.len() + 1 + word.len() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}
