//! Steps 9a to 9c of [`super::assign`]: the item pairs of the tree, the equal tokens of the
//! tree compare, the pending lines, and the lines of a wider node.

use std::collections::BTreeMap;

use semilla_syntax::Item;
use semilla_syntax::cover::ModuleItem;

use super::{Assign, EqualPlaces, ItemGroups, Lines, NEW, OLD, Open, RangePairs, Side, equal_token, matches, wider_ranges};

impl<'a> Assign<'a> {
    /// Step 9a. The item pair (design 55.5). The tree pairs an item of the old tree with an
    /// item of the new tree. The line diff can pair a line of the item with a line of a
    /// different item: then the line is a changed line, and its tokens are equal in the item
    /// pair. The tokens of the two items give the changed tokens. A line with no changed token
    /// is a part of the nearest fact of the item. An item with no fact, whose open lines have
    /// no changed token, has a new layout only. A macro has a textual scope: the rule does not
    /// apply to an item that can give a macro, or that moved across such an item.
    pub(super) fn item_pairs(&mut self) {
        let mut groups: ItemGroups<'a> = BTreeMap::new();
        for (key, state) in &self.open {
            if !matches!(state, Open::Token | Open::Pending) {
                continue;
            }
            let Some(item) = self.trees.innermost(key.1, &key.0, key.2) else {
                continue;
            };
            let Some(other) = self.trees.partner(key.1, item).filter(|other| other.kind == item.kind) else {
                continue;
            };
            let (old_item, new_item) = if key.1 == OLD { (item, other) } else { (other, item) };
            // An item in a different file is a part of a move: the rule of step 8.
            if old_item.file != new_item.file {
                continue;
            }
            groups
                .entry(old_item.path.as_str())
                .or_insert((old_item, new_item, Vec::new()))
                .2
                .push(key.clone());
        }
        for (old_item, new_item, keys) in groups.into_values() {
            self.item_pair([old_item, new_item], &keys);
        }
    }

