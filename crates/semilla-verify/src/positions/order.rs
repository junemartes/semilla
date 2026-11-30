//! Step 9 of [`super::assign`]: the same items in a new order (design 55.5 and 56.5).

use std::collections::{BTreeMap, BTreeSet};

use semilla_syntax::Item;
use semilla_syntax::cover::{ModuleItem, Shape};

use super::{Assign, FileDiff, NEW, OLD, Open, ScopedItems, Trees, count, one_segment_use};

/// The module items of one file on the two sides, with their identities.
struct FileOrder<'a> {
    file: &'a String,
    diff: &'a FileDiff,
    shapes: [&'a Shape; 2],
    /// The identity of each module item of each side.
    ids: [Vec<Option<String>>; 2],
    /// The items with one identity on the two sides, in the old order: the index on each side,
    /// and true if the item can give a macro on one side.
    common: Vec<(usize, usize, bool)>,
    /// The new index of each old item in `common`.
    partner_of: BTreeMap<usize, usize>,
    /// The new items with a pair.
    used: Vec<bool>,
    /// The old items at a new place to an item that can give a macro.
    moved_set: BTreeSet<usize>,
}

impl<'a> FileOrder<'a> {
    /// The identity of a module item: the path of its item in the old tree. A `use` item has
    /// an identity only if it can name a macro in textual scope: then it has its text.
    fn new(trees: &Trees<'a>, file: &'a String, diff: &'a FileDiff, shapes: [&'a Shape; 2]) -> Self {
        let tree_item = |side: usize, lines: (usize, usize)| -> Option<&Item> {
            let items = trees.indexes[side].by_file.get(file.as_str())?;
            items
                .iter()
                .copied()
                .filter(|item| lines.0 <= item.line_start && item.line_end <= lines.1)
                .max_by_key(|item| (item.line_end - item.line_start, std::cmp::Reverse(item.path.len())))
        };
        let identity = |side: usize, item: &ModuleItem| -> Option<String> {
            if item.is_use {
                return one_segment_use(&item.key)
                    .then(|| item.key.replace(" :: ", "::").replace(" ;", ";").replace(" ( ", "(").replace(" ) ", ") "));
            }
            let path = &tree_item(side, item.lines)?.path;
            if side == OLD {
                return Some(path.clone());
            }
            match trees.back.get(path) {
                Some(old) => Some((*old).clone()),
                None => (!trees.renames.items.contains_key(path)).then(|| path.clone()),
            }
        };
        let ids: [Vec<Option<String>>; 2] = [OLD, NEW].map(|side| shapes[side].items.iter().map(|item| identity(side, item)).collect());
        FileOrder {
            file,
            diff,
            shapes,
            ids,
            common: Vec::new(),
            partner_of: BTreeMap::new(),
            used: vec![false; shapes[NEW].items.len()],
            moved_set: BTreeSet::new(),
        }
    }

    /// The items with one identity on the two sides. The order check of design 56.5 has each
    /// of them: their first lines go into `checked`.
    fn find_common(&mut self, checked: &mut BTreeSet<(String, usize, usize)>) {
        let [old_shape, new_shape] = self.shapes;
        let mut new_at: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for (index, item) in new_shape.items.iter().enumerate().rev() {
            if let Some(id) = &self.ids[NEW][index] {
                new_at.insert((item.container.as_str(), id.as_str()), index);
            }
        }
        for (index, item) in old_shape.items.iter().enumerate() {
            let Some(id) = &self.ids[OLD][index] else { continue };
            let Some(&other) = new_at.get(&(item.container.as_str(), id.as_str())) else {
                continue;
            };
            if self.partner_of.values().all(|used| *used != other) {
                self.partner_of.insert(index, other);
                self.common.push((index, other, item.source || new_shape.items[other].source));
                checked.insert((self.file.clone(), OLD, item.lines.0));
                checked.insert((self.file.clone(), NEW, new_shape.items[other].lines.0));
            }
        }
    }

    /// Design 56.5: a macro has a textual scope. The order of an item and of an item that can
    /// give a macro is a part of the meaning. For each pair with a different order on the two
    /// sides, the item with no pair of equal lines is the item at a new place: the entry of
    /// each such item in `common`, to the entries that it moved past.
    fn macro_moves(&self) -> BTreeMap<usize, Vec<usize>> {
        let [old_shape, new_shape] = self.shapes;
        let fixed = |entry: &(usize, usize, bool)| {
            let (old, new) = (old_shape.items[entry.0].lines, new_shape.items[entry.1].lines);
            self.diff
                .pairs
                .iter()
                .any(|(a, b)| old.0 <= a + 1 && *a < old.1 && new.0 <= b + 1 && *b < new.1)
        };
        let mut moves: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (x, first) in self.common.iter().enumerate() {
            for (y, second) in self.common.iter().enumerate().skip(x + 1) {
                if !(first.2 || second.2) || first.1 < second.1 || old_shape.items[first.0].container != old_shape.items[second.0].container {
                    continue;
                }
                let (own, other) = match (fixed(first), fixed(second)) {
                    (true, true) => continue,
                    (true, false) => (y, x),
                    (false, true) => (x, y),
                    (false, false) => {
                        if first.2 && !second.2 {
                            (y, x)
                        } else {
                            (x, y)
                        }
                    }
                };
                moves.entry(own).or_default().push(other);
            }
        }
        moves
    }

    /// The item of each move of `moves`, with the text of its fact and its lines.
    fn scoped_items(&mut self, moves: &BTreeMap<usize, Vec<usize>>) -> ScopedItems {
        let [old_shape, new_shape] = self.shapes;
        let mut scoped_items: ScopedItems = Vec::new();
        for (own, others) in moves {
            let (old_index, new_index, gives) = self.common[*own];
            let name = |entry: usize| format!("`{}`", self.ids[OLD][self.common[entry].0].as_deref().unwrap_or_default());
            let mut names: Vec<String> = others.iter().take(6).map(|other| name(*other)).collect();
            if others.len() > names.len() {
                names.push(format!("{} more", others.len() - names.len()));
            }
            let own_name = name(*own);
            let description = if gives {
                format!(
                    "moved {own_name} (it can give a macro) past {}: {}; a macro has a textual scope: a macro call in these items can have a new meaning",
                    count(others.len(), "item"),
                    names.join(", ")
                )
            } else {
                format!(
                    "moved {own_name} past {} that can give a macro: {}; a macro has a textual scope: a macro call in {own_name} can have a new meaning",
                    count(others.len(), "item"),
                    names.join(", ")
                )
            };
            self.used[new_index] = true;
            self.moved_set.insert(old_index);
            // The item of the fact: the item at a new place. For a `use` item: the first item
            // of the list that has a path.
            let anchor = std::iter::once(own)
                .chain(others)
                .map(|entry| self.common[*entry].0)
                .find(|index| !old_shape.items[*index].is_use)
                .and_then(|index| self.ids[OLD][index].clone());
            scoped_items.push((anchor, description, old_shape.items[old_index].lines, new_shape.items[new_index].lines));
        }
        scoped_items
    }

    /// The pairs of the same items in a new order, with an open line on each side.
    fn reordered_pairs(&mut self, open: &BTreeMap<(String, usize, usize), Open>) -> Vec<((usize, usize), (usize, usize))> {
        let [old_shape, new_shape] = self.shapes;
        let file = self.file;
        let has_open =
            |side: usize, lines: (usize, usize)| open.range((file.clone(), side, lines.0)..=(file.clone(), side, lines.1)).next().is_some();
        let mut pairs = Vec::new();
        for (old_index, old_item) in old_shape
            .items
            .iter()
            .enumerate()
            .filter(|(index, item)| !self.moved_set.contains(index) && has_open(OLD, item.lines))
        {
            let same = |item: &ModuleItem| item.container == old_item.container && item.key == old_item.key && item.is_use == old_item.is_use;
            let found = match &self.ids[OLD][old_index] {
                // The order of the item to each item that can give a macro is the same.
                Some(_) => self
                    .partner_of
                    .get(&old_index)
                    .map(|index| (*index, &new_shape.items[*index]))
                    .filter(|(index, item)| !self.used[*index] && same(item) && has_open(NEW, item.lines)),
                // The order of `use` items with a path of two segments or more never has a
                // meaning. An item with no identity moves only between the same items that
                // can give a macro, and only if it cannot give a macro.
                None if !old_item.is_use && old_item.source => None,
                None => new_shape.items.iter().enumerate().find(|(index, item)| {
                    !self.used[*index]
                        && self.ids[NEW][*index].is_none()
                        && same(item)
                        && (item.is_use || item.barrier == old_item.barrier)
                        && has_open(NEW, item.lines)
                }),
            };
            if let Some((index, new_item)) = found {
                self.used[index] = true;
                pairs.push((old_item.lines, new_item.lines));
            }
        }
        pairs
    }
}

