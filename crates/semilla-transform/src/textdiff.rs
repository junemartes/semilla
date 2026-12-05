//! The text diff of two files: the changed lines, as a line diff of the texts gives them.
//!
//! - A line is changed when the longest common run of the two lists of lines does not hold it.
//!   Two lines are equal when their texts are equal byte by byte, so a line whose tokens only
//!   move to a different line, a new indent, and a changed comment are changed lines.
//! - A part whose product of the line counts is at most a limit is one longest common run.
//!   Above the limit, the diff takes the equal start and the equal end first, and a middle part
//!   above the limit is split at the lines that occur one time on each side and
//!   whose order both sides keep (the longest such chain), and each part between two such lines
//!   is a diff of its own. A part above the limit with no such line is changed whole.
//! - The view uses the same split with its own equality of two lines (`TextDiff::matched_by`),
//!   so a small change of a large text file is a small diff in the view too.

use std::collections::BTreeMap;

use crate::pairs::Lcs;

/// The largest product of the line counts that one longest common run aligns.
pub(crate) const ALIGN_LIMIT: usize = 4_000_000;

/// The changed lines of two texts: for each line of each side, true when it is changed.
pub(crate) struct TextDiff {
    pub(crate) old: Vec<bool>,
    pub(crate) new: Vec<bool>,
}

/// The line ids of the two texts (equal lines have equal ids), and the rule that two lines
/// with equal ids must also meet to be a pair (by their indexes).
struct Part<'a, F> {
    a: &'a [usize],
    b: &'a [usize],
    eq: F,
}

impl TextDiff {
    /// The changed lines of an old text and a new text.
    pub(crate) fn of(old: &str, new: &str) -> TextDiff {
        let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
        let mut a: Vec<usize> = Vec::new();
        let mut b: Vec<usize> = Vec::new();
        for (side, text) in [(&mut a, old), (&mut b, new)] {
            for line in text.lines() {
                let next = ids.len();
                side.push(*ids.entry(line).or_insert(next));
            }
        }
        let mut diff = TextDiff {
            old: vec![true; a.len()],
            new: vec![true; b.len()],
        };
        for (i, j) in TextDiff::matched_by(&a, &b, |_, _| true) {
            diff.old[i] = false;
            diff.new[j] = false;
        }
        diff
    }

    /// The pairs of equal lines of two lists of line ids, in order: two lines are equal when
    /// their ids are equal and `eq` holds for their indexes.
    pub(crate) fn matched_by(a: &[usize], b: &[usize], eq: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
        Part { a, b, eq }.matched((0, a.len()), (0, b.len()))
    }
}

impl<F: Fn(usize, usize) -> bool> Part<'_, F> {
    /// True if line `i` of the old side and line `j` of the new side are equal.
    fn same(&self, i: usize, j: usize) -> bool {
        self.a[i] == self.b[j] && (self.eq)(i, j)
    }

    /// The pairs of equal lines of the two ranges, in order.
    fn matched(&self, (alo, ahi): (usize, usize), (blo, bhi): (usize, usize)) -> Vec<(usize, usize)> {
        if (ahi - alo) * (bhi - blo) <= ALIGN_LIMIT {
            return self.middle((alo, ahi), (blo, bhi));
        }
        let head = (0..(ahi - alo).min(bhi - blo)).take_while(|k| self.same(alo + k, blo + k)).count();
        let (alo, blo) = (alo + head, blo + head);
        let tail = (1..=(ahi - alo).min(bhi - blo)).take_while(|k| self.same(ahi - k, bhi - k)).count();
        let (ahi, bhi) = (ahi - tail, bhi - tail);
        let start = (0..head).map(|k| (alo - head + k, blo - head + k));
        let end = (0..tail).map(|k| (ahi + k, bhi + k));
        let middle = self.middle((alo, ahi), (blo, bhi));
        start.chain(middle).chain(end).collect()
    }

    /// The pairs of equal lines of a part: one longest common run at most at the limit, else
    /// the parts between the anchors.
    fn middle(&self, (alo, ahi): (usize, usize), (blo, bhi): (usize, usize)) -> Vec<(usize, usize)> {
        let (k, m) = (ahi - alo, bhi - blo);
        if k == 0 || m == 0 {
            return Vec::new();
        }
        if k * m <= ALIGN_LIMIT {
            let lcs = Lcs { k, m }.run(|i, j| self.same(alo + i, blo + j));
            return lcs.into_iter().map(|(i, j)| (alo + i, blo + j)).collect();
        }
        let anchors = self.anchors((alo, ahi), (blo, bhi));
        if anchors.is_empty() {
            return Vec::new();
        }
        let bounds = anchors.iter().copied().chain(std::iter::once((ahi, bhi)));
        let mut at = (alo, blo);
        bounds
            .flat_map(|(i, j)| {
                let gap = self.matched((at.0, i), (at.1, j));
                at = (i + 1, j + 1);
                gap.into_iter().chain((i < ahi).then_some((i, j)))
            })
            .collect()
    }

    /// The lines that occur one time on each side, in the longest chain whose order both sides
    /// keep.
    fn anchors(&self, (alo, ahi): (usize, usize), (blo, bhi): (usize, usize)) -> Vec<(usize, usize)> {
        let count = |side: &[usize]| {
            side.iter()
                .enumerate()
                .fold(BTreeMap::new(), |mut map: BTreeMap<usize, (usize, usize)>, (k, id)| {
                    let entry = map.entry(*id).or_insert((0, k));
                    entry.0 += 1;
                    map
                })
        };
        let (ca, cb) = (count(&self.a[alo..ahi]), count(&self.b[blo..bhi]));
        let unique: Vec<(usize, usize)> = ca
            .iter()
            .filter_map(|(id, (n, i))| {
                let (nb, j) = cb.get(id)?;
                (*n == 1 && *nb == 1).then_some((alo + i, blo + j))
            })
            .filter(|(i, j)| (self.eq)(*i, *j))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        Self::chain(&unique)
    }

    /// The longest chain of pairs, sorted by the old line, whose new lines grow.
    fn chain(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
        // The index of the last pair of the best chain of each length, and the pair before each pair.
        let mut ends: Vec<usize> = Vec::new();
        let mut before: Vec<Option<usize>> = vec![None; pairs.len()];
        for (k, pair) in pairs.iter().enumerate() {
            let at = ends.partition_point(|e| pairs[*e].1 < pair.1);
            before[k] = at.checked_sub(1).map(|p| ends[p]);
            if at == ends.len() {
                ends.push(k);
            } else {
                ends[at] = k;
            }
        }
        let mut chain: Vec<(usize, usize)> = std::iter::successors(ends.last().copied(), |k| before[*k]).map(|k| pairs[k]).collect();
        chain.reverse();
        chain
    }
}
