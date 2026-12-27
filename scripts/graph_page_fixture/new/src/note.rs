//! The notes of a shelf.

use std::fmt;

/// The kind of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A plain text.
    Text,
    /// A web address with the count of its visits.
    Link(u32),
    /// A task. It can have a day.
    Task { day: Option<u32>, done: bool },
}

/// One note.
///
/// The mark is between `0` and [`Note::BEST`]:
///
/// | mark | word |
/// |------|------|
/// | 0    | new  |
/// | 5    | best |
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub(crate) kind: Kind,
    mark: u8,
    /// The words that a search finds.
    pub tags: Vec<String>,
}

impl Note {
    /// The best mark.
    pub const BEST: u8 = 5;

    pub fn new(title: &str, kind: Kind) -> Self {
        Self {
            title: title.trim().to_owned(),
            kind,
            mark: 0,
            tags: Vec::new(),
        }
    }

    /// The order of the note. A small number is urgent:
    ///
    /// 1. a late task
    /// 2. a task with a day
    /// 3. a link that you open often
    /// 4. each other note
    pub fn urgency(&self, today: u32) -> u32 {
        match self.kind {
            Kind::Task { done: true, .. } => u32::MAX,
            Kind::Task { day: Some(day), .. } if day <= today => 0,
            Kind::Task { day: Some(day), .. } => day - today,
            Kind::Task { day: None, .. } => 30,
            // A link with many visits is important.
            Kind::Link(visits) if visits > 5 && self.mark > 0 => 50,
            Kind::Text | Kind::Link(_) => 100,
        }
    }

    /// Change the mark. The result is `false` for a mark that is too large.
    pub fn set_mark(&mut self, mark: u8) -> bool {
        if mark > Self::BEST {
            false
        } else {
            self.mark = mark;
            true
        }
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = match self.kind {
            Kind::Task { done: true, .. } => "x",
            Kind::Task { .. } => "o",
            Kind::Link(_) => "@",
            Kind::Text => "-",
        };
        write!(f, "{sign} {} ({}/{})", self.title, self.mark, Self::BEST)
    }
}

impl From<&str> for Note {
    fn from(text: &str) -> Self {
        let kind = if text.starts_with("http") { Kind::Link(0) } else { Kind::Text };
        Self::new(text, kind)
    }
}
