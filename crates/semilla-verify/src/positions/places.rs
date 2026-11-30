//! Step 6a of [`super::assign`]: a module whose source place changes (design 56.3).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::Category;
use semilla_syntax::cover::{LineToken, TokenClass};
use semilla_syntax::{Item, ItemKind};

use super::{Assign, Lines, ModulePlace, NEW, OLD, PlaceFact, Side, Trees, Words, claim, count, matches};

/// A token: 0 and its index in the file of the place, or 1 and its index in the file of the
/// `mod` line.
type Ref = (usize, usize);

/// The tokens of each pair of the tree: the key is the path of the old item. The tokens that
/// are in no item have the empty key.
type TokenGroups = BTreeMap<String, [Vec<Ref>; 2]>;

/// One module whose source place changes: a new file, a block that is now a file, or a file
/// that is now a block.
struct Place<'a> {
    old_path: &'a String,
    new_path: &'a String,
    /// The old place and the new place.
    places: [ModulePlace; 2],
    sides: [&'a Side; 2],
    /// The first and the last line of the place on each side.
    range: [(usize, usize); 2],
    /// The side with a file, if the other side has a block.
    file_side: Option<usize>,
    /// The `mod` line of the side with a file, if the other side has a block: its tokens pair
    /// with the tokens of the start of the block. The side, the file, its source, and the first
    /// and the last line.
    header: Option<(usize, &'a String, &'a Side, usize, usize)>,
    /// The fact of each token in a pair: the fact of a rename, or no fact for an equal token.
    state: [BTreeMap<Ref, Option<usize>>; 2],
    /// The tokens that are the change of the place: the `{` and the `}` of the block, and the
    /// `;` of the `mod` line.
    frame: [BTreeSet<Ref>; 2],
    /// The nodes whose meaning depends on the path of the file (rule 5).
    dependent: Vec<String>,
    dependent_lines: [BTreeSet<usize>; 2],
}

impl<'a> Place<'a> {
    fn new(state: &Assign<'a>, old_path: &'a String) -> Option<Self> {
        let (input, diffs) = (state.trees.input, state.diffs);
        let new_path = state.trees.renames.items.get(old_path).unwrap_or(old_path);
        let (Some(old_place), Some(new_place)) = (ModulePlace::of(input.before, old_path), ModulePlace::of(input.after, new_path)) else {
            return None;
        };
        if old_place.inline == new_place.inline && (old_place.inline || old_place.file == new_place.file) {
            return None;
        }
        let (Some(old_diff), Some(new_diff)) = (diffs.get(&old_place.file), diffs.get(&new_place.file)) else {
            return None;
        };
        let sides = [&old_diff.sides[OLD], &new_diff.sides[NEW]];
        if sides.iter().any(|side| side.shape.is_none()) {
            return None;
        }
        let places = [old_place, new_place];
        let range = [OLD, NEW].map(|side| (places[side].lines.0, places[side].lines.1.min(sides[side].lines.len())));
        let file_side = if places[OLD].inline == places[NEW].inline {
            None
        } else {
            Some(if places[OLD].inline { NEW } else { OLD })
        };
        let header = file_side.and_then(|side| {
            let (file, first, last) = places[side].header.as_ref()?;
            let (file, diff) = diffs.get_key_value(file)?;
            Some((side, file, &diff.sides[side], *first, *last))
        });
        Some(Place {
            old_path,
            new_path,
            places,
            sides,
            range,
            file_side,
            header,
            state: Default::default(),
            frame: Default::default(),
            dependent: Vec::new(),
            dependent_lines: Default::default(),
        })
    }

