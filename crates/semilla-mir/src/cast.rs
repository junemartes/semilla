//! The conversions of a count or an index to the number types of the records, and of bytes to
//! hexadecimal text.

/// The index of an item of a list of the driver as a `u32`: a list holds the points, the
/// arrows, the types, or the symbols of one crate, so it has fewer than 2^32 items.
pub(crate) fn index_u32(index: usize) -> u32 {
    u32::try_from(index).expect("a list of the driver has fewer than 2^32 items")
}

/// A count or an index as an `i64`. A count of items in memory or of the lines of a source
/// file is at most `isize::MAX`, so the conversion is exact.
pub(crate) fn count_i64(count: usize) -> i64 {
    i64::try_from(count).expect("a count of items in memory is at most isize::MAX")
}

/// The width in bits of an integer type of `bytes` bytes (at most 16 bytes, so at most 128 bits).
pub(crate) fn bits(bytes: usize) -> u32 {
    u32::try_from(8 * bytes).expect("an integer type has at most 16 bytes")
}

/// The bytes as lowercase hexadecimal text, two digits for each byte.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
