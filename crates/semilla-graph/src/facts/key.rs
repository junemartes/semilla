//! The identity of a stored result.

use sha2::{Digest, Sha256};

/// The version of the form and of the rules of [`Facts`](super::Facts). A change of the form or
/// of a rule adds one.
const FORMAT: u32 = 7;

/// The identity of the result of one [`FactSource`](super::FactSource). Two sources with the same
/// key have the same facts. The text form is a file name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactKey {
    /// The digest of the old tree, of the new tree, and of the names of the old files.
    pub(super) trees: String,
    /// The version text of rust-analyzer.
    pub(super) analyzer: String,
    /// True when the build scripts and the procedural macros of the project run.
    pub(super) project_code: bool,
}

impl std::fmt::Display for FactKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = if self.project_code { "code" } else { "plain" };
        let digest = Sha256::digest(format!("{}\n{}", self.trees, self.analyzer));
        write!(f, "facts-{FORMAT}-{code}-{digest:x}")
    }
}