    fn token(&self, side: usize, at: Ref) -> &'a LineToken {
        match (at.0, self.header) {
            (1, Some((_, _, source, _, _))) => &source.tokens()[at.1],
            _ => &self.sides[side].tokens()[at.1],
        }
    }

    fn in_place(&self, side: usize, item: &Item) -> bool {
        item.file == self.places[side].file && self.range[side].0 <= item.line_start && item.line_end <= self.range[side].1
    }

    /// The tokens of each pair of the tree, and the tokens of the module that are in no item.
    fn token_groups(&self, trees: &Trees) -> TokenGroups {
        let mut groups: TokenGroups = BTreeMap::new();
        if let Some((side, _, source, first, last)) = self.header {
            let list = &mut groups.entry(String::new()).or_default()[side];
            for line in first..=last {
                list.extend(
                    source
                        .tokens_at
                        .get(line - 1)
                        .into_iter()
                        .flatten()
                        .filter(|index| source.tokens()[**index].start.0 == line)
                        .map(|index| (1, *index)),
                );
            }
        }
        for side in [OLD, NEW] {
            for line in self.range[side].0..=self.range[side].1 {
                let key = match trees.innermost(side, &self.places[side].file, line) {
                    None => Some(String::new()),
                    Some(item) => trees
                        .partner(side, item)
                        .filter(|other| other.kind == item.kind && self.in_place(1 - side, other))
                        .map(|other| if side == OLD { item.path.clone() } else { other.path.clone() }),
                };
                let Some(key) = key else { continue };
                let here = self.sides[side].tokens_at[line - 1]
                    .iter()
                    .filter(|index| self.sides[side].tokens()[**index].start.0 == line)
                    .map(|index| (0, *index));
                groups.entry(key).or_default()[side].extend(here);
            }
        }
        groups
    }

    /// The pairs of the tokens of each group.
    fn pair_tokens(&mut self, groups: &TokenGroups, words: &Words) {
        for lists in groups.values() {
            let pairs = matches(lists[OLD].len(), lists[NEW].len(), &|i, j| {
                words.same(self.token(OLD, lists[OLD][i]), self.token(NEW, lists[NEW][j]))
            });
            for (i, j) in pairs {
                let fact = words.fact(self.token(OLD, lists[OLD][i]), self.token(NEW, lists[NEW][j]));
                self.state[OLD].insert(lists[OLD][i], fact);
                self.state[NEW].insert(lists[NEW][j], fact);
            }
        }
    }

    /// The tokens that are the change of the place.
    fn find_frame(&mut self, groups: &TokenGroups) {
        let (Some(file_side), Some(lists)) = (self.file_side, groups.get("")) else {
            return;
        };
        let block_side = 1 - file_side;
        let list = &lists[block_side];
        let name = self.places[block_side].name.as_str();
        let open_at = (2..list.len()).find(|&at| {
            self.token(block_side, list[at]).text == "{"
                && self.token(block_side, list[at - 1]).text == name
                && self.token(block_side, list[at - 2]).text == "mod"
        });
        let close = list.last().filter(|last| self.token(block_side, **last).text == "}");
        if let (Some(open_at), Some(close)) = (open_at, close) {
            let frame: Vec<Ref> = [list[open_at], *close]
                .into_iter()
                .filter(|at| !self.state[block_side].contains_key(at))
                .collect();
            self.frame[block_side].extend(frame);
        }
        if let Some(last) = lists[file_side]
            .iter()
            .rfind(|at| at.0 == 1)
            .filter(|last| self.token(file_side, **last).text == ";" && !self.state[file_side].contains_key(*last))
        {
            self.frame[file_side].insert(*last);
        }
    }

    /// The nodes whose meaning depends on the path of the file (rule 5). The fact names each
    /// one. Such a node is not in the count of the lines that keep their tokens.
    /// `list_start` is true for a token before an expression in a list.
    fn find_dependent(&mut self, list_start: &impl Fn(&str) -> bool) {
        for side in [OLD, NEW] {
            let range = self.range[side];
            let tokens: Vec<&LineToken> = self.sides[side]
                .tokens()
                .iter()
                .filter(|token| !token.void && token.class != TokenClass::Comment && range.0 <= token.start.0 && token.start.0 <= range.1)
                .collect();
            for (at, here) in tokens.iter().enumerate() {
                let text = |offset: usize| tokens.get(at + offset).map_or("", |token| token.text.as_str());
                let before = if at > 0 { tokens[at - 1].text.as_str() } else { "" };
                let end = if semilla_core::names::depends_on_file_path(&here.text) && text(1) == "!" {
                    macro_end(&tokens, at)
                } else if here.text == "path" && text(1) == "=" && list_start(before) {
                    at + 2
                } else {
                    continue;
                };
                let end = end.min(tokens.len() - 1);
                self.dependent_lines[side].extend(here.start.0..=tokens[end].end_line);
                if side == NEW {
                    let mut label: String = tokens[at..=end]
                        .iter()
                        .map(|token| token.text.as_str())
                        .collect::<Vec<_>>()
                        .join(if here.text == "path" { " " } else { "" });
                    if label.chars().count() > 60 {
                        label = format!("{}…", label.chars().take(60).collect::<String>());
                    }
                    self.dependent.push(format!("`{label}` (`{}:{}`)", self.places[NEW].file, here.start.0));
                }
            }
        }
    }

    /// The items of the old place that are in no other item, and the count of the ones that
    /// keep each token. A module and a `use` line are not in the count.
    fn kept_items(&self, trees: &Trees) -> (usize, usize) {
        let all: Vec<&Item> = trees.indexes[OLD]
            .by_file
            .get(self.places[OLD].file.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|item| self.in_place(OLD, item) && !matches!(item.kind, ItemKind::Use | ItemKind::Mod))
            .collect();
        let outer: Vec<&Item> = all
            .iter()
            .copied()
            .filter(|item| {
                !all.iter().any(|other| {
                    other.path != item.path
                        && other.line_start <= item.line_start
                        && item.line_end <= other.line_end
                        && (other.line_start, other.line_end) != (item.line_start, item.line_end)
                })
            })
            .filter(|item| !item.path.contains('.'))
            .collect();
        let keeps = |item: &Item| -> bool {
            let Some(other) = trees
                .partner(OLD, item)
                .filter(|other| other.kind == item.kind && self.in_place(NEW, other))
            else {
                return false;
            };
            [(OLD, item), (NEW, other)].into_iter().all(|(side, item)| {
                (item.line_start..=item.line_end).all(|line| {
                    !self.dependent_lines[side].contains(&line)
                        && self.sides[side].tokens_at[line - 1]
                            .iter()
                            .all(|index| self.state[side].get(&(0, *index)) == Some(&None))
                })
            })
        };
        (outer.iter().filter(|item| keeps(item)).count(), outer.len())
    }

    /// The fact of the source place, with the lines that keep their tokens.
    fn fact(&self, trees: &Trees, lines: Lines, kept: [usize; 2]) -> PlaceFact {
        let (old_path, new_path) = (self.old_path, self.new_path);
        let (kept_items, outer) = self.kept_items(trees);
        let place_text = |place: &ModulePlace| {
            if place.inline {
                format!("a block in `{}`", place.file)
            } else {
                format!("file `{}`", place.file)
            }
        };
        let name = if old_path == new_path {
            format!("`{old_path}`")
        } else {
            format!("`{old_path}` (now `{new_path}`)")
        };
        let line_text = if kept[OLD] == kept[NEW] {
            count(kept[OLD], "line")
        } else {
            format!("{} and {}", count(kept[OLD], "old line"), count(kept[NEW], "new line"))
        };
        let mut description = format!(
            "source place of {name}: {} → {}; {kept_items} of {} and {line_text} keep their tokens",
            place_text(&self.places[OLD]),
            place_text(&self.places[NEW]),
            count(outer, "item")
        );
        // The category (design 54.2): `move` is a new place with the same tokens. A node that
        // depends on the path of the file can change the behavior: a macro call gives
        // `macro`, a `path` attribute gives `attribute`.
        let mut category = Category::Move;
        if !self.dependent.is_empty() {
            category = if self.dependent.iter().any(|label| !label.starts_with("`path ")) {
                Category::Macro
            } else {
                Category::Attribute
            };
            let _ = write!(
                description,
                "; the meaning of {} depends on the path of the file: {}",
                count(self.dependent.len(), "node"),
                self.dependent.join(", ")
            );
        }
        let item = trees.input.before.items.contains_key(old_path).then(|| old_path.clone());
        PlaceFact {
            file: self.places[NEW].file.clone(),
            category,
            description,
            lines,
            item,
        }
    }
}

