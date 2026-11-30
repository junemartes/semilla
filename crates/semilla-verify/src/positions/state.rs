//! The start of [`super::assign`]: the trees, the lines of the edits, the moved items, and the
//! first claims of the facts (steps 1 to 5b).

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Category, StepReport};
use semilla_syntax::cover::LineToken;
use semilla_syntax::{Edit, Item, ItemKind, NodePair, Renames};

use super::{Assign, Claims, EditScopes, FileDiff, ItemIndex, NEW, OLD, Scope, Trees, Words, claim, edit_scopes, follows};
use crate::StepInput;
use crate::remaining::EditLines;

impl<'a> Trees<'a> {
    pub(super) fn new(input: &'a StepInput<'a, 'a>, renames: &'a Renames, node_pairs: &'a BTreeMap<String, Vec<NodePair>>) -> Self {
        Trees {
            input,
            renames,
            node_pairs,
            indexes: [ItemIndex::new(input.before), ItemIndex::new(input.after)],
            back: renames.items.iter().map(|(old, new)| (new, old)).collect(),
        }
    }

    /// Writes the hunks of the line diff command and the trees of the diff into the report.
    pub(super) fn report_diff(&self, report: &mut StepReport, diffs: &BTreeMap<String, FileDiff>, own: bool) {
        let input = self.input;
        // Design 55.8: the hunks of the line diff command are a part of the report. A tag place
        // selects these hunks.
        report.own_diff = own;
        if !input.step.tree_before.is_empty() && !input.step.tree_after.is_empty() {
            report.diff_trees = vec![input.step.tree_before.clone(), input.step.tree_after.clone()];
        }
        report.hunks = diffs
            .iter()
            .flat_map(|(file, diff)| {
                diff.git.iter().map(move |hunk| semilla_core::report::DiffHunk {
                    file: file.clone(),
                    old_start: hunk.old.0,
                    old_count: hunk.old.1,
                    new_start: hunk.new.0,
                    new_count: hunk.new.1,
                })
            })
            .collect();
    }

    /// The smallest item of a side that has the line, without a `use` item and a module.
    pub(super) fn innermost(&self, side: usize, file: &str, line: usize) -> Option<&'a Item> {
        let items = self.indexes[side].by_file.get(file)?;
        items
            .iter()
            .filter(|item| item.line_start <= line && line <= item.line_end && !matches!(item.kind, ItemKind::Use | ItemKind::Mod))
            .min_by_key(|item| item.line_end - item.line_start)
            .copied()
    }

    /// The item of the other side with the same identity: the path in the map of the paths.
    pub(super) fn partner(&self, side: usize, item: &Item) -> Option<&'a Item> {
        let input = self.input;
        if side == OLD {
            return input.after.items.get(self.renames.items.get(&item.path).unwrap_or(&item.path));
        }
        match self.back.get(&item.path) {
            Some(old) => input.before.items.get(*old),
            None => input
                .before
                .items
                .get(&item.path)
                .filter(|_| !self.renames.items.contains_key(&item.path)),
        }
    }

    /// The items of each move fact: the item of the fact, and each item that the map of the
    /// paths moves with it (an `impl` of a moved type). Their lines are lines of the move.
    pub(super) fn moved_items(&self, report: &StepReport) -> Vec<(usize, &'a Item, &'a Item)> {
        let (input, renames) = (self.input, self.renames);
        let mut moves: Vec<(usize, &Item, &Item)> = Vec::new();
        for (index, fact) in report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| matches!(fact.category, Category::Move | Category::Rename))
        {
            let Some(at) = fact.at.as_ref().filter(|at| at.path.is_empty()) else {
                continue;
            };
            let Some(to) = renames.items.get(&at.item) else { continue };
            for (old, new) in renames.items.iter().filter(|(old, new)| old != new && follows(old, new, &at.item, to)) {
                if let (Some(old_item), Some(new_item)) = (input.before.items.get(old), input.after.items.get(new)) {
                    moves.push((index, old_item, new_item));
                }
            }
        }
        moves
    }
}

