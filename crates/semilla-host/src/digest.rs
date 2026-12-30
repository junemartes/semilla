//! The digests of Semilla: the key of a stored value and the name of a content. A digest of a key
//! is the first 16 bytes of SHA-256, and a name of a content is SHA-256 in hexadecimal digits.

use sha2::{Digest as _, Sha256};

/// A digest of a text: the first 16 bytes of its SHA-256 digest.
pub type Digest = [u8; 16];

/// The digest of a text.
#[must_use]
pub fn digest(text: &str) -> Digest {
    digest_bytes(text.as_bytes())
}

/// The digest of bytes.
#[must_use]
pub fn digest_bytes(bytes: &[u8]) -> Digest {
    let full = Sha256::digest(bytes);
    let mut out = [0u8; 16];
    out.copy_from_slice(&full[..16]);
    out
}

/// The SHA-256 digest of a text, in hexadecimal digits.
#[must_use]
pub fn sha(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    hex(&digest)
}

/// The bytes as lowercase hexadecimal text, two digits for each byte.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
