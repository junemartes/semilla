//! The files that the web page reads.

use std::collections::BTreeMap;

/// The JSON files of one page, by name.
///
/// - `index.json`: the map, the text of each changed item, the moves, and the call edges.
/// - `names.json`: the signatures and the comments of the names.
/// - `fN.json`: the text of the items with no change of file N.
/// - `sN.json`: the full text of file N.
///
/// The page reads the last two only when it opens an item of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageFiles {
    pub files: BTreeMap<String, String>,
}
