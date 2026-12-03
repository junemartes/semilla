//! [R118-2] The compare of the expanded code of the two versions of a step (design 118).
//!
//! The driver records the expanded code of each macro call (design 117). This module reads the
//! records of the two versions, pairs the calls by the pairs of pass A, compares the expanded
//! code of each pair with the tree diff of pass A, and gives each difference its three data
//! (the origins, the chain, the equality of each definition) and its class. It is data only: no
//! result of a step reads it.
//!
//! The pair of two calls: a call of the source is inside a node of pass A. The innermost node
//! pair of the tree compare that holds the call (else the pair of its item by path, after the
//! renames of the step) is the key of the call. Two calls with one key, one kind, and one macro
//! name pair in the order of the source, when the two sides have the same count of such calls.
//! Else the calls of the key pair by the diff of their source nodes (R119-3): the longest common
//! list of calls with equal tokens (after the renames), then in order in each gap with the same
//! count on the two sides. Each other call has no partner: its code is one difference (added or
//! removed).

mod class;
mod compare;
pub(crate) mod output;
mod ranges;
#[cfg(test)]
mod tests;
mod view;

use std::collections::BTreeMap;

use semilla_core::macros::{MacroRecord, Region};
use semilla_syntax::Workspace;
use semilla_syntax::tree::Pos;

pub(crate) use class::Source;
pub use class::{Class, Difference, Origin};
pub(crate) use compare::{Crates, Made, Names, Virtuals};

use crate::expand::ExpansionUnit;

/// The name of the phase of the compare in the timing of a run.
pub(crate) const PHASE: &str = "the compare of the expanded code";

/// [R127-1] The name of the counts of the places of the source files in the timing of a run: the
/// line indexes and the item ranges that the compare of the expanded code computes.
pub(crate) const PLACES: &str = "the places of the source files";

/// The two versions of a step: the units of each version, its source tree, and the renames of
/// the step (the item paths of pass A).
pub struct Versions<'a> {
    pub units: [&'a [ExpansionUnit]; 2],
    pub trees: [&'a Workspace; 2],
    pub renames: &'a semilla_syntax::Renames,
}

/// [R127-7] The counts of the compares of the expanded code in the timing of a run: from the
/// store, and computed.
pub const STORED: &str = "the stored compares of the expanded code";

/// [R127-7] The name of the phase of the key of a stored compare in the timing of a run.
const KEY_PHASE: &str = "the key of a stored compare of the expanded code";

impl Versions<'_> {
    /// [R127-7] The inputs of the compare, each one a list of bytes: for each pair of units of
    /// the two versions ([`Versions::unit_pairs`], in its order) the bytes of the two files of the
    /// macro record of each unit (the index and the code; none: no bytes), then the stored form
    /// of each source tree, and the renames of the step. The compare reads no other data: the
    /// names of the units only pair them (a step with no build has no name of a configuration),
    /// the diff of pass A reads the doc test record of a tree only for a field of an edit that
    /// the compare does not read, and the program is a part of each key of the store.
    fn inputs(&self) -> Vec<Vec<u8>> {
        let file = |path: Option<std::path::PathBuf>| path.and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
        let record = |unit: Option<&ExpansionUnit>| {
            let index = unit.and_then(|unit| unit.macros.clone());
            let code = index.as_ref().map(|index| index.with_extension("nodes"));
            [file(index), file(code)]
        };
        self.unit_pairs()
            .into_values()
            .flat_map(|[old, new]| record(old).into_iter().chain(record(new)))
            .chain(self.trees.map(semilla_syntax::stored::encode))
            .chain([serde_json::to_vec(self.renames).unwrap_or_default()])
            .collect()
    }

    /// The units of the two versions by their key across the versions: the first unit of each
    /// key on each side.
    fn unit_pairs(&self) -> BTreeMap<(String, String), [Option<&ExpansionUnit>; 2]> {
        let mut units: BTreeMap<(String, String), [Option<&ExpansionUnit>; 2]> = BTreeMap::new();
        self.units.iter().enumerate().for_each(|(side, list)| {
            list.iter().for_each(|unit| {
                units.entry(unit_key(unit)).or_default()[side].get_or_insert(unit);
            });
        });
        units
    }
}

/// One macro call of the source with its code: the outermost regions of one expansion whose
/// call is in the source.
#[derive(Clone, Debug)]
struct Call {
    /// The expansion of the call in the source.
    top: usize,
    /// The indexes of the regions in the index of the record.
    regions: Vec<usize>,
    /// The file and the byte range of the call, for a call in a file of the tree.
    place: Option<(String, usize, usize)>,
}

