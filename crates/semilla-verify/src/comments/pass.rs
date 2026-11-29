//! The pass of the related comments: the places of each fact, the comments of their paths, the
//! pairs of the comment parts of the two trees, and the state of each comment.

use std::collections::BTreeMap;

use semilla_core::report::{CommentState, Fact, Position, RelatedComment};
use semilla_core::{Anchor, Category};
use semilla_syntax::Resolved;
use semilla_syntax::comments::{Attach, FileComments, UnitKind};

use super::{Found, Group, NEW, OLD, Owner, PairedRanges, Pairs, SidePaths, Tree, UnitKey, place};
use crate::{StepInput, StepOutcome};

/// The pass. It runs after the positions and the facts of the agent.
pub(crate) fn apply(input: &StepInput, outcome: &mut StepOutcome) {
    if !outcome.report.facts.iter().any(|fact| fact.category.changes_item()) {
        return;
    }
    let comments: Vec<Vec<RelatedComment>> = {
        let mut pass = Pass::new(input, outcome);
        outcome
            .report
            .facts
            .iter()
            .enumerate()
            .map(|(index, fact)| pass.comments_of(index, fact))
            .collect()
    };
    for (fact, comments) in outcome.report.facts.iter_mut().zip(comments) {
        fact.comments = comments;
    }
}

/// True if a fact has a line of the position.
fn has_line(fact: &Fact, position: &Position) -> bool {
    fact.positions
        .iter()
        .any(|known| known.file == position.file && known.old == position.old && known.start <= position.end && position.start <= known.end)
}

