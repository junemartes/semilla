//! [R147-1] The origin of each token of the new tree of a step with a tree intent file, as data
//! from the check of the library: an old token, or the statement that writes it. A reader pairs
//! a node of the new tree (a macro call) with its old code by these origins, with no matching of
//! its own.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The origin of one token of the new tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenOrigin {
    /// An old token: its file and its byte range in the old tree.
    Old { file: String, bytes: (usize, usize) },
    /// Text that the statement with this number writes.
    Made(usize),
}

/// The tokens of one file in the order of the file: the byte range of each one with its origin.
pub type FileTokens = Vec<((usize, usize), TokenOrigin)>;

/// The origins of the tokens of the new tree. A file of the new tree with no entry is a file
/// that the check does not read: its text is the text of the old file at the same path, so each
/// of its tokens is the old token at the same bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenOrigins {
    /// Each token of each file that the check reads (no comment, no trailing `,` that the
    /// compare does not count), in the order of the file, with its origin.
    pub files: BTreeMap<String, FileTokens>,
}

impl TokenOrigins {
    /// The origin of each token inside a byte range of a file of the new tree, in the order of
    /// the file. For a file that the check does not read, the one old range at the same bytes.
    #[must_use]
    pub fn range(&self, file: &str, (start, end): (usize, usize)) -> Vec<TokenOrigin> {
        let Some(tokens) = self.files.get(file) else {
            return vec![TokenOrigin::Old {
                file: file.to_string(),
                bytes: (start, end),
            }];
        };
        let first = tokens.partition_point(|((from, _), _)| *from < start);
        tokens[first..]
            .iter()
            .take_while(|((_, to), _)| *to <= end)
            .map(|(_, origin)| origin.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old(file: &str, start: usize, end: usize) -> TokenOrigin {
        TokenOrigin::Old {
            file: file.to_string(),
            bytes: (start, end),
        }
    }

    #[test]
    fn a_range_has_the_origins_of_its_tokens_and_an_unread_file_keeps_its_bytes() {
        let origins = TokenOrigins {
            files: BTreeMap::from([(
                "src/lib.rs".to_string(),
                vec![
                    ((0, 2), old("src/lib.rs", 0, 2)),
                    ((3, 4), TokenOrigin::Made(2)),
                    ((5, 7), old("src/a.rs", 9, 11)),
                ],
            )]),
        };
        assert_eq!(origins.range("src/lib.rs", (3, 7)), vec![TokenOrigin::Made(2), old("src/a.rs", 9, 11)]);
        assert_eq!(origins.range("src/lib.rs", (1, 4)), vec![TokenOrigin::Made(2)]);
        assert_eq!(origins.range("src/b.rs", (4, 9)), vec![old("src/b.rs", 4, 9)]);
    }
}