/// The key of a call: the item of pass A, the index of the innermost node pair, the kind of the
/// expansion, and the macro name.
type Key = (String, Option<usize>, String, String);

/// The record of one unit of one version, with its calls.
struct Side<'a> {
    record: MacroRecord,
    tree: &'a Workspace,
    calls: Vec<Call>,
    /// [R127-1] The place index of each source file of the tree.
    files: BTreeMap<&'a str, FileIndex<'a>>,
}

/// [R127-1] The places of one source file, computed one time for each side: the start of each
/// line, and the byte range of each item of the file in the order of the item tree. The key of
/// each call and the range of each edit of the compare read them, so they do not scan the text
/// or the item tree. The count of the line indexes is in the timing lines.
struct FileIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
    items: Vec<(usize, usize, &'a semilla_syntax::Item)>,
}

impl<'a> FileIndex<'a> {
    /// The index of each source file of the tree.
    fn of_tree(tree: &'a Workspace) -> BTreeMap<&'a str, FileIndex<'a>> {
        let mut index: BTreeMap<&'a str, FileIndex<'a>> = tree.rust_files.iter().map(|(file, text)| (file.as_str(), FileIndex::new(text))).collect();
        tree.items
            .values()
            .for_each(|item| index.get_mut(item.file.as_str()).into_iter().for_each(|found| found.add(item)));
        index
    }

    fn new(text: &'a str) -> FileIndex<'a> {
        semilla_core::timing::count(PLACES, "line indexes", 1);
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        FileIndex {
            text,
            starts,
            items: Vec::new(),
        }
    }

    fn add(&mut self, item: &'a semilla_syntax::Item) {
        let range = self.range(item);
        self.items.push((range.0, range.1, item));
    }

    /// [R127-1] The byte range of an item of the file. The count of these ranges is in the
    /// timing lines.
    fn range(&self, item: &semilla_syntax::Item) -> (usize, usize) {
        semilla_core::timing::count(PLACES, "item ranges", 1);
        (self.offset((item.line_start, item.col_start)), self.offset((item.line_end, item.col_end)))
    }

    /// [`Lines::edit`] with the line starts of each file of the tree.
    fn edit(index: &BTreeMap<&str, FileIndex<'_>>, tree: &Workspace, edit: &semilla_syntax::Edit, side: usize) -> Option<(String, (usize, usize))> {
        Lines::edit_by(tree, edit, side, |item| Some(index.get(item.file.as_str())?.range(item)))
    }

    /// The line (from 1) and the column (in characters, from 0) of a byte offset.
    fn pos(&self, offset: usize) -> Pos {
        let end = if self.text.get(..offset).is_some() { offset } else { self.text.len() };
        let line = self.starts.partition_point(|start| *start <= end);
        let line_start = self.starts[line - 1];
        (line, self.text[line_start..end].chars().count())
    }

    /// The byte offset of a line (from 1) and a column (in characters, from 0).
    fn offset(&self, (line, column): Pos) -> usize {
        let start = self.starts.get(line.saturating_sub(1)).copied().unwrap_or(self.text.len());
        let rest = self.text.get(start..).unwrap_or_default();
        start + rest.char_indices().nth(column).map_or(rest.len(), |(at, _)| at)
    }

    /// The innermost item that holds a byte range: the first of the smallest in the order of
    /// the item tree.
    fn item(&self, start: usize, end: usize) -> Option<&'a semilla_syntax::Item> {
        self.items
            .iter()
            .filter(|(from, to, _)| *from <= start && end <= *to)
            .min_by_key(|(from, to, _)| to - from)
            .map(|(_, _, item)| *item)
    }
}

/// The pairs of calls of two units: the index of the call on each side.
type CallPairs = Vec<[Option<usize>; 2]>;

/// The result of the compare of one macro call: its place and its differences.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CallResult {
    /// The macro name of the call.
    pub name: String,
    /// The kind of the expansion of the call (`bang`, `attr`, `derive`, `pass`, …).
    pub kind: String,
    /// The place of the call in each version (`FILE:LINE`).
    pub places: [Option<String>; 2],
    pub differences: Vec<Difference>,
    /// The file and the byte range of the call in each version: one call of the source has
    /// one range in each unit that builds it.
    pub(crate) ranges: [Option<(String, usize, usize)>; 2],
}

/// The source places of a tree: the byte offset and the line and column of a place.
pub(crate) struct Lines;