/// The last token of a macro call at `at`: the end of its input.
fn macro_end(tokens: &[&LineToken], at: usize) -> usize {
    let mut depth = 0usize;
    let mut end = at + 1;
    for (offset, other) in tokens[at + 2..].iter().enumerate() {
        match other.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        end = at + 2 + offset;
        if depth == 0 {
            break;
        }
    }
    end
}

impl<'a> Assign<'a> {
    /// Step 6a. A module whose source place changes (design 56.3): a new file, a block that is
    /// now a file, or a file that is now a block. The identity of the module and of its items
    /// is the path in the item tree. The tokens of each item pair of the tree compare, and the
    /// tokens of the module that are in no item compare. A line whose tokens are all in a pair
    /// with equal tokens keeps its tokens: it is a line of the fact of the source place. A line
    /// with an edit stays in the fact of the edit. The step is before step 7: a line of the
    /// place is not a line of the nearest edit of its hunk.
    /// `list_start` is true for a token before an expression in a list.
    pub(super) fn module_places(&mut self, list_start: &impl Fn(&str) -> bool) {
        let input = self.trees.input;
        let module_paths: BTreeSet<&String> = input
            .before
            .module_files
            .keys()
            .chain(
                input
                    .before
                    .items
                    .iter()
                    .filter(|(_, item)| item.kind == ItemKind::Mod)
                    .map(|(path, _)| path),
            )
            .collect();
        for old_path in module_paths {
            let Some(mut place) = Place::new(self, old_path) else { continue };
            let groups = place.token_groups(&self.trees);
            place.pair_tokens(&groups, &self.words);
            place.find_frame(&groups);
            place.find_dependent(list_start);
            let (lines, kept) = self.place_lines(&place);
            self.inner_lines(&place);
            if lines.is_empty() {
                continue;
            }
            let fact = place.fact(&self.trees, lines, kept);
            self.place_facts.push(fact);
        }
    }

