//! The equal blocks and the changes between two sequences.
//!
//! The longest equal block comes first. Then the same rule runs on the parts before it and
//! after it. When two blocks have the same length, the first block of the old sequence wins,
//! then the first block of the new sequence.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// One part of the way from the old sequence to the new sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Equal(Range<usize>),
    /// The removed elements of the old sequence and the added elements of the new sequence.
    Change(Range<usize>, Range<usize>),
}

/// Two sequences, with the places of each element in the new sequence.
pub(super) struct Sequences<'a, T> {
    old: &'a [T],
    size: usize,
    places: HashMap<&'a T, Vec<usize>>,
}

/// An equal block: its first places and its length.
#[derive(Clone, Copy, Debug, Default)]
struct Block {
    old: usize,
    new: usize,
    size: usize,
}

/// A part of the two sequences.
type Part = (Range<usize>, Range<usize>);

impl<'a, T: Eq + Hash> Sequences<'a, T> {
    pub(super) fn new(old: &'a [T], new: &'a [T]) -> Self {
        let mut places: HashMap<&T, Vec<usize>> = HashMap::new();
        new.iter()
            .enumerate()
            .for_each(|(at, element)| places.entry(element).or_default().push(at));
        Sequences {
            old,
            size: new.len(),
            places,
        }
    }

    pub(super) fn steps(&self) -> Vec<Step> {
        let end = Block {
            old: self.old.len(),
            new: self.size,
            size: 0,
        };
        let mut at = Block::default();
        self.blocks()
            .into_iter()
            .chain([end])
            .flat_map(|block| {
                let change = Step::Change(at.old..block.old, at.new..block.new);
                let equal = Step::Equal(block.new..block.new + block.size);
                at.old = block.old + block.size;
                at.new = block.new + block.size;
                [change, equal]
            })
            .filter(|step| !step.is_empty())
            .collect()
    }

    /// The equal blocks in their order. Two blocks with nothing between them are one block.
    fn blocks(&self) -> Vec<Block> {
        let mut found = Vec::new();
        let mut open: Vec<Part> = vec![(0..self.old.len(), 0..self.size)];
        while let Some(part) = open.pop() {
            found.extend(self.split(&part, &mut open));
        }
        found.sort_by_key(|block| block.old);
        found.into_iter().fold(Vec::new(), Block::join)
    }

    /// The longest block of a part. The parts on its two sides stay open.
    fn split(&self, (old, new): &Part, open: &mut Vec<Part>) -> Option<Block> {
        let block = self.longest(old, new);
        let sides = [
            (old.start..block.old, new.start..block.new),
            (block.old + block.size..old.end, block.new + block.size..new.end),
        ];
        (block.size > 0).then(|| {
            open.extend(sides.into_iter().filter(|(old, new)| !old.is_empty() && !new.is_empty()));
            block
        })
    }

    fn longest(&self, old: &Range<usize>, new: &Range<usize>) -> Block {
        let mut best = Block::default();
        old.clone().fold(Vec::new(), |row, at| {
            let row = self.row(at, new, &row);
            best = Block::better(best, at, &row);
            row
        });
        best
    }

    /// The equal blocks that end at element `at` of the old sequence: the last place in the new
    /// sequence and the length of each one. `above` has the blocks of the element before it.
    fn row(&self, at: usize, new: &Range<usize>, above: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let places = self.places.get(&self.old[at]).map_or(&[][..], Vec::as_slice);
        let first = places.partition_point(|&place| place < new.start);
        let last = places.partition_point(|&place| place < new.end);
        let size_at = |place: usize| above.binary_search_by_key(&place, |block| block.0).map_or(0, |found| above[found].1);
        places[first..last]
            .iter()
            .map(|&place| (place, 1 + place.checked_sub(1).map_or(0, size_at)))
            .collect()
    }
}

impl Block {
    /// The first of the longest blocks: the best block so far, or a block that ends at `at`.
    fn better(best: Block, at: usize, row: &[(usize, usize)]) -> Block {
        row.iter().fold(best, |best, &(place, size)| {
            if size > best.size {
                Block {
                    old: at + 1 - size,
                    new: place + 1 - size,
                    size,
                }
            } else {
                best
            }
        })
    }

    fn join(mut joined: Vec<Block>, next: Block) -> Vec<Block> {
        match joined.last_mut() {
            Some(last) if last.old + last.size == next.old && last.new + last.size == next.new => last.size += next.size,
            _ => joined.push(next),
        }
        joined
    }
}

impl Step {
    fn is_empty(&self) -> bool {
        match self {
            Step::Equal(new) => new.is_empty(),
            Step::Change(old, new) => old.is_empty() && new.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Sequences, Step};

    fn steps(old: &str, new: &str) -> Vec<Step> {
        let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        Sequences::new(&old, &new).steps()
    }

    #[test]
    fn the_longest_block_wins_over_an_earlier_short_block() {
        assert_eq!(
            steps("abxcde", "cdeab"),
            [Step::Change(0..3, 0..0), Step::Equal(0..3), Step::Change(6..6, 3..5)]
        );
    }

    #[test]
    fn the_first_of_two_blocks_with_one_length_wins() {
        assert_eq!(steps("a", "aba"), [Step::Equal(0..1), Step::Change(1..1, 1..3)]);
    }

    #[test]
    fn two_blocks_with_nothing_between_them_are_one_step() {
        assert_eq!(steps("aab", "aab"), [Step::Equal(0..3)]);
        assert_eq!(steps("", ""), []);
    }
}
