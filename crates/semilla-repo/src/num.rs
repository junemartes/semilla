//! The conversions of a count, a time, or a size to the number types of the output.

/// A count or an index as an `i64`. A count of items in memory is at most `isize::MAX`, so the
/// conversion is exact.
///
/// # Panics
/// Panics for a count above `i64::MAX`. No count of items in memory is that large.
#[must_use]
pub fn count_i64(count: usize) -> i64 {
    i64::try_from(count).expect("a count of items in memory is at most isize::MAX")
}

/// A time as a `u64`. A time above `u64::MAX` units saturates (584 years in nanoseconds).
#[must_use]
pub fn time_u64(time: u128) -> u64 {
    u64::try_from(time).unwrap_or(u64::MAX)
}

/// A count of nanoseconds or of bytes in a larger unit (`1e9` for seconds or gigabytes), for a
/// line of the output.
// The standard library has no exact conversion from `u64` to `f64`. The value is only shown with
// one or two decimals, and the loss is below one unit of 2^-52 of the value.
#[allow(clippy::cast_precision_loss)]
#[must_use]
pub fn in_unit(value: u64, unit: f64) -> f64 {
    value as f64 / unit
}
