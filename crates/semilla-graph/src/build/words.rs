//! The words of some lines, and the changes between the words of two texts.

use std::collections::BTreeMap;

use super::diff::Step;
use super::linediff::Common;
use super::row::Range;
use super::text::{SourceText, WordChar};

/// The words and the signs of some lines.
pub(super) struct Words<'a> {
    pub(super) texts: Vec<&'a str>,
    /// The line and the characters of each word.
    places: Vec<(usize, Range)>,
    /// The count of the lines.
    lines: usize,
}

impl<'a> Words<'a> {
    pub(super) fn of(lines: &[&'a str]) -> Self {
        let words = lines
            .iter()
            .enumerate()
            .flat_map(|(line, text)| Self::of_line(text).into_iter().map(move |(range, word)| (word, (line, range))));
        let (texts, places) = words.unzip();
        Words {
            texts,
            places,
            lines: lines.len(),
        }
    }

    /// Each word, and each other character that is not white space.
    pub(super) fn of_line(line: &'a str) -> Vec<(Range, &'a str)> {
        let runs = line.runs().flat_map(|run| {
            let is_word = run.starts_with(WordChar::in_word);
            let parts: Vec<&str> = if is_word {
                vec![run]
            } else {
                run.split_inclusive(|_: char| true).collect()
            };
            parts
        });
        let placed = runs.scan(0, |end, part| {
            let start = *end;
            *end += part.chars().count();
            Some(([start, *end], part))
        });
        placed.filter(|(_, part)| !part.trim().is_empty()).collect()
    }

    /// The characters of some words, by their line.
    fn on_lines(&self, words: impl Iterator<Item = usize>) -> Vec<Vec<Range>> {
        let mut lines = vec![Vec::new(); self.lines];
        for (line, range) in words.map(|word| self.places[word]) {
            lines[line].push(range);
        }
        lines
    }
}

/// The words of the old lines and of the new lines.
pub(super) struct WordDiff {
    /// For each line of the old text and of the new text: the characters of the words with no
    /// partner in the other text.
    pub(super) alone: [Vec<Vec<Range>>; 2],
    /// Each old line and new line with an equal word, and what the two lines have in common.
    pub(super) pairs: BTreeMap<[usize; 2], Common>,
}

impl WordDiff {
    pub(super) fn of(old: &Words<'_>, new: &Words<'_>) -> Self {
        let steps = Step::between(&old.texts, &new.texts);
        let changes = || {
            steps.iter().filter_map(|step| match step {
                Step::Equal(..) => None,
                Step::Change(old, new) => Some((old.clone(), new.clone())),
            })
        };
        let equal = steps.iter().filter_map(|step| match step {
            Step::Equal(old, new) => Some(old.clone().zip(new.clone())),
            Step::Change(..) => None,
        });
        WordDiff {
            alone: [
                old.on_lines(changes().flat_map(|(old, _)| old)),
                new.on_lines(changes().flat_map(|(_, new)| new)),
            ],
            pairs: equal.flatten().fold(BTreeMap::new(), |mut pairs, (before, after)| {
                let common = pairs.entry([old.places[before].0, new.places[after].0]).or_insert(Common::Signs);
                *common = Common::of(old.texts[before]).max(*common);
                pairs
            }),
        }
    }

    /// Two texts with no common word.
    pub(super) fn all_alone(old: &Words<'_>, new: &Words<'_>) -> Self {
        WordDiff {
            alone: [old, new].map(|words| words.on_lines(0..words.texts.len())),
            pairs: BTreeMap::new(),
        }
    }
}
