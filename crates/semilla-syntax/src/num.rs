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

/// A count of nodes, tokens, or lines as an `f64`, for a share. The count is below 2^32, so the
/// value is exact.
pub(crate) fn count_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).expect("a count of nodes is below 2^32"))
}

/// A share in [0, 1] in thousandths, rounded down: a value in [0, 1000].
// The standard library has no checked conversion from `f64` to an integer. The share is in
// [0, 1], so the product is in [0, 1000] and the cast only drops the fraction.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn permille(share: f64) -> usize {
    (share * 1000.0) as usize
}