impl Words {
    /// Adds a pair of names, if the pair has no fact yet.
    pub(super) fn add(&mut self, old: &str, new: &str, fact: usize) {
        self.0.entry((old.to_string(), new.to_string())).or_insert(fact);
    }

    /// True if two tokens pair: both comments or both not, with the same text or the names of
    /// a rename.
    pub(super) fn same(&self, a: &LineToken, b: &LineToken) -> bool {
        use semilla_syntax::cover::TokenClass;
        (a.class == TokenClass::Comment) == (b.class == TokenClass::Comment)
            && (a.text == b.text || (a.class != TokenClass::Comment && self.0.contains_key(&(a.text.clone(), b.text.clone()))))
    }

    /// The fact of a pair of tokens: no fact for an equal text, else the fact of the rename.
    pub(super) fn fact(&self, a: &LineToken, b: &LineToken) -> Option<usize> {
        if a.text == b.text {
            None
        } else {
            self.0.get(&(a.text.clone(), b.text.clone())).copied()
        }
    }
}

impl EditScopes {
    /// Step 1: the lines of each edit that has a fact.
    pub(super) fn new(trees: &Trees, edits: &[Edit], fact_of: &[Option<usize>], diffs: &BTreeMap<String, FileDiff>, fact_count: usize) -> Self {
        let mut scopes: Vec<(usize, Vec<Scope>)> = Vec::new();
        let mut scope_edit: Vec<usize> = Vec::new();
        let mut edits_of: Vec<Vec<usize>> = vec![Vec::new(); fact_count];
        for (index, edit) in edits.iter().enumerate() {
            let Some(fact) = fact_of.get(index).copied().flatten().filter(|fact| *fact < fact_count) else {
                continue;
            };
            scopes.push((fact, edit_scopes(edit, trees.input, diffs, &trees.indexes)));
            scope_edit.push(index);
            edits_of[fact].push(index);
        }
        EditScopes {
            scopes,
            scope_edit,
            edits_of,
        }
    }

    /// Step 2: a block of added or removed lines goes to the place that agrees with the tree.
    /// `good` has each line of an edit. `exact` has only the lines of the changed tokens of an
    /// edit: a changed line in `exact` gets a fact. The lines of a moved item are good lines.
    pub(super) fn slide(&self, diffs: &mut BTreeMap<String, FileDiff>, moves: &[(usize, &Item, &Item)]) {
        let mut good: BTreeMap<&str, [BTreeSet<usize>; 2]> = BTreeMap::new();
        let mut exact: BTreeMap<&str, [BTreeSet<usize>; 2]> = BTreeMap::new();
        for scope in self.scopes.iter().flat_map(|(_, list)| list) {
            good.entry(scope.file.as_str()).or_default()[scope.side].extend(scope.lines.iter().chain(&scope.wide).copied());
            exact.entry(scope.file.as_str()).or_default()[scope.side].extend(scope.lines.iter().copied());
        }
        for (_, old_item, new_item) in moves {
            for (side, item) in [(OLD, old_item), (NEW, new_item)] {
                good.entry(item.file.as_str()).or_default()[side].extend(item.line_start..=item.line_end);
            }
        }
        let none: [BTreeSet<usize>; 2] = Default::default();
        for (file, diff) in diffs {
            if diff.parsed {
                diff.slide(good.get(file.as_str()).unwrap_or(&none), exact.get(file.as_str()).unwrap_or(&none));
            }
        }
    }
}

