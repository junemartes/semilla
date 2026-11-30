//! Steps 7 and 8 of [`super::assign`]: the open lines of each hunk, and the lines of a moved
//! item.

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::cover::{LineToken, TokenClass};

use super::{Assign, DELIMITERS, FileDiff, Hunk, NEW, OLD, Open, claim, matches};

/// The lines of one hunk of a parsed file that no fact has yet.
struct OpenHunk<'h> {
    file: &'h String,
    diff: &'h FileDiff,
    hunk: &'h Hunk,
    /// The lines (side, line) of the hunk with no fact and no source place.
    free_lines: BTreeSet<(usize, usize)>,
    /// For each token of the hunk: the fact of its rename, or no fact for an equal token.
    state: [BTreeMap<usize, Option<usize>>; 2],
    /// The lines with equal tokens.
    equal: Vec<(usize, usize)>,
    /// The lines whose other tokens are equal delimiters.
    delimiters: Vec<(usize, usize)>,
    /// True if a token of the hunk changes and has no fact.
    changed_token: bool,
}

impl OpenHunk<'_> {
    fn free(&self, side: usize, line: usize) -> bool {
        self.free_lines.contains(&(side, line))
    }

    /// The nearest fact of a line in the hunk: on its side, else the first fact of the other
    /// side.
    fn near(&self, claims: &super::Claims, side: usize, line: usize, other_side: bool) -> Option<(usize, usize)> {
        let (file, range) = (self.file, self.hunk.range);
        let found = (range[side].0..range[side].1)
            .filter_map(|other| claims.get(&(file.clone(), side, other)).map(|facts| (other.abs_diff(line), facts[0])))
            .min();
        if !other_side {
            return found;
        }
        found.or_else(|| {
            (range[1 - side].0..range[1 - side].1).find_map(|other| claims.get(&(file.clone(), 1 - side, other)).map(|facts| (0, facts[0])))
        })
    }
}