impl Assign<'_> {
    /// Step 9. The same items in a new order (design 55.5): a pair of module items with equal
    /// tokens and equal comments. The order of the items has no meaning if the file has no
    /// macro in textual scope; the order of `use` items never has a meaning.
    pub(super) fn item_orders(&mut self) {
        for (file, diff) in self.diffs {
            let (Some(old_shape), Some(new_shape)) = (&diff.sides[OLD].shape, &diff.sides[NEW].shape) else {
                continue;
            };
            let mut order = FileOrder::new(&self.trees, file, diff, [old_shape, new_shape]);
            order.find_common(&mut self.checked);
            let moves = order.macro_moves();
            let scoped_items = order.scoped_items(&moves);
            let pairs = order.reordered_pairs(&self.open);
            self.scope_lines(file, diff, scoped_items);
            self.order_lines(file, pairs);
        }
    }

    /// The lines of a fact of the textual scope: the open lines of the item. An item with no
    /// open line has a fact for each of its changed lines: the fact gets these lines.
    fn scope_lines(&mut self, file: &str, diff: &FileDiff, scoped_items: ScopedItems) {
        for (own, description, old_lines, new_lines) in scoped_items {
            let mut lines: [BTreeSet<usize>; 2] = Default::default();
            for (side, range) in [(OLD, old_lines), (NEW, new_lines)] {
                let keys: Vec<(String, usize, usize)> = self
                    .open
                    .range((file.to_owned(), side, range.0)..=(file.to_owned(), side, range.1))
                    .map(|(key, _)| key.clone())
                    .collect();
                for key in keys {
                    self.open.remove(&key);
                    lines[side].insert(key.2);
                }
            }
            if lines[OLD].is_empty() && lines[NEW].is_empty() {
                let equal: [BTreeSet<usize>; 2] = [
                    diff.pairs.iter().map(|pair| pair.0 + 1).collect(),
                    diff.pairs.iter().map(|pair| pair.1 + 1).collect(),
                ];
                for (side, range) in [(OLD, old_lines), (NEW, new_lines)] {
                    lines[side] = (range.0..=range.1).filter(|line| !equal[side].contains(line)).collect();
                }
            }
            self.scope_facts.push((file.to_owned(), own, description, lines));
        }
    }

    /// The open lines of the same items in a new order are lines of the layout fact.
    fn order_lines(&mut self, file: &str, pairs: Vec<((usize, usize), (usize, usize))>) {
        for (old_lines, new_lines) in pairs {
            *self.reordered.entry(file.to_owned()).or_default() += 1;
            for (side, lines) in [(OLD, old_lines), (NEW, new_lines)] {
                let keys: Vec<(String, usize, usize)> = self
                    .open
                    .range((file.to_owned(), side, lines.0)..=(file.to_owned(), side, lines.1))
                    .map(|(key, _)| key.clone())
                    .collect();
                for key in keys {
                    self.open.remove(&key);
                    self.order.entry(file.to_owned()).or_default()[side].insert(key.2);
                }
            }
        }
    }
}