impl<'a> Assign<'a> {
    pub(super) fn new(
        trees: Trees<'a>,
        report: &'a mut StepReport,
        edits: &'a [Edit],
        edit_lines: &'a mut EditLines,
        diffs: &'a BTreeMap<String, FileDiff>,
        scopes: EditScopes,
        moves: Vec<(usize, &'a Item, &'a Item)>,
    ) -> Self {
        let fact_count = report.facts.len();
        Assign {
            trees,
            report,
            edits,
            edit_lines,
            diffs,
            fact_count,
            scopes,
            moves,
            changed: BTreeMap::new(),
            endings: BTreeMap::new(),
            claims: Claims::new(),
            lines_of: vec![BTreeMap::new(); fact_count],
            own_lines: BTreeMap::new(),
            words: Words::default(),
            place_facts: Vec::new(),
            seen_places: BTreeSet::new(),
            open: BTreeMap::new(),
            layout: BTreeMap::new(),
            hunks_of: BTreeMap::new(),
            reordered: BTreeMap::new(),
            scope_facts: Vec::new(),
            checked: BTreeSet::new(),
            order: BTreeMap::new(),
            equal_lines: BTreeMap::new(),
        }
    }

    /// Step 3: the changed lines of each file. A pair of lines with the same text and different
    /// line endings is a pair of line-ending lines: the two lines are changed lines of the
    /// command. The count is the count of the lines of the hunks of the command.
    pub(super) fn changed_lines(&mut self) {
        for (file, diff) in self.diffs {
            let entry = self.changed.entry(file.as_str()).or_default();
            for hunk in diff.hunks() {
                for side in [OLD, NEW] {
                    entry[side].extend(hunk.range[side].0..hunk.range[side].1);
                }
            }
            for &(old, new) in &diff.pairs {
                if diff.sides[OLD].endings[old] != diff.sides[NEW].endings[new] {
                    self.endings.entry(file.as_str()).or_default().push((old, new));
                }
            }
        }
        self.report.changed_lines = self.changed.values().map(|sides| sides[OLD].len() + sides[NEW].len()).sum::<usize>()
            + self.endings.values().map(|pairs| 2 * pairs.len()).sum::<usize>();
    }

    /// Step 4: the position of an edit: the changed lines in its lines.
    pub(super) fn edit_positions(&mut self) {
        for (at, (fact, list)) in self.scopes.scopes.iter().enumerate() {
            let pick = |wide: bool| -> Vec<(&Scope, Vec<usize>)> {
                list.iter()
                    .map(|scope| {
                        let lines = if wide { &scope.wide } else { &scope.lines };
                        let hit = self
                            .changed
                            .get(scope.file.as_str())
                            .map_or_default(|sides| lines.intersection(&sides[scope.side]).copied().collect());
                        (scope, hit)
                    })
                    .collect()
            };
            let mut found = pick(false);
            if found.iter().all(|(_, lines)| lines.is_empty()) {
                found = pick(true);
            }
            for (scope, lines) in found {
                for line in lines {
                    self.lines_of[*fact].entry(scope.file.clone()).or_default()[scope.side].insert(line);
                    // [R102.2-1] The changed lines of each edit: a later split or merge of the
                    // facts moves the edit, and its lines go with it (`remaining::apply`).
                    self.own_lines
                        .entry(self.scopes.scope_edit[at])
                        .or_default()
                        .entry(scope.file.clone())
                        .or_default()[scope.side]
                        .insert(line);
                    claim(&mut self.claims, &scope.file, scope.side, line, *fact);
                }
            }
        }
        // A fact with no changed line in its edits (a statement at a new place between equal
        // lines): the own lines of the edits are equal lines of the command. They are not a part
        // of the position (design 55.2, rule 5). They stay as the place of the fact for the rule
        // of the item pair (step 9a): a changed line of the item with equal tokens joins the
        // nearest fact of the item.
        for (fact, list) in &self.scopes.scopes {
            if !self.lines_of[*fact].is_empty() {
                continue;
            }
            for scope in list {
                for line in &scope.lines {
                    claim(&mut self.claims, &scope.file, scope.side, *line, *fact);
                }
            }
        }
    }

