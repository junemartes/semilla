//! The changed part of a line.

use super::row::Range;

/// The changed characters of a line. They count from the first character that is not white
/// space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Marks {
    Full,
    Parts(Vec<Range>),
}

impl Marks {
    /// A changed line with no part is changed in full.
    pub(super) fn of(parts: Vec<Range>) -> Self {
        if parts.is_empty() { Marks::Full } else { Marks::Parts(parts) }
    }

    /// Adds the part that a different statement changes.
    pub(super) fn add(&mut self, other: &Marks) {
        match (&mut *self, other) {
            (Marks::Parts(parts), Marks::Parts(more)) => parts.extend(more),
            _ => *self = Marks::Full,
        }
    }

    /// The parts of a line with an unchanged part.
    pub(super) fn parts(&self) -> &[Range] {
        match self {
            Marks::Full => &[],
            Marks::Parts(parts) => parts,
        }
    }
}
