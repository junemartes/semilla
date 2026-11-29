//! The conversions of a count, an index, or a time to the number types of the records.

/// A count or an index as an `i64`. A count of items in memory is at most `isize::MAX`, so the
/// conversion is exact.
pub(crate) fn count_i64(count: usize) -> i64 {
    i64::try_from(count).expect("a count of items in memory is at most isize::MAX")
}

/// The index of an item of a list of a record as a `u32`: a list holds the elements or the
/// symbols of one body, so it has fewer than 2^32 items.
pub(crate) fn index_u32(index: usize) -> u32 {
    u32::try_from(index).expect("a list of a record has fewer than 2^32 items")
}

/// A time in nanoseconds as a `u64`. A time above `u64::MAX` nanoseconds (584 years) saturates.
pub(crate) fn nanos_u64(nanos: u128) -> u64 {
    u64::try_from(nanos).unwrap_or(u64::MAX)
}