    /// Step 4b. [R104.2-2] The lines of a pair of items (a true pair never makes the map worse):
    /// each changed line with no fact in the range of the moved item, or in a line of an owner
    /// module of the item that no other item has (a head or a brace of the old module or of the
    /// new module), is a line of the pair. Without the pair, the removal and the addition have
    /// them. A module has the fact of its source place (the lines of its file): only an item
    /// that is not a module.
    pub(super) fn move_pair_lines(&mut self) {
        let facts = &self.report.facts;
        let own = |index: usize, old_item: &Item| facts[index].at.as_ref().is_some_and(|at| at.item == old_item.path);
        let pairs: Vec<(usize, &'a Item, &'a Item)> = self
            .moves
            .iter()
            .filter(|(index, old_item, new_item)| old_item.kind != ItemKind::Mod && new_item.kind != ItemKind::Mod && own(*index, old_item))
            .copied()
            .collect();
        for (index, old_item, new_item) in pairs {
            for side in [OLD, NEW] {
                self.pair_side_lines(index, [old_item, new_item], side);
            }
        }
    }

    /// The lines of a pair of moved items on one side (step 4b).
    fn pair_side_lines(&mut self, index: usize, items: [&'a Item; 2], side: usize) {
        let [old_item, new_item] = items;
        let item = items[side];
        let tree = if side == OLD { self.trees.input.before } else { self.trees.input.after };
        let Some(sides) = self.changed.get(item.file.as_str()) else { return };
        // The modules of the old place and of the new place, in the tree of this side.
        let mut owners: Vec<&Item> = Vec::new();
        for path in [&old_item.path, &new_item.path] {
            let mut current = crate::identity::owner(path);
            while let Some(found) = tree
                .items
                .get(current)
                .filter(|found| found.kind == ItemKind::Mod && found.file == item.file)
            {
                if !owners.iter().any(|known| known.path == found.path) {
                    owners.push(found);
                }
                current = crate::identity::owner(current);
            }
        }
        let others: Vec<&Item> = tree
            .items
            .values()
            .filter(|other| other.file == item.file && other.path != item.path && !owners.iter().any(|owner| owner.path == other.path))
            .collect();
        let text: Vec<&str> = tree.rust_files.get(&item.file).map_or_default(|text| text.lines().collect());
        let blank = |line: usize| line >= 1 && text.get(line - 1).is_some_and(|text| text.trim().is_empty());
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        for line in sides[side].iter().copied() {
            if self.claims.contains_key(&(item.file.clone(), side, line)) {
                continue;
            }
            let in_item = item.line_start <= line && line <= item.line_end;
            let module_line = owners.iter().any(|owner| owner.line_start <= line && line <= owner.line_end)
                && !others.iter().any(|other| {
                    other.line_start <= line && line <= other.line_end && !(other.line_start <= item.line_start && item.line_end <= other.line_end)
                });
            if in_item || module_line {
                taken.insert(line);
            }
        }
        // A blank changed line next to a line of the pair is a line of the pair.
        let blanks: Vec<usize> = sides[side]
            .iter()
            .copied()
            .filter(|line| {
                blank(*line)
                    && !self.claims.contains_key(&(item.file.clone(), side, *line))
                    && (taken.contains(&(line + 1)) || taken.contains(&line.saturating_sub(1)))
            })
            .collect();
        for line in taken.into_iter().chain(blanks) {
            self.lines_of[index].entry(item.file.clone()).or_default()[side].insert(line);
            claim(&mut self.claims, &item.file, side, line, index);
        }
    }

    /// Step 5: a fact of a file that Semilla does not parse has each changed line of the file.
    pub(super) fn unparsed_files(&mut self) {
        for (index, fact) in self.report.facts.iter().enumerate() {
            let Some(file) = fact.file.as_ref().filter(|_| self.lines_of[index].is_empty()) else {
                continue;
            };
            let Some(sides) = self
                .changed
                .get(file.as_str())
                .filter(|_| self.diffs.get(file).is_some_and(|diff| !diff.parsed))
            else {
                continue;
            };
            for side in [OLD, NEW] {
                for line in &sides[side] {
                    self.lines_of[index].entry(file.clone()).or_default()[side].insert(*line);
                    claim(&mut self.claims, file, side, *line, index);
                }
            }
        }
    }

    /// Step 5b. A removed file (design 55.5): its inner attributes and its inner doc lines go
    /// with it, and they have no fact of their own (the syntax diff, part 5.2 of batch 7b). The
    /// facts of the removed items of the file show the removal: each such line joins the
    /// nearest of these facts.
    pub(super) fn removed_file_attributes(&mut self) {
        let input = self.trees.input;
        for (module, (file, _)) in &input.before.inner_attrs {
            if input.after.inner_attrs.contains_key(module) || input.after.parsed_files.contains(file) {
                continue;
            }
            let Some(source) = self.diffs.get(file).map(|diff| &diff.sides[OLD]).filter(|source| source.shape.is_some()) else {
                continue;
            };
            let removed: Vec<(usize, usize)> = self
                .claims
                .range((file.clone(), OLD, 0)..=(file.clone(), OLD, usize::MAX))
                .filter_map(|((_, _, line), facts)| {
                    facts
                        .iter()
                        .find(|fact| self.report.facts[**fact].category == Category::Removed)
                        .map(|fact| (*line, *fact))
                })
                .collect();
            for line in source.token_lines((0, 0), (source.lines.len() + 1, 0), &[], &|token| token.top) {
                if self.claims.contains_key(&(file.clone(), OLD, line)) {
                    continue;
                }
                if let Some((_, fact)) = removed.iter().map(|(other, fact)| (other.abs_diff(line), *fact)).min() {
                    self.lines_of[fact].entry(file.clone()).or_default()[OLD].insert(line);
                    claim(&mut self.claims, file, OLD, line, fact);
                }
            }
        }
    }

    /// Step 6: the names of each rename: (old word, new word) to the fact.
    pub(super) fn rename_words(&mut self) {
        let (facts, renames) = (&self.report.facts, self.trees.renames);
        for (index, fact) in facts.iter().enumerate() {
            if !matches!(fact.category, Category::Rename | Category::Move) {
                continue;
            }
            let Some(at) = &fact.at else { continue };
            let Some(new) = renames.items.get(&at.item).filter(|_| at.path.is_empty()) else {
                continue;
            };
            let (old_parts, new_parts): (Vec<&str>, Vec<&str>) = (at.item.split("::").collect(), new.split("::").collect());
            if let (Some(old_name), Some(new_name)) = (old_parts.last(), new_parts.last())
                && old_name != new_name
            {
                self.words.add(old_name, new_name, index);
            }
            if old_parts.len() == new_parts.len() {
                for (old_part, new_part) in old_parts.iter().zip(&new_parts).filter(|(old_part, new_part)| old_part != new_part) {
                    self.words.add(old_part, new_part, index);
                }
            }
        }
        let rename_fact = |scope: Option<&String>| -> Option<usize> {
            facts.iter().position(|fact| {
                fact.category == Category::Rename
                    && fact.at.as_ref().is_some_and(|at| {
                        scope.is_none_or(|scope| {
                            &at.item == scope || renames.items.get(scope) == Some(&at.item) || renames.items.get(&at.item) == Some(scope)
                        })
                    })
            })
        };
        for (scope, old, new) in &renames.idents {
            if let Some(fact) = rename_fact(scope.as_ref()) {
                self.words.add(old, new, fact);
            }
        }
        for (old, new) in &renames.fields {
            if let Some(fact) = rename_fact(None) {
                self.words.add(old, new, fact);
            }
        }
    }
}
