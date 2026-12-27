//! The common lines of two versions of a text.

use std::collections::BTreeMap;

use super::diff::Step;
use super::row::Range;
use super::text::WordChar;
use super::words::{WordDiff, Words};

/// One line of a text.
#[derive(Clone, Copy)]
pub(super) struct DiffLine<'t> {
    /// The text that makes two lines equal.
    pub(super) key: &'t str,
    pub(super) text: &'t str,
}

/// What two equal lines or words have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Common {
    /// Only brackets and other signs.
    Signs,
    Word,
}

/// The lines of the old text against the lines of the new text.
pub(super) struct LineDiff {
    /// Each old line and new line with a common part.
    pub(super) pairs: BTreeMap<[usize; 2], Common>,
    /// For each line of the two texts: the characters with no partner in the other text.
    pub(super) alone: [Vec<Vec<Range>>; 2],
}

impl Common {
    pub(super) fn of(text: &str) -> Self {
        if text.contains(WordChar::in_word) { Common::Word } else { Common::Signs }
    }
}

impl LineDiff {
    /// The most pairs of words that the comparison of some changed lines reads. Larger texts
    /// have no common words.
    const PAIRS: usize = 4_000_000;

    /// The equal lines are partners. The line breaks can be different, so the words of the
    /// lines between them can have partners too, if `has_words` is true.
    pub(super) fn of(old: &[DiffLine<'_>], new: &[DiffLine<'_>], has_words: bool) -> Self {
        let mut diff = LineDiff {
            pairs: BTreeMap::new(),
            alone: [old, new].map(|lines| vec![Vec::new(); lines.len()]),
        };
        let [old_keys, new_keys] = [old, new].map(|lines| lines.iter().map(|line| line.key).collect::<Vec<_>>());
        for step in Step::between(&old_keys, &new_keys) {
            match step {
                Step::Equal(before, after) => {
                    let common = before.clone().map(|line| Common::of(old_keys[line]));
                    diff.pairs.extend(before.zip(after).map(|(old, new)| [old, new]).zip(common));
                }
                Step::Change(before, after) => {
                    let words = WordDiff::between(&old[before.clone()], &new[after.clone()], has_words);
                    let starts = [before.start, after.start];
                    for (side, alone) in words.alone.into_iter().enumerate() {
                        let end = starts[side] + alone.len();
                        diff.alone[side].splice(starts[side]..end, alone);
                    }
                    diff.pairs.extend(
                        words
                            .pairs
                            .into_iter()
                            .map(|([old, new], common)| ([old + starts[0], new + starts[1]], common)),
                    );
                }
            }
        }
        diff
    }
}

impl WordDiff {
    fn between(old: &[DiffLine<'_>], new: &[DiffLine<'_>], has_words: bool) -> Self {
        let [old, new] = [old, new].map(|lines| Words::of(&lines.iter().map(|line| line.text).collect::<Vec<_>>()));
        if has_words && old.texts.len().saturating_mul(new.texts.len()) <= LineDiff::PAIRS {
            WordDiff::of(&old, &new)
        } else {
            WordDiff::all_alone(&old, &new)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Common, DiffLine, LineDiff};

    fn lines<'t>(texts: &[&'t str]) -> Vec<DiffLine<'t>> {
        texts.iter().map(|text| DiffLine { key: text, text }).collect()
    }

    #[test]
    fn a_line_with_new_breaks_is_the_partner_of_each_of_its_parts() {
        let diff = LineDiff::of(&lines(&["{", "run(a);", "}"]), &lines(&["{", "run(", "b", ");", "}"]), true);
        let pairs: Vec<([usize; 2], Common)> = diff.pairs.into_iter().collect();
        assert_eq!(
            pairs,
            [
                ([0, 0], Common::Signs),
                ([1, 1], Common::Word),
                ([1, 3], Common::Signs),
                ([2, 4], Common::Signs)
            ]
        );
        assert_eq!(diff.alone[0], [vec![], vec![[4, 5]], vec![]]);
        assert_eq!(diff.alone[1], [vec![], vec![], vec![[0, 1]], vec![], vec![]]);
    }

    #[test]
    fn a_text_with_no_words_has_only_equal_lines() {
        let diff = LineDiff::of(&lines(&["a b", "c"]), &lines(&["a d", "c"]), false);
        assert_eq!(diff.pairs.into_keys().collect::<Vec<_>>(), [[1, 1]]);
        assert_eq!(diff.alone[0], [vec![[0, 1], [2, 3]], vec![]]);
    }
}
