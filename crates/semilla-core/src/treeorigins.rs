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

    /// [R149-3] The old place of the first token of a new file that starts at or after a byte:
    /// the old file and the start of the old token. For a file that the check does not read, the
    /// same file and byte. `None` when a statement writes that token, or when the file has no
    /// token there.
    #[must_use]
    pub fn old_start(&self, file: &str, start: usize) -> Option<(String, usize)> {
        let Some(tokens) = self.files.get(file) else {
            return Some((file.to_string(), start));
        };
        let first = tokens.partition_point(|((from, _), _)| *from < start);
        match &tokens.get(first)?.1 {
            TokenOrigin::Old { file, bytes } => Some((file.clone(), bytes.0)),
            TokenOrigin::Made(_) => None,
        }
    }

    /// [R147-1] [R149-3] The old range of a new range (a macro call) among the old ranges
    /// `olds` (the old calls): the one old range that holds each old token of the new range, in
    /// the order of the old file. An old token in two old ranges is in the smaller one. `None`
    /// when a statement writes each token of the new range, or when its old tokens are in two old
    /// ranges, out of each old range, or out of order.
    #[must_use]
    pub fn old_range<'o>(&self, file: &str, range: (usize, usize), olds: &'o [(String, (usize, usize))]) -> Option<&'o (String, (usize, usize))> {
        let found: Vec<(String, (usize, usize))> = self
            .range(file, range)
            .into_iter()
            .filter_map(|origin| match origin {
                TokenOrigin::Old { file, bytes } => Some((file, bytes)),
                TokenOrigin::Made(_) => None,
            })
            .collect();
        let in_order = found.windows(2).all(|two| two[0].0 == two[1].0 && two[0].1.1 <= two[1].1.0);
        let holder = |(file, (start, end)): &(String, (usize, usize))| {
            olds.iter()
                .filter(|(at, (from, to))| at == file && from <= start && end <= to)
                .min_by_key(|(_, (from, to))| to - from)
        };
        let mut holders = found.iter().map(holder);
        let first = holders.next()??;
        (in_order && holders.all(|other| other.is_some_and(|other| std::ptr::eq(other, first)))).then_some(first)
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

    // [R149-3] The old start of the first token at or after a byte, and the old range that holds
    // the old tokens of a new range.
    #[test]
    fn a_token_has_its_old_start_and_a_new_range_has_its_one_old_range() {
        let origins = TokenOrigins {
            files: BTreeMap::from([(
                "src/lib.rs".to_string(),
                vec![
                    ((0, 2), old("src/lib.rs", 10, 12)),
                    ((3, 4), TokenOrigin::Made(1)),
                    ((5, 7), old("src/lib.rs", 15, 17)),
                    ((8, 9), old("src/lib.rs", 30, 31)),
                ],
            )]),
        };
        assert_eq!(origins.old_start("src/lib.rs", 0), Some(("src/lib.rs".to_string(), 10)));
        assert_eq!(origins.old_start("src/lib.rs", 3), None);
        assert_eq!(origins.old_start("src/lib.rs", 4), Some(("src/lib.rs".to_string(), 15)));
        assert_eq!(origins.old_start("src/lib.rs", 20), None);
        assert_eq!(origins.old_start("src/b.rs", 20), Some(("src/b.rs".to_string(), 20)));
        let olds = vec![
            ("src/lib.rs".to_string(), (10, 20)),
            ("src/lib.rs".to_string(), (25, 40)),
            ("src/lib.rs".to_string(), (0, 50)),
        ];
        assert_eq!(origins.old_range("src/lib.rs", (0, 7), &olds), Some(&olds[0]));
        assert_eq!(origins.old_range("src/lib.rs", (0, 9), &olds), None);
        assert_eq!(origins.old_range("src/lib.rs", (3, 4), &olds), None);
        assert_eq!(origins.old_range("src/b.rs", (12, 14), &olds), None);
    }
}