impl Lines {
    /// The line (from 1) and the column (in characters, from 0) of a byte offset.
    pub(crate) fn pos(text: &str, offset: usize) -> Pos {
        FileIndex::new(text).pos(offset)
    }

    /// The byte range of an item in its file.
    pub(crate) fn item(tree: &Workspace, item: &semilla_syntax::Item) -> Option<(usize, usize)> {
        Some(FileIndex::new(tree.rust_files.get(&item.file)?).range(item))
    }

    /// The file and the byte range of the node of an edit on one side: the node of its anchor,
    /// or its item for an anchor with no path.
    pub(crate) fn edit(tree: &Workspace, edit: &semilla_syntax::Edit, side: usize) -> Option<(String, (usize, usize))> {
        Self::edit_by(tree, edit, side, |item| Self::item(tree, item))
    }

    /// [`Lines::edit`] with the byte range of an item from `item_range`.
    fn edit_by(
        tree: &Workspace,
        edit: &semilla_syntax::Edit,
        side: usize,
        item_range: impl Fn(&semilla_syntax::Item) -> Option<(usize, usize)>,
    ) -> Option<(String, (usize, usize))> {
        let anchor = if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }?;
        let item = tree.items.get(&anchor.item)?;
        let range = if anchor.path.is_empty() {
            item_range(item)?
        } else {
            semilla_syntax::resolve_node(tree, anchor)?.span
        };
        Some((item.file.clone(), range))
    }
}

impl<'a> Side<'a> {
    fn new(record: MacroRecord, tree: &'a Workspace) -> Side<'a> {
        let mut by_top: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        record
            .index
            .r
            .iter()
            .enumerate()
            .filter(|(_, region)| region.o.is_none())
            .for_each(|(index, region)| by_top.entry(Self::top(&record, region)).or_default().push(index));
        let calls = by_top
            .into_iter()
            .map(|(top, regions)| Call {
                top,
                regions,
                place: record
                    .expansion(top)
                    .and_then(|expansion| expansion.c)
                    .and_then(|place| Some((record.file(place)?.to_string(), place.1, place.2)))
                    .filter(|(file, ..)| tree.rust_files.contains_key(file)),
            })
            .collect();
        let files = FileIndex::of_tree(tree);
        Side { record, tree, calls, files }
    }

    /// The expansion of the call in the source of a region.
    fn top(record: &MacroRecord, region: &Region) -> usize {
        record.chain(region.x).first().copied().unwrap_or(region.x)
    }

    /// The innermost item of the tree that holds a byte range of a file.
    fn item(&self, file: &str, start: usize, end: usize) -> Option<&'a semilla_syntax::Item> {
        self.files.get(file)?.item(start, end)
    }

    /// [R119-2] The key of a call on the side `side`: the item of pass A that holds the call
    /// (by its path in the new version) and the innermost node pair of its body that holds it.
    fn key(&self, call: &Call, side: usize, step: &StepDiff<'_>) -> Key {
        let expansion = self.record.expansion(call.top);
        let (kind, name) = expansion.map_or_default(|found| (found.k.clone(), found.n.clone()));
        let Some((file, start, end)) = &call.place else {
            return (String::new(), None, kind, name);
        };
        let Some(item) = self.item(file, *start, *end) else {
            return (String::new(), None, kind, name);
        };
        let index = &self.files[file.as_str()];
        let (from, to) = (index.pos(*start), index.pos(*end));
        let old_path = if side == 0 { item.path.as_str() } else { step.old_path(&item.path) };
        let pair = step.maps.pairs.get(old_path).and_then(|pairs| {
            pairs
                .iter()
                .enumerate()
                .filter(|(_, pair)| pair.ranges[side].0 <= from && to <= pair.ranges[side].1)
                .min_by_key(|(_, pair)| (pair.ranges[side].1.0 - pair.ranges[side].0.0, pair.ranges[side].1.1))
                .map(|(index, _)| index)
        });
        let path = if side == 0 { step.new_path(&item.path) } else { item.path.clone() };
        (path, pair, kind, name)
    }

    /// The source text of a call, with the renames of the step on the old side.
    fn source(&self, call: &Call, side: usize, step: &StepDiff<'_>) -> Option<String> {
        let (file, start, end) = call.place.as_ref()?;
        let text = self.tree.rust_files.get(file)?.get(*start..*end)?;
        let item = self.item(file, *start, *end);
        Some(match item {
            Some(item) if side == 0 => step.renames.apply(&item.path, text),
            _ => text.to_string(),
        })
    }

