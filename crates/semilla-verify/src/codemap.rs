//! Design 104: the entry of a map of code across functions (N bodies into M bodies).
//!
//! [R161-1] The pass that made the entries is removed, with the check of the oracle for each
//! set (design 161). Sections 104.4 to 104.7 of the design describe the pass as history. This
//! module keeps the type of the entry, because the plan of a stored step names it.

/// [R104.6-1] The entry of a map of code: the statement (or Semilla), its first node, and the
/// nodes of the real edits inside the map.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MapEntry {
    pub inline: bool,
    pub body: String,
    pub callee: String,
    pub first: usize,
    pub inside: Vec<usize>,
    /// "Semilla" for a map that Semilla derives alone (R104.7-1); empty for a statement.
    pub source: String,
}
