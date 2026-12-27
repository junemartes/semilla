//! A source text with its lines, and the work on many texts at the same time.

use std::num::NonZeroUsize;
use std::path::Path;

use anyhow::{Context, Result};

use super::{Name, Place};

/// The text of one file. An offset and a column count bytes.
#[derive(Clone, Debug, Default)]
pub(super) struct Text {
    pub(super) text: String,
    /// The offset of the first byte of each line.
    starts: Vec<u32>,
}

/// A line that counts from 0, and a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Point {
    pub(super) line: u32,
    pub(super) column: u32,
}

impl Point {
    /// The place of the point in the file `path`. The point is in a text that this program read.
    /// Such a text has less than `u32::MAX` lines, so the line has a next number.
    pub(super) fn of(self, path: &str) -> Place {
        Place {
            path: path.to_string(),
            line: self.line + 1,
            column: self.column,
        }
    }
}

impl From<&Place> for Point {
    /// The line of a place is 1 or more: a place comes from [`Point::of`] or from [`Name::place`].
    fn from(place: &Place) -> Point {
        Point {
            line: place.line - 1,
            column: place.column,
        }
    }
}

impl Name {
    /// The place of the name in the file `path`. The line of a name is 1 or more.
    pub(super) fn place(&self, path: &str) -> Place {
        Place {
            path: path.to_string(),
            line: self.line,
            column: self.first,
        }
    }
}

impl Text {
    pub(super) fn read(path: &Path) -> Result<Text> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        Text::new(text).with_context(|| format!("cannot use {}", path.display()))
    }

    pub(super) fn new(text: String) -> Result<Text> {
        u32::try_from(text.len()).context("the text has more than 4 GiB")?;
        let ends = (1..).zip(text.bytes()).filter(|(_, byte)| *byte == b'\n').map(|(after, _)| after);
        let starts = std::iter::once(0).chain(ends).collect();
        Ok(Text { text, starts })
    }

    /// The point of an offset.
    pub(super) fn point(&self, offset: u32) -> Point {
        // The first line starts at 0, so each offset has a line.
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        Point {
            line: u32::try_from(line).expect("a text of 4 GiB has fewer lines than u32::MAX"),
            column: offset - self.starts[line],
        }
    }

    /// The offset of a point, or `None` when the text has no such line.
    pub(super) fn offset(&self, point: Point) -> Option<u32> {
        self.starts.get(usize::try_from(point.line).ok()?)?.checked_add(point.column)
    }

    /// The text from a point to the end of the file.
    pub(super) fn after(&self, point: Point) -> Option<&str> {
        self.text.get(usize::try_from(self.offset(point)?).ok()?..)
    }

    /// The text from a point to a column of the same line.
    pub(super) fn part(&self, first: Point, last: u32) -> Option<&str> {
        let size = usize::try_from(last.checked_sub(first.column)?).ok()?;
        self.after(first)?.get(..size)
    }
}

/// True for a character of a Rust name.
pub(super) fn in_name(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

/// A name in a source text with no `r#`, and the count of the bytes before it. The place of a raw
/// name is the place after its `r#`.
pub(super) fn plain_name(text: &str) -> (u32, &str) {
    text.strip_prefix("r#").map_or((0, text), |name| (2, name))
}

/// Does `work` for each of `items` on all cores. The results have the order of the items.
pub(super) fn on_all_cores<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = cores().get();
    let part = |first: usize| -> Vec<(usize, R)> {
        let mine = items.iter().enumerate().skip(first).step_by(threads);
        mine.map(|(place, item)| (place, work(item))).collect()
    };
    let mut found: Vec<(usize, R)> = std::thread::scope(|scope| {
        let part = &part;
        let running: Vec<_> = (0..threads).map(|first| scope.spawn(move || part(first))).collect();
        let done = running.into_iter().map(std::thread::ScopedJoinHandle::join);
        done.flat_map(|part| part.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    found.sort_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, result)| result).collect()
}

/// The count of the threads that run at the same time.
pub(super) fn cores() -> NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN)
}