/// The state of the pass over the facts of a step.
struct Pass<'i, 'o> {
    trees: [Tree<'i>; 2],
    outcome: &'o StepOutcome,
    /// The old path of each new item path, and the new path of each old item path: from the
    /// edits with two sides, then from the renames of the step.
    pairs: [BTreeMap<&'o str, &'o str>; 2],
    /// The pairs of the equal parts of the comments of an old owner and a new owner (design
    /// 58.4), by the files and the offsets of the two owners.
    paired: PairedRanges,
}

/// The comments of one fact, and the added comments that an old comment can change.
#[derive(Default)]
struct Comments {
    out: Vec<RelatedComment>,
    /// The index in `out`, the place kind, and true for a node with a name.
    open: Vec<(usize, Attach, bool)>,
}

impl Comments {
    /// An old comment and a new comment at the same kind of place with one fact: the step
    /// changed the comment. Gives back `facts` if no new comment is such a pair.
    fn join_changed(&mut self, found: &Found, group: &Group, facts: Vec<String>) -> Option<Vec<String>> {
        let changed = self.open.iter().position(|(entry, attach, named)| {
            group.units[NEW].is_empty()
                && *attach == found.attach
                && *named == found.name.is_some()
                && self.out[*entry].facts.iter().any(|fact| facts.contains(fact))
        });
        let Some(at) = changed else { return Some(facts) };
        let (entry, _, _) = self.open.remove(at);
        self.out[entry].state = CommentState::Changed;
        for fact in facts {
            if !self.out[entry].facts.contains(&fact) {
                self.out[entry].facts.push(fact);
            }
        }
        None
    }
}

impl<'i, 'o> Pass<'i, 'o> {
    fn new(input: &StepInput<'_, 'i>, outcome: &'o StepOutcome) -> Self {
        let trees = [Tree::new(input.before), Tree::new(input.after)];
        let renames = &outcome.renames;
        let mut pairs: [BTreeMap<&str, &str>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for (old, new) in &renames.items {
            pairs[OLD].insert(old.as_str(), new.as_str());
            pairs[NEW].insert(new.as_str(), old.as_str());
        }
        for edit in &outcome.edits {
            if let (Some(before), Some(after)) = (&edit.before, &edit.after) {
                pairs[OLD].entry(before.item.as_str()).or_insert(after.item.as_str());
                pairs[NEW].entry(after.item.as_str()).or_insert(before.item.as_str());
            }
        }
        Self {
            trees,
            outcome,
            pairs,
            paired: BTreeMap::new(),
        }
    }

    /// The item of the other tree for an item of the tree `side`.
    fn partner(&self, side: usize, item: &str) -> String {
        self.pairs[side].get(item).map_or(item, |other| *other).to_string()
    }

    /// The related comments of one fact.
    fn comments_of(&mut self, index: usize, fact: &'o Fact) -> Vec<RelatedComment> {
        if !fact.category.changes_item() {
            return Vec::new();
        }
        let places = self.places_of(index, fact);
        let sides = self.side_paths(&places);
        let pairs = self.pair_parts(&sides);
        let mut comments = Comments::default();
        self.new_comments(&sides, &pairs, &mut comments);
        self.old_comments(&sides, &pairs, &mut comments);
        comments.out
    }

    /// The places of the fact (design 58.2): the place of the fact, and each edit of the
    /// fact in the item of that place. An edit in a different item is a site of the fact.
    /// A `rename` fact has only its place: the item that declares the name.
    fn places_of(&self, index: usize, fact: &'o Fact) -> [Vec<(Anchor, bool)>; 2] {
        let mut places: [Vec<(Anchor, bool)>; 2] = [Vec::new(), Vec::new()];
        // A fact that is the fold of equal facts has the place of each of them.
        let mut ats: Vec<&Anchor> = fact.at.iter().collect();
        for group in fact.sites.iter().filter(|group| fact.folds(group) || fact.names_sites(group)) {
            for site in &group.sites {
                if !ats.contains(&site) {
                    ats.push(site);
                }
            }
        }
        let own: Option<Vec<String>> = (!ats.is_empty()).then(|| {
            ats.iter()
                .flat_map(|at| [at.item.clone(), self.partner(OLD, &at.item), self.partner(NEW, &at.item)])
                .collect()
        });
        // Design 58.2: an item that is in one tree only (a new item, a removed item) gives no
        // comment. Its fact is the full item. A fact with a removed item and a new item is
        // the fact of a changed item (a changed `use` line): the item is in the two trees.
        let mut one_tree: Vec<&str> = Vec::new();
        let edits = || {
            self.outcome
                .edits
                .iter()
                .zip(&self.outcome.fact_of)
                .filter(|(_, owner)| **owner == Some(index))
                .map(|(edit, _)| edit)
        };
        let full_item = |side: usize| {
            edits().any(|edit| {
                [&edit.before, &edit.after][side].as_ref().is_some_and(|anchor| anchor.path.is_empty())
                    && [&edit.before, &edit.after][1 - side].is_none()
            })
        };
        let pair = full_item(OLD) && full_item(NEW);
        if fact.category != Category::Rename {
            for edit in edits() {
                if let (Some(anchor), None) | (None, Some(anchor)) = (&edit.before, &edit.after)
                    && anchor.path.is_empty()
                    && !pair
                {
                    one_tree.push(anchor.item.as_str());
                    continue;
                }
                for (side, anchor) in [&edit.before, &edit.after].into_iter().enumerate() {
                    let Some(anchor) = anchor else { continue };
                    if own.as_ref().is_none_or(|own| own.contains(&anchor.item)) {
                        places[side].push((anchor.clone(), side == OLD && edit.after.is_none()));
                    }
                }
            }
        }
        self.add_at_places(&ats, &one_tree, &mut places);
        places
    }

    /// Adds the places of the anchors `ats` of the fact on each side that has no place of the
    /// item yet.
    fn add_at_places(&self, ats: &[&Anchor], one_tree: &[&str], places: &mut [Vec<(Anchor, bool)>; 2]) {
        for at in ats {
            if at.path.is_empty() && one_tree.contains(&at.item.as_str()) {
                continue;
            }
            for side in [OLD, NEW] {
                let workspace = self.trees[side].workspace;
                let mut anchor = (*at).clone();
                if !workspace.items.contains_key(&anchor.item) {
                    anchor.item = self.partner(1 - side, &at.item);
                }
                if places[side].iter().any(|(known, _)| known.item == anchor.item) {
                    continue;
                }
                // The edits of the fact have a node only in the other tree (an added or a
                // removed node): the path of the place is a path of that tree. In this tree
                // the place is the item.
                let other = self.partner(side, &anchor.item);
                if places[1 - side].iter().any(|(known, _)| known.item == other || known.item == anchor.item) {
                    anchor.path.clear();
                }
                places[side].push((anchor, false));
            }
        }
    }

    /// The comments of the paths of the places on each side.
    fn side_paths(&mut self, places: &[Vec<(Anchor, bool)>; 2]) -> [SidePaths; 2] {
        let mut sides = [SidePaths::default(), SidePaths::default()];
        for side in [OLD, NEW] {
            for (anchor, removed) in &places[side] {
                let workspace = self.trees[side].workspace;
                let tree = &mut self.trees[side];
                match semilla_syntax::resolve(workspace, anchor) {
                    Some(Resolved::Item(item)) => sides[side].add(tree, item, None, *removed),
                    Some(Resolved::Node(item, node)) => sides[side].add(tree, item, Some(node), *removed),
                    None => match workspace.items.get(&anchor.item) {
                        Some(item) => sides[side].add(tree, item, None, *removed),
                        None => sides[side].add_module(tree, &anchor.item, *removed),
                    },
                }
            }
        }
        // The owner of the other side for a fact with one side: the item with the paired path.
        for side in [OLD, NEW] {
            if sides[side].owners.is_empty() {
                let items: Vec<String> = places[1 - side].iter().map(|(anchor, _)| self.partner(1 - side, &anchor.item)).collect();
                for item in items {
                    let workspace = self.trees[side].workspace;
                    if let Some(item) = workspace.items.get(&item) {
                        let mut other = SidePaths::default();
                        other.add(&mut self.trees[side], item, None, false);
                        sides[side].owners.extend(other.owners);
                    }
                }
            }
        }
        sides
    }

    /// Design 58.4: the pairs of the parts of the comments of the old owners and the new
    /// owners of the fact.
    fn pair_parts(&mut self, sides: &[SidePaths; 2]) -> Pairs {
        let mut pairs_of = Pairs::default();
        let alone = sides[OLD].owners.iter().filter(|owner| owner.offset.is_some()).count() == 1
            && sides[NEW].owners.iter().filter(|owner| owner.offset.is_some()).count() == 1;
        for old in &sides[OLD].owners {
            for new in &sides[NEW].owners {
                // The two owners are the old form and the new form of one item.
                let same = match (&old.name, &new.name) {
                    (Some(old), Some(new)) => self.partner(OLD, old) == *new || self.partner(NEW, new) == *old,
                    _ => false,
                };
                if old.offset.is_some() != new.offset.is_some() || !(same || (alone && old.offset.is_some())) {
                    continue;
                }
                let key = (old.file.clone(), old.offset, new.file.clone(), new.offset);
                if !self.pair_owners(old, new, &key) {
                    continue;
                }
                for ((old_unit, old_part), (new_unit, new_part)) in &self.paired[&key] {
                    let (a, b) = ((old.file.clone(), *old_unit, *old_part), (new.file.clone(), *new_unit, *new_part));
                    if !pairs_of.to[OLD].contains_key(&a) && !pairs_of.to[NEW].contains_key(&b) {
                        pairs_of.to[OLD].insert(a.clone(), b.clone());
                        pairs_of.to[NEW].insert(b, a);
                    }
                }
            }
        }
        pairs_of
    }

    /// Finds the pairs of the equal parts of the comments of two owners, once for each key.
    /// False if a file of the two owners has no comments.
    fn pair_owners(&mut self, old: &Owner, new: &Owner, key: &(String, Option<usize>, String, Option<usize>)) -> bool {
        if self.paired.contains_key(key) {
            return true;
        }
        let (Some(old_file), Some(new_file)) = (
            self.trees[OLD].files.get(&old.file).and_then(Option::as_ref),
            self.trees[NEW].files.get(&new.file).and_then(Option::as_ref),
        ) else {
            return false;
        };
        let parts = |file: &FileComments, units: &[usize]| -> Vec<(usize, usize)> {
            units
                .iter()
                .flat_map(|unit| (0..file.units[*unit].parts.len()).map(|part| (*unit, part)))
                .collect()
        };
        let (old_parts, new_parts) = (parts(old_file, &old.units), parts(new_file, &new.units));
        let part =
            |file: &FileComments, (unit, part): (usize, usize)| (file.units[unit].kind == UnitKind::Docs, file.units[unit].parts[part].text.clone());
        let found = crate::positions::matches(old_parts.len(), new_parts.len(), &|a, b| {
            part(old_file, old_parts[a]) == part(new_file, new_parts[b])
        });
        self.paired
            .insert(key.clone(), found.into_iter().map(|(a, b)| (old_parts[a], new_parts[b])).collect());
        true
    }

    /// The text and the position of a comment unit.
    fn unit_of(&self, side: usize, key: &UnitKey) -> Option<(String, Position)> {
        let unit = self.trees[side].files.get(&key.0).and_then(Option::as_ref)?.units.get(key.1)?;
        Some((
            unit.text.clone(),
            Position {
                file: key.0.clone(),
                old: side == OLD,
                start: unit.lines.0,
                end: unit.lines.1,
            },
        ))
    }

    /// The count of the parts of a comment unit.
    fn part_count(&self, side: usize, key: &UnitKey) -> usize {
        self.trees[side]
            .files
            .get(&key.0)
            .and_then(Option::as_ref)
            .and_then(|file| file.units.get(key.1))
            .map_or(0, |unit| unit.parts.len())
    }

    /// The group of a comment.
    fn group(&self, pairs: &Pairs, side: usize, key: &UnitKey) -> Group {
        pairs.group(side, key, &|side, key| self.part_count(side, key))
    }

    /// The facts of a group of comments: the facts with a line of one of them.
    fn facts_of(&self, group: &Group) -> Vec<String> {
        let mut ids: Vec<&Fact> = Vec::new();
        for side in [NEW, OLD] {
            for key in &group.units[side] {
                if let Some((_, position)) = self.unit_of(side, key) {
                    ids.extend(self.outcome.report.facts.iter().filter(|fact| has_line(fact, &position)));
                }
            }
        }
        // A `docs` fact is the fact of a comment: with one, the result has only such facts.
        if ids.iter().any(|fact| fact.category == Category::Docs) {
            ids.retain(|fact| fact.category == Category::Docs);
        }
        let mut out: Vec<String> = Vec::new();
        for fact in ids {
            if !out.contains(&fact.id) {
                out.push(fact.id.clone());
            }
        }
        out
    }

    /// Design 58.4, item 5: true if a `docs` fact of the step has a line of the position.
    /// The comment then has an edit of its place, and it never gets the mark "no edit".
    fn in_docs_fact(&self, position: &Position) -> bool {
        self.outcome
            .report
            .facts
            .iter()
            .any(|fact| fact.category == Category::Docs && has_line(fact, position))
    }

    /// A comment whose parts all have a pair: `moved` in a `docs` fact, else `no edit`.
    fn paired_comment(&self, place: String, text: String, position: Position, group: &Group) -> RelatedComment {
        if self.in_docs_fact(&position) {
            RelatedComment {
                place,
                state: CommentState::Moved,
                text,
                position,
                facts: self.facts_of(group),
            }
        } else {
            RelatedComment {
                place,
                state: CommentState::NoEdit,
                text,
                position,
                facts: Vec::new(),
            }
        }
    }

    /// The new side: each comment is a comment with no edit, or it has a fact.
    fn new_comments(&self, sides: &[SidePaths; 2], pairs: &Pairs, comments: &mut Comments) {
        for found in &sides[NEW].found {
            let key = (found.file.clone(), found.unit);
            let Some((text, position)) = self.unit_of(NEW, &key) else { continue };
            let place = place(found, position.start, false, false);
            let group = self.group(pairs, NEW, &key);
            if group.full {
                comments.out.push(self.paired_comment(place, text, position, &group));
                continue;
            }
            let facts = self.facts_of(&group);
            let state = match (facts.is_empty(), group.units[OLD].is_empty()) {
                (true, _) => CommentState::NoPair,
                (false, true) => CommentState::Added,
                (false, false) => CommentState::Changed,
            };
            if state == CommentState::Added {
                comments.open.push((comments.out.len(), found.attach, found.name.is_some()));
            }
            comments.out.push(RelatedComment {
                place,
                state,
                text,
                position,
                facts,
            });
        }
    }

    /// The old side: a comment that is not at a node of the fact in the new tree. The step
    /// removed its node (design 58.5), or the step removed or changed the comment.
    fn old_comments(&self, sides: &[SidePaths; 2], pairs: &Pairs, comments: &mut Comments) {
        for found in &sides[OLD].found {
            let key = (found.file.clone(), found.unit);
            let Some((text, position)) = self.unit_of(OLD, &key) else { continue };
            let group = self.group(pairs, OLD, &key);
            if group.units[NEW]
                .iter()
                .any(|new| sides[NEW].found.iter().any(|found| found.file == new.0 && found.unit == new.1))
            {
                continue;
            }
            if group.full {
                let Some(new_position) = self.new_lines(pairs, &key) else { continue };
                comments
                    .out
                    .push(self.paired_comment(place(found, position.start, true, true), text, new_position, &group));
                continue;
            }
            let facts = self.facts_of(&group);
            let Some(facts) = comments.join_changed(found, &group, facts) else {
                continue;
            };
            let state = match (facts.is_empty(), group.units[NEW].is_empty()) {
                (true, _) => CommentState::NoPair,
                (false, true) => CommentState::Removed,
                (false, false) => CommentState::Changed,
            };
            comments.out.push(RelatedComment {
                place: place(found, position.start, true, false),
                state,
                text,
                position,
                facts,
            });
        }
    }

    /// The lines of an old comment in the new tree: the lines of the pairs of its parts.
    fn new_lines(&self, pairs: &Pairs, key: &UnitKey) -> Option<Position> {
        let lines: Vec<(&String, (usize, usize))> = (0..self.part_count(OLD, key))
            .filter_map(|part| pairs.to[OLD].get(&(key.0.clone(), key.1, part)))
            .filter_map(|(file, unit, part)| {
                Some((
                    file,
                    self.trees[NEW]
                        .files
                        .get(file)
                        .and_then(Option::as_ref)?
                        .units
                        .get(*unit)?
                        .parts
                        .get(*part)?
                        .lines,
                ))
            })
            .collect();
        let (Some((file, first)), Some((_, last))) = (lines.first(), lines.last()) else {
            return None;
        };
        Some(Position {
            file: (*file).clone(),
            old: false,
            start: first.0,
            end: last.1,
        })
    }
}