    /// The source place of a call in plain words: `FILE:LINE`.
    fn place_text(&self, call: &Call) -> Option<String> {
        let (file, start, _) = call.place.as_ref()?;
        Some(format!("{file}:{}", Lines::pos(&self.tree.rust_files[file], *start).0))
    }

    /// The digests of the regions of a call.
    fn digests(&self, call: &Call) -> Vec<&str> {
        call.regions.iter().map(|index| self.record.index.r[*index].h.as_str()).collect()
    }
}

/// The diff of pass A of a step: its node pairs and its renames.
struct StepDiff<'a> {
    maps: semilla_syntax::BodyMaps,
    renames: &'a semilla_syntax::Renames,
}

impl StepDiff<'_> {
    /// The path of an old item in the new version.
    fn new_path(&self, old: &str) -> String {
        self.renames.items.get(old).cloned().unwrap_or_else(|| old.to_string())
    }

    /// The path of a new item in the old version: the renamed item, else the same path.
    fn old_path<'p>(&'p self, new: &'p str) -> &'p str {
        self.renames
            .items
            .iter()
            .find(|(_, to)| to.as_str() == new)
            .map_or(new, |(from, _)| from.as_str())
    }

    /// [R118-2] [R119-2] [R119-3] The pairs of the calls of two sides.
    fn pair_calls(&self, sides: &[Side<'_>; 2]) -> CallPairs {
        let mut groups: BTreeMap<Key, [Vec<usize>; 2]> = BTreeMap::new();
        sides.iter().enumerate().for_each(|(side, found)| {
            found
                .calls
                .iter()
                .enumerate()
                .for_each(|(index, call)| groups.entry(found.key(call, side, self)).or_default()[side].push(index));
        });
        groups.into_values().flat_map(|group| self.pair_group(sides, group)).collect()
    }

    /// The pairs of the calls of one key: in order with equal counts, else by the diff of their
    /// source nodes.
    fn pair_group(&self, sides: &[Side<'_>; 2], [old, new]: [Vec<usize>; 2]) -> CallPairs {
        if old.len() == new.len() {
            return old.into_iter().zip(new).map(|(one, other)| [Some(one), Some(other)]).collect();
        }
        let texts = [0, 1].map(|side| {
            let list = if side == 0 { &old } else { &new };
            list.iter()
                .map(|index| sides[side].source(&sides[side].calls[*index], side, self))
                .collect::<Vec<_>>()
        });
        let common = semilla_syntax::diff::lcs(&texts[0], &texts[1], |one, other| {
            one.as_ref()
                .zip(other.as_ref())
                .is_some_and(|(one, other)| semilla_syntax::marked::same_tokens(one, other))
        });
        let mut pairs: CallPairs = Vec::new();
        let ends = common.iter().copied().chain([(old.len(), new.len())]);
        ends.fold((0, 0), |(i, j), (end_old, end_new)| {
            pairs.extend(Self::gap(&old[i..end_old], &new[j..end_new]));
            if end_old < old.len() {
                pairs.push([Some(old[end_old]), Some(new[end_new])]);
            }
            (end_old + 1, end_new + 1)
        });
        pairs
    }

    /// The calls between two pairs of the diff: in order with the same count on the two sides,
    /// else each one with no partner.
    fn gap(old: &[usize], new: &[usize]) -> CallPairs {
        if old.len() == new.len() {
            return old.iter().zip(new).map(|(one, other)| [Some(*one), Some(*other)]).collect();
        }
        old.iter()
            .map(|one| [Some(*one), None])
            .chain(new.iter().map(|other| [None, Some(*other)]))
            .collect()
    }
}

/// The key of a unit across the two versions: the crate, the kind, and the configuration
/// (the hash of the target name depends on the folder of the tree).
fn unit_key(unit: &ExpansionUnit) -> (String, String) {
    let stem = unit.target.rsplit_once('.').map_or(unit.target.as_str(), |(stem, _)| stem);
    (unit.config.clone(), stem.to_string())
}

/// [R118-2] The outcome of the compare of a step: each call with a difference, and each
/// definition that is not equal in the two versions.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    /// Each call with at least one difference, in the order of the units and of the source.
    pub calls: Vec<CallResult>,
    /// Each changed definition: its path, its place, and where it changes.
    pub definitions: Vec<String>,
    /// [R127-7] The virtual crates of each pair of units with a call pair on two sides, by the
    /// index in [`class::At`].
    pub(crate) virtuals: Vec<Virtuals>,
}