    /// The open lines `keys` of one item pair.
    fn item_pair(&mut self, items: [&'a Item; 2], keys: &[(String, usize, usize)]) {
        let (Some(old_diff), Some(new_diff)) = (self.diffs.get(&items[OLD].file), self.diffs.get(&items[NEW].file)) else {
            return;
        };
        let sides = [&old_diff.sides[OLD], &new_diff.sides[NEW]];
        if !self.same_chain(items, sides) {
            return;
        }
        let state = self.item_tokens(items, sides);
        // For each open line with no changed token: the fact of a rename on the line.
        let mut equal: EqualPlaces<'_> = Vec::new();
        for key in keys {
            let here = &sides[key.1].tokens_at[key.2 - 1];
            if here.iter().all(|index| state[key.1].contains_key(index)) {
                equal.push((key, here.iter().find_map(|index| state[key.1].get(index).copied().flatten())));
            }
        }
        let fact_count = self.fact_count;
        let claims = &self.claims;
        let in_item = |side: usize, line: usize| -> Option<(usize, usize)> {
            let item = items[side];
            claims
                .range((item.file.clone(), side, item.line_start)..=(item.file.clone(), side, item.line_end))
                .filter_map(|(at, facts)| {
                    facts
                        .iter()
                        .copied()
                        .find(|fact| *fact < fact_count)
                        .map(|fact| (at.2.abs_diff(line), fact))
                })
                .min()
        };
        let has_fact = in_item(OLD, 0).is_some() || in_item(NEW, 0).is_some();
        let all_equal = equal.len() == keys.len();
        for (key, rename) in equal {
            let fact = rename
                .filter(|fact| *fact < fact_count)
                .or_else(|| in_item(key.1, key.2).or_else(|| in_item(1 - key.1, 0)).map(|(_, fact)| fact));
            match fact {
                Some(fact) => {
                    self.lines_of[fact].entry(key.0.clone()).or_default()[key.1].insert(key.2);
                }
                None if !has_fact && all_equal => {
                    self.layout.entry(key.0.clone()).or_default()[key.1].insert(key.2);
                }
                None => continue,
            }
            self.open.remove(key);
        }
    }

    /// True if the module items around the two items, from the file to the item, agree. The
    /// order check of step 9 (design 56.5) gives a fact to each item of the chain that has a
    /// new order to an item that can give a macro. An item that the check does not have keeps
    /// the strict rule: it cannot give a macro, and the same items that can give a macro are
    /// before it.
    fn same_chain(&self, items: [&Item; 2], sides: [&Side; 2]) -> bool {
        let chain = |side: usize| -> Option<Vec<&ModuleItem>> {
            let line = items[side].line_end;
            Some(
                sides[side]
                    .shape
                    .as_ref()?
                    .items
                    .iter()
                    .filter(|item| item.lines.0 <= line && line <= item.lines.1)
                    .collect(),
            )
        };
        let (Some(old_chain), Some(new_chain)) = (chain(OLD), chain(NEW)) else {
            return false;
        };
        let in_check = |a: &ModuleItem, b: &ModuleItem| {
            self.checked.contains(&(items[OLD].file.clone(), OLD, a.lines.0)) && self.checked.contains(&(items[NEW].file.clone(), NEW, b.lines.0))
        };
        old_chain.len() == new_chain.len()
            && !old_chain
                .iter()
                .zip(&new_chain)
                .any(|(a, b)| a.container != b.container || (!in_check(a, b) && (a.source || b.source || a.barrier != b.barrier)))
    }

    /// The pairs of the tokens of the two items: for each token, the fact of its rename, or no
    /// fact for an equal token.
    fn item_tokens(&self, items: [&Item; 2], sides: [&Side; 2]) -> [BTreeMap<usize, Option<usize>>; 2] {
        let lists: [Vec<usize>; 2] = [OLD, NEW].map(|side| {
            let mut list: Vec<usize> = (items[side].line_start..=items[side].line_end)
                .flat_map(|line| sides[side].tokens_at.get(line - 1).into_iter().flatten().copied())
                .collect();
            list.dedup();
            list
        });
        let tokens = [sides[OLD].tokens(), sides[NEW].tokens()];
        let same = |i: usize, j: usize| self.words.same(&tokens[OLD][lists[OLD][i]], &tokens[NEW][lists[NEW][j]]);
        let mut state: [BTreeMap<usize, Option<usize>>; 2] = Default::default();
        for (i, j) in matches(lists[OLD].len(), lists[NEW].len(), &same) {
            let fact = self.words.fact(&tokens[OLD][lists[OLD][i]], &tokens[NEW][lists[NEW][j]]);
            state[OLD].insert(lists[OLD][i], fact);
            state[NEW].insert(lists[NEW][j], fact);
        }
        state
    }

    /// Step 9a2. A line with equal tokens in the pairs of the tree compare (design 59, B-b).
    /// Each token of a changed line with no fact is equal if the tree compare pairs it with an
    /// equal token. Then the line has no difference of the tree: it joins the nearest fact of
    /// its item, else it is a line of the layout fact (R55.5-1). A line with one token that is
    /// not equal stays open (B-c).
    pub(super) fn equal_tree_tokens(&mut self) {
        let open_tokens: Vec<(String, usize, usize)> = self
            .open
            .iter()
            .filter(|(_, state)| **state == Open::Token)
            .map(|(key, _)| key.clone())
            .collect();
        let (trees, fact_count) = (&self.trees, self.fact_count);
        let partner = |side: usize, item: &Item| trees.partner(side, item);
        for key in open_tokens {
            let (file, side, line) = (&key.0, key.1, key.2);
            let Some(source) = self.diffs.get(file).map(|diff| &diff.sides[side]).filter(|source| source.shape.is_some()) else {
                continue;
            };
            let here = &source.tokens_at[line - 1];
            if here.is_empty()
                || !here
                    .iter()
                    .all(|index| equal_token(side, file, &source.tokens()[*index], &trees.indexes, trees.node_pairs, &partner))
            {
                continue;
            }
            let Some(item) = trees.innermost(side, file, line) else { continue };
            if let Some(other) = partner(side, item) {
                let (old_item, new_item) = if side == OLD { (item, other) } else { (other, item) };
                let cause = format!(
                    "in `{}` (old lines {}-{} of `{}`, new lines {}-{} of `{}`)",
                    old_item.path, old_item.line_start, old_item.line_end, old_item.file, new_item.line_start, new_item.line_end, new_item.file
                );
                self.equal_lines.entry((file.clone(), cause)).or_default()[side].insert(line);
            }
            let claims = &self.claims;
            let near = |side: usize, line: usize| -> Option<usize> {
                claims
                    .range((item.file.clone(), side, item.line_start)..=(item.file.clone(), side, item.line_end))
                    .filter_map(|(at, facts)| {
                        facts
                            .iter()
                            .copied()
                            .find(|fact| *fact < fact_count)
                            .map(|fact| (at.2.abs_diff(line), fact))
                    })
                    .min()
                    .map(|(_, fact)| fact)
            };
            let other = partner(side, item);
            let fact = near(side, line).or_else(|| {
                other.and_then(|other| {
                    claims
                        .range((other.file.clone(), 1 - side, other.line_start)..=(other.file.clone(), 1 - side, other.line_end))
                        .find_map(|(_, facts)| facts.iter().copied().find(|fact| *fact < fact_count))
                })
            });
            match fact {
                Some(fact) => {
                    self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                }
                None => {
                    self.layout.entry(file.clone()).or_default()[side].insert(line);
                }
            }
            self.open.remove(&key);
        }
    }

    /// Step 9b. A line with equal tokens in a hunk that had a changed token with no fact: the
    /// rule of step 7 again, after the rules of steps 8 and 9. The line is a part of the edit
    /// next to it. With no fact in the hunk and no changed token with no fact, the hunk has a
    /// new layout only. If a changed token of the hunk has no fact, the line stays open.
    pub(super) fn pending_lines(&mut self) {
        let pending: Vec<(String, usize, usize)> = self
            .open
            .iter()
            .filter(|(_, state)| **state == Open::Pending)
            .map(|(key, _)| key.clone())
            .collect();
        for key in pending {
            let (file, side, line) = (&key.0, key.1, key.2);
            let Some(hunk) = self
                .hunks_of
                .get(file.as_str())
                .and_then(|hunks| hunks.iter().find(|hunk| hunk.range[side].0 <= line && line < hunk.range[side].1))
            else {
                continue;
            };
            let near = (hunk.range[side].0..hunk.range[side].1)
                .filter_map(|other| {
                    self.claims
                        .get(&(file.clone(), side, other))
                        .map(|facts| (other.abs_diff(line), facts[0]))
                })
                .min()
                .or_else(|| {
                    (hunk.range[1 - side].0..hunk.range[1 - side].1)
                        .find_map(|other| self.claims.get(&(file.clone(), 1 - side, other)).map(|facts| (0, facts[0])))
                });
            let token_left = [OLD, NEW].into_iter().any(|other_side| {
                (hunk.range[other_side].0..hunk.range[other_side].1)
                    .any(|other| self.open.get(&(file.clone(), other_side, other)) == Some(&Open::Token))
            });
            match near {
                Some((_, fact)) if fact < self.fact_count => {
                    self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                    self.open.remove(&key);
                }
                _ if token_left => {
                    self.open.insert(key, Open::Token);
                }
                _ => {
                    self.layout.entry(file.clone()).or_default()[side].insert(line);
                    self.open.remove(&key);
                }
            }
        }
    }

    /// Step 9c. A fact whose own lines are all equal lines of the command (design 55.2, rule 5;
    /// a statement at a new place between equal lines). The fact gets the changed lines of the
    /// smallest wider node that has a changed line: the node above the node of the edit, then
    /// the item, then each item around it, then the file. The rule gives a position only. It
    /// gives no line to the cover check: steps 7 to 9b already examined each of these lines.
    pub(super) fn wider_lines(&mut self) {
        for (fact, list) in self.scopes.edits_of.iter().enumerate() {
            if list.is_empty() || !self.lines_of[fact].is_empty() {
                continue;
            }
            let ranges: RangePairs = list
                .iter()
                .map(|index| [OLD, NEW].map(|side| wider_ranges(&self.edits[*index], side, self.trees.input, self.diffs, &self.trees.indexes)))
                .collect();
            let levels = ranges.iter().flat_map(|sides| sides.iter().map(Vec::len)).max().unwrap_or(0);
            for level in 0..levels {
                let found = self.level_lines(&ranges, level, levels);
                if !found.is_empty() {
                    self.lines_of[fact] = found;
                    self.report.wider_facts += 1;
                    break;
                }
            }
        }
    }

    /// The changed lines of the ranges of one level (step 9c). The file is the last range of a
    /// side: it waits for the last level.
    fn level_lines(&self, ranges: &RangePairs, level: usize, levels: usize) -> Lines {
        let mut found: Lines = BTreeMap::new();
        for sides in ranges {
            for side in [OLD, NEW] {
                let Some((file, (start, end))) = sides[side].get(level).or_else(|| sides[side].last()) else {
                    continue;
                };
                if level + 1 < levels && sides[side].len() <= level {
                    continue;
                }
                let Some(lines) = self.changed.get(file.as_str()) else { continue };
                let hit: Vec<usize> = lines[side].range(*start..=*end).copied().collect();
                if !hit.is_empty() {
                    found.entry(file.clone()).or_default()[side].extend(hit);
                }
            }
        }
        found
    }
}
