//! The places of the code of a step: a range of lines of one file of one tree, and the places of
//! one pair of the mapping of a tree intent file. The view of a step, the review graph, and the
//! judgment of a statement name code by these places.

use serde::{Deserialize, Serialize};

/// A range of lines of one file of one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lines {
    /// True for the old tree.
    pub old: bool,
    pub file: String,
    pub first: usize,
    pub last: usize,
}

impl Lines {
    /// The lines of a position of a fact.
    pub(crate) fn of(position: &crate::report::Position) -> Lines {
        Lines {
            old: position.old,
            file: position.file.clone(),
            first: position.start,
            last: position.end,
        }
    }

    /// The count of the lines that the two ranges share.
    pub(crate) fn shared(&self, other: &Lines) -> usize {
        if self.old != other.old || self.file != other.file {
            return 0;
        }
        (self.last.min(other.last) + 1).saturating_sub(self.first.max(other.first))
    }

    /// The places in the text of a line: `src/a.rs:3-9`, with `old ` before a place of the old
    /// tree, joined by `, `.
    pub(crate) fn text(places: &[Lines]) -> String {
        if places.is_empty() {
            return "no place".to_string();
        }
        let one = |lines: &Lines| format!("{}{}:{}-{}", if lines.old { "old " } else { "" }, lines.file, lines.first, lines.last);
        places.iter().map(one).collect::<Vec<String>>().join(", ")
    }

    /// The first line of the range: `src/a.rs:3`, with `old ` before a place of the old tree.
    pub(crate) fn at(&self) -> String {
        format!("{}{}:{}", if self.old { "old " } else { "" }, self.file, self.first)
    }

    /// True if this range is inside `other`.
    #[must_use]
    pub fn inside(&self, other: &Lines) -> bool {
        self.old == other.old && self.file == other.file && other.first <= self.first && self.last <= other.last
    }
}

/// One pair of the mapping that is not kept: its statements and the places of its two sides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairPlaces {
    pub statements: Vec<usize>,
    pub places: Vec<Lines>,
    /// True for the pair of a `copy` statement: its old side is the source of the copy.
    pub copy: bool,
    /// The byte range of each place in the text of its file, in the order of `places`.
    pub bytes: Vec<(usize, usize)>,
    /// True for a pair that is not kept and that a statement of code writes, removes, or
    /// carries: a statement other than `comment`, `text`, and `doc`.
    pub code: bool,
}

impl PairPlaces {
    /// True when a place of the pair is inside one of the places.
    #[must_use]
    pub fn inside(&self, places: &[Lines]) -> bool {
        self.places.iter().any(|place| places.iter().any(|lines| place.inside(lines)))
    }
}