impl Assign<'_> {
    /// Step 7. Each changed line with no fact: the tokens of its hunk on the two sides.
    pub(super) fn open_lines(&mut self) {
        for (file, diff) in self.diffs {
            let hunks = diff.hunks();
            self.hunks_of.insert(file.as_str(), hunks.clone());
            if !diff.parsed {
                for hunk in &hunks {
                    for side in [OLD, NEW] {
                        for line in hunk.range[side].0..hunk.range[side].1 {
                            if !self.claims.contains_key(&(file.clone(), side, line)) {
                                self.open.insert((file.clone(), side, line), Open::Token);
                            }
                        }
                    }
                }
                continue;
            }
            for hunk in &hunks {
                self.open_hunk(file, diff, hunk);
            }
        }
        // The lines that joined a fact are not open.
        self.open.retain(|_, state| *state != Open::Equal);
    }

    fn open_hunk(&mut self, file: &String, diff: &FileDiff, hunk: &Hunk) {
        let free_lines: BTreeSet<(usize, usize)> = [OLD, NEW]
            .into_iter()
            .flat_map(|side| (hunk.range[side].0..hunk.range[side].1).map(move |line| (side, line)))
            .filter(|(side, line)| {
                !self.claims.contains_key(&(file.clone(), *side, *line)) && !self.seen_places.contains(&(file.clone(), *side, *line))
            })
            .collect();
        if free_lines.is_empty() {
            return;
        }
        let mut open = OpenHunk {
            file,
            diff,
            hunk,
            free_lines,
            state: Default::default(),
            equal: Vec::new(),
            delimiters: Vec::new(),
            changed_token: false,
        };
        self.pair_hunk_tokens(&mut open);
        self.sort_hunk_lines(&mut open);
        self.join_delimiters(&mut open);
        self.join_equal_lines(&open);
    }

    /// The pairs of the tokens of the hunk. The lines with no fact pair first: a token of a
    /// line with a fact can be equal to a token of a line with no fact, and then it takes the
    /// pair of a different line.
    fn pair_hunk_tokens(&self, open: &mut OpenHunk) {
        let (diff, hunk) = (open.diff, open.hunk);
        let lists: [Vec<usize>; 2] = [OLD, NEW].map(|side| {
            let mut list: Vec<usize> = (hunk.range[side].0..hunk.range[side].1)
                .flat_map(|line| diff.sides[side].tokens_at[line - 1].iter().copied())
                .collect();
            list.dedup();
            list
        });
        let (old_tokens, new_tokens) = (diff.sides[OLD].tokens(), diff.sides[NEW].tokens());
        let free_lists: [Vec<usize>; 2] = [OLD, NEW].map(|side| {
            let mut list: Vec<usize> = (hunk.range[side].0..hunk.range[side].1)
                .filter(|line| open.free(side, *line))
                .flat_map(|line| diff.sides[side].tokens_at[line - 1].iter().copied())
                .collect();
            list.dedup();
            list
        });
        for lists in [&free_lists, &lists] {
            let same = |i: usize, j: usize| self.words.same(&old_tokens[lists[OLD][i]], &new_tokens[lists[NEW][j]]);
            for (i, j) in matches(lists[OLD].len(), lists[NEW].len(), &same) {
                let (old, new) = (lists[OLD][i], lists[NEW][j]);
                if open.state[OLD].contains_key(&old) || open.state[NEW].contains_key(&new) {
                    continue;
                }
                let fact = self.words.fact(&old_tokens[old], &new_tokens[new]);
                open.state[OLD].insert(old, fact);
                open.state[NEW].insert(new, fact);
            }
        }
    }

    /// Each free line of the hunk: a line of a rename, an equal line, a comment, a line of
    /// delimiters, or a line with a changed token.
    fn sort_hunk_lines(&mut self, open: &mut OpenHunk) {
        let (file, diff, hunk) = (open.file, open.diff, open.hunk);
        for side in [OLD, NEW] {
            let tokens = diff.sides[side].tokens();
            for line in hunk.range[side].0..hunk.range[side].1 {
                if !open.free(side, line) {
                    continue;
                }
                let here = &diff.sides[side].tokens_at[line - 1];
                let unmatched: Vec<&LineToken> = here
                    .iter()
                    .filter(|index| !open.state[side].contains_key(index))
                    .map(|index| &tokens[*index])
                    .collect();
                if let Some(fact) = here
                    .iter()
                    .find_map(|index| open.state[side].get(index).copied().flatten())
                    .filter(|_| unmatched.is_empty())
                {
                    // Each token of the line is equal, or it is a name of the rename.
                    self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                    claim(&mut self.claims, file, side, line, fact);
                } else if unmatched.is_empty() {
                    open.equal.push((side, line));
                } else if unmatched.iter().all(|token| token.class == TokenClass::Comment) {
                    self.open.insert((file.clone(), side, line), Open::Comment);
                } else if unmatched
                    .iter()
                    .all(|token| token.class == TokenClass::Code && DELIMITERS.contains(&token.text.as_str()))
                {
                    open.delimiters.push((side, line));
                } else {
                    self.open.insert((file.clone(), side, line), Open::Token);
                    open.changed_token = true;
                }
            }
        }
    }

    /// A delimiter has no meaning alone: the tree has an edit for each change of its shape. A
    /// line whose other tokens are equal is a part of the edit next to it in the hunk. With no
    /// fact in the hunk, the line stays open.
    fn join_delimiters(&mut self, open: &mut OpenHunk) {
        let file = open.file;
        for (side, line) in std::mem::take(&mut open.delimiters) {
            match open.near(&self.claims, side, line, false) {
                Some((_, fact)) if fact < self.fact_count => {
                    self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                    self.open.insert((file.clone(), side, line), Open::Equal);
                }
                _ => {
                    self.open.insert((file.clone(), side, line), Open::Token);
                    open.changed_token = true;
                }
            }
        }
    }

    /// A line with equal tokens is a part of the edit next to it in the hunk. A hunk with no
    /// fact and no changed token has a new layout only. A hunk with a changed token that has
    /// no fact proves nothing for its other lines: they stay open.
    fn join_equal_lines(&mut self, open: &OpenHunk) {
        let file = open.file;
        for &(side, line) in &open.equal {
            match open.near(&self.claims, side, line, true) {
                Some((_, fact)) if fact < self.fact_count => {
                    self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                    self.open.insert((file.clone(), side, line), Open::Equal);
                }
                _ if open.changed_token => {
                    self.open.insert((file.clone(), side, line), Open::Pending);
                }
                _ => {
                    self.layout.entry(file.clone()).or_default()[side].insert(line);
                }
            }
        }
    }

    /// Step 8. A moved item has each changed line of its old and its new range that no other
    /// fact has: the diff of the pair gives a fact for each token that differs (design 49.3).
    pub(super) fn moved_item_lines(&mut self) {
        for &(fact, old_item, new_item) in &self.moves {
            for (side, item) in [(OLD, old_item), (NEW, new_item)] {
                let keys: Vec<(String, usize, usize)> = self
                    .open
                    .range((item.file.clone(), side, item.line_start)..=(item.file.clone(), side, item.line_end))
                    .map(|(key, _)| key.clone())
                    .collect();
                for key in keys {
                    self.open.remove(&key);
                    self.lines_of[fact].entry(key.0.clone()).or_default()[side].insert(key.2);
                    claim(&mut self.claims, &key.0, side, key.2, fact);
                }
            }
        }
    }
}
