//! The conversions between the number types of the syntax tree, the text offsets, and the scores.

use ra_ap_syntax::TextSize;

/// A byte offset of a text as a `TextSize`. The parser keeps the offsets of a text as `u32`, so a
/// text that it reads is shorter than 4 GiB.
pub(crate) fn text_size(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("a parsed text is shorter than 4 GiB")
}

/// A length or an offset as an `isize`. A length of a value in memory is at most `isize::MAX`.
pub(crate) fn signed(length: usize) -> isize {
    isize::try_from(length).expect("a length in memory is at most isize::MAX")
}
