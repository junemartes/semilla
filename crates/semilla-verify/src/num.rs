//! The conversions of a count, an index, or an offset to the number types of the records, the
//! scores, and the syntax tree.

/// A count or an index as an `i64`. A count of items in memory is at most `isize::MAX`, so the
/// conversion is exact.
#[cfg(test)]
pub(crate) fn count_i64(count: usize) -> i64 {
    i64::try_from(count).expect("a count of items in memory is at most isize::MAX")
}

/// A length as an `isize`: a length in memory is at most `isize::MAX`.
pub(crate) fn signed(length: usize) -> isize {
    isize::try_from(length).expect("a length in memory is at most isize::MAX")
}

/// A count as an `f64`, for a share or a size in the output. The count is below 2^32 (a count of
/// lines, of tokens, of bytes of a text, or of items), so the value is exact.
pub(crate) fn count_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).expect("a count of a share is below 2^32"))
}

/// A byte offset of a parsed text as a `TextSize`. The parser keeps the offsets of a text as
/// `u32`, so a text that it reads is shorter than 4 GiB.
pub(crate) fn text_size(offset: usize) -> semilla_syntax::rs::TextSize {
    semilla_syntax::rs::TextSize::try_from(offset).expect("a parsed text is shorter than 4 GiB")
}
