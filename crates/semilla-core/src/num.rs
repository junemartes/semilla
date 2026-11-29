//! The conversions of a count or a time to the number types of a share or a display.

/// A count as an `f64`, for a share or a size in the output. The count is below 2^32 (a count of
/// lines, of bytes of a text, or of items), so the value is exact.
pub(crate) fn count_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).expect("a count of a share is below 2^32"))
}

/// A time in nanoseconds as a `u64`. A time above `u64::MAX` nanoseconds (584 years) saturates.
pub(crate) fn nanos_u64(nanos: u128) -> u64 {
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

/// A time in nanoseconds as seconds, for a timing line.
// The standard library has no exact conversion from `u64` to `f64`. The value is only shown with
// two decimals, and the loss is below 1 ns for each time under 104 days.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn seconds(nanos: u64) -> f64 {
    nanos as f64 / 1e9
}