    /// The changed lines of the place that no fact of an edit has. A line with a name of a
    /// rename is a line of the fact of the rename. The other lines, and the count of the lines
    /// that keep their tokens.
    fn place_lines(&mut self, place: &Place<'a>) -> (Lines, [usize; 2]) {
        let mut lines: Lines = BTreeMap::new();
        let mut kept = [0usize; 2];
        let mut targets: Vec<(usize, &String, &Side, usize, usize, usize)> = [OLD, NEW]
            .into_iter()
            .map(|side| {
                (
                    side,
                    &place.places[side].file,
                    place.sides[side],
                    place.range[side].0,
                    place.range[side].1,
                    0,
                )
            })
            .collect();
        if let Some((side, file, source, first, last)) = place.header {
            targets.push((side, file, source, first, last, 1));
        }
        for (side, file, source, first, last, origin) in targets {
            let keys: Vec<(String, usize, usize)> = self.diffs[file]
                .hunks()
                .iter()
                .flat_map(|hunk| hunk.range[side].0.max(first)..hunk.range[side].1.min(last.saturating_add(1)))
                .map(|line| (file.clone(), side, line))
                .filter(|key| !self.claims.contains_key(key) && !self.seen_places.contains(key))
                .collect();
            for key in keys {
                let here: Vec<Ref> = source.tokens_at[key.2 - 1].iter().map(|index| (origin, *index)).collect();
                if !here.iter().all(|at| place.state[side].contains_key(at) || place.frame[side].contains(at)) {
                    continue;
                }
                self.seen_places.insert(key.clone());
                match here.iter().find_map(|at| place.state[side].get(at).copied().flatten()) {
                    Some(fact) if fact < self.fact_count => {
                        self.lines_of[fact].entry(key.0.clone()).or_default()[side].insert(key.2);
                        claim(&mut self.claims, &key.0, side, key.2, fact);
                    }
                    _ => {
                        lines.entry(key.0.clone()).or_default()[side].insert(key.2);
                        if origin == 0 && !place.dependent_lines[side].contains(&key.2) {
                            kept[side] += 1;
                        }
                    }
                }
            }
        }
        (lines, kept)
    }

    /// An inner doc line or an inner attribute of a file, with a change: the edit is an edit of
    /// the module item if the other side has a block. The line is a line of the fact of that
    /// edit.
    fn inner_lines(&mut self, place: &Place<'a>) {
        let Some(side) = place.file_side else { return };
        let source = place.sides[side];
        let file = &place.places[side].file;
        let (facts, fact_count) = (&self.report.facts, self.fact_count);
        let edit_fact = |category: Category| {
            (0..fact_count).find(|&fact| {
                facts[fact].category == category
                    && facts[fact]
                        .at
                        .as_ref()
                        .is_some_and(|at| at.path.is_empty() && (&at.item == place.old_path || &at.item == place.new_path))
            })
        };
        for line in self.diffs[file].hunks().iter().flat_map(|hunk| hunk.range[side].0..hunk.range[side].1) {
            let key = (file.clone(), side, line);
            let here = &source.tokens_at[line - 1];
            if here.is_empty()
                || self.claims.contains_key(&key)
                || self.seen_places.contains(&key)
                || !here.iter().all(|index| source.tokens()[*index].top)
            {
                continue;
            }
            let docs = here
                .iter()
                .all(|index| source.tokens()[*index].text.starts_with("//!") || source.tokens()[*index].text.starts_with("/*!"));
            let order = if docs {
                [Category::Docs, Category::Attribute]
            } else {
                [Category::Attribute, Category::Docs]
            };
            if let Some(fact) = order.into_iter().find_map(edit_fact) {
                self.lines_of[fact].entry(file.clone()).or_default()[side].insert(line);
                claim(&mut self.claims, file, side, line, fact);
            }
        }
    }
}