/// [R118-2] The compare of the expanded code of each macro call of a step.
#[must_use]
pub fn compare(versions: &Versions<'_>) -> Outcome {
    // [R119-2] The calls pair by the node pairs of the diff with the renames of the step. A
    // renamed name is still a changed token of the source: the changed ranges come from the
    // diff with no rename map.
    let (renamed, maps) = semilla_syntax::diff_other_maps(versions.trees[0], versions.trees[1], versions.renames);
    let edits = if versions.renames.items.is_empty() {
        renamed
    } else {
        semilla_syntax::diff_other_maps(versions.trees[0], versions.trees[1], &semilla_syntax::Renames::default()).0
    };
    let step = StepDiff {
        maps,
        renames: versions.renames,
    };
    let changed = class::Changed::new(versions.trees, &edits);
    let pairs: Vec<[Side<'_>; 2]> = versions
        .unit_pairs()
        .into_values()
        .filter_map(|[old, new]| {
            let read = |unit: Option<&ExpansionUnit>| unit.and_then(|unit| unit.macros.as_deref()).and_then(MacroRecord::read);
            Some([Side::new(read(old)?, versions.trees[0]), Side::new(read(new)?, versions.trees[1])])
        })
        .collect();
    let mut calls: Vec<CallResult> = Vec::new();
    let mut virtuals: Vec<Virtuals> = Vec::new();
    for sides in &pairs {
        let (found, crates) = compare::Compare::new(sides, &changed).run(&step.pair_calls(sides), virtuals.len());
        calls.extend(found);
        virtuals.extend(crates);
    }
    calls.iter_mut().enumerate().for_each(|(index, call)| {
        call.differences.iter_mut().for_each(|difference| difference.call = index);
    });
    let definitions: std::collections::BTreeSet<String> = pairs.iter().flat_map(|sides| changed.definitions(sides)).collect();
    Outcome {
        calls,
        definitions: definitions.into_iter().collect(),
        virtuals,
    }
}

impl Outcome {
    /// [R127-7] The outcome of the compare from the store by the digest of its inputs; else the
    /// compare runs and the store keeps its outcome. With no store, the compare runs.
    #[must_use]
    pub fn of_store<S: crate::PhaseStore + ?Sized>(versions: &Versions<'_>, store: Option<&S>) -> Outcome {
        let Some(store) = store else {
            return semilla_core::timing::phase(PHASE, || compare(versions));
        };
        let key = semilla_core::timing::phase(KEY_PHASE, || {
            let inputs = versions.inputs();
            store.key(crate::PhaseKind::Macros, &inputs.iter().map(Vec::as_slice).collect::<Vec<_>>())
        });
        let stored = store
            .get(crate::PhaseKind::Macros, &key)
            .and_then(|payload| serde_json::from_slice::<Outcome>(&payload).ok());
        if let Some(outcome) = stored {
            semilla_core::timing::count(STORED, "from the store", 1);
            return outcome;
        }
        semilla_core::timing::count(STORED, "computed", 1);
        let outcome = semilla_core::timing::phase(PHASE, || compare(versions));
        if let Ok(payload) = serde_json::to_vec(&outcome) {
            store.put(crate::PhaseKind::Macros, &key, payload);
        }
        outcome
    }

    /// [R127-7] The two virtual crates of a difference: parsed from their texts at the first
    /// read of a stored outcome.
    pub(crate) fn crates(&self, at: &class::At) -> Option<&Crates> {
        self.virtuals.get(at.unit)?.crates()
    }

    /// [R119-5] Each difference of expanded code with a node that comes from a changed source
    /// range of the edit `edit` of pass A (a copy of a changed token of a call, or a node of a
    /// changed token of a macro definition), with its call.
    pub(crate) fn of_edit(&self, trees: [&Workspace; 2], edit: &semilla_syntax::Edit) -> Vec<(&CallResult, &Difference)> {
        let ranges = [0, 1].map(|side| ranges::Part { trees, edit, side }.ranges());
        let touches = |source: &Source| {
            ranges[source.side].as_ref().is_some_and(|(file, list)| {
                *file == source.file
                    && list
                        .iter()
                        .any(|(from, to)| *from < source.range.1.max(source.range.0 + 1) && source.range.0 < *to)
            })
        };
        self.calls
            .iter()
            .flat_map(|call| call.differences.iter().map(move |difference| (call, difference)))
            .filter(|(_, difference)| difference.sources.iter().any(touches))
            .collect()
    }
}
