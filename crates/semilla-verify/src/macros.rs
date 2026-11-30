//! [R118-2] The compare of the expanded code of the two versions of a step (design 118).
//!
//! The driver records the expanded code of each macro call (design 117). This module reads the
//! records of the two versions, pairs the calls by the pairs of pass A, compares the expanded
//! code of each pair with the tree diff of pass A, and gives each difference its three data
//! (the origins, the chain, the equality of each definition) and its class. It is data only: no
//! result of a step reads it.
//!
//! The pair of two calls: a call of the source is inside a node of pass A. The innermost node
//! pair of the tree compare that holds the call (else the pair of its item by path) is the key
//! of the call. Two calls with one key, one kind, and one macro name pair in the order of the
//! source, when the two sides have the same count of such calls. Each other call has no
//! partner: its code is one difference (added or removed).

mod class;
mod compare;
mod view;

use std::collections::BTreeMap;

use semilla_core::macros::{MacroRecord, Region};
use semilla_syntax::Workspace;
use semilla_syntax::tree::Pos;

pub use class::{Class, Difference, Origin};

use crate::expand::ExpansionUnit;

/// The two versions of a step: the units of each version and its source tree.
pub struct Versions<'a> {
    pub units: [&'a [ExpansionUnit]; 2],
    pub trees: [&'a Workspace; 2],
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
}

/// The pairs of calls of two units: the index of the call on each side.
type CallPairs = Vec<[Option<usize>; 2]>;

/// The result of the compare of one macro call: its place and its differences.
#[derive(Clone, Debug)]
pub struct CallResult {
    /// The macro name of the call.
    pub name: String,
    /// The place of the call in each version (`FILE:LINE`).
    pub places: [Option<String>; 2],
    pub differences: Vec<Difference>,
}

/// The source places of a tree: the byte offset and the line and column of a place.
pub(crate) struct Lines;

impl Lines {
    /// The line (from 1) and the column (in characters, from 0) of a byte offset.
    pub(crate) fn pos(text: &str, offset: usize) -> Pos {
        let before = text.get(..offset).unwrap_or(text);
        let line_start = before.rfind('\n').map_or(0, |at| at + 1);
        (before.matches('\n').count() + 1, before[line_start..].chars().count())
    }

    /// The byte offset of a line (from 1) and a column (in characters, from 0).
    pub(crate) fn offset(text: &str, (line, column): Pos) -> usize {
        let start: usize = text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum();
        let rest = text.get(start..).unwrap_or_default();
        start + rest.char_indices().nth(column).map_or(rest.len(), |(at, _)| at)
    }

    /// The byte range of an item in its file.
    pub(crate) fn item(tree: &Workspace, item: &semilla_syntax::Item) -> Option<(usize, usize)> {
        let text = tree.rust_files.get(&item.file)?;
        Some((
            Self::offset(text, (item.line_start, item.col_start)),
            Self::offset(text, (item.line_end, item.col_end)),
        ))
    }

    /// The file and the byte range of the node of an edit on one side: the node of its anchor,
    /// or its item for an anchor with no path.
    pub(crate) fn edit(tree: &Workspace, edit: &semilla_syntax::Edit, side: usize) -> Option<(String, (usize, usize))> {
        let anchor = if side == 0 { edit.before.as_ref() } else { edit.after.as_ref() }?;
        let item = tree.items.get(&anchor.item)?;
        let range = if anchor.path.is_empty() {
            Self::item(tree, item)?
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
        Side { record, tree, calls }
    }

    /// The expansion of the call in the source of a region.
    fn top(record: &MacroRecord, region: &Region) -> usize {
        record.chain(region.x).first().copied().unwrap_or(region.x)
    }

    /// The innermost item of the tree that holds a byte range of a file.
    fn item(&self, file: &str, start: usize, end: usize) -> Option<&'a semilla_syntax::Item> {
        let tree = self.tree;
        tree.items
            .values()
            .filter(|item| item.file == file)
            .filter_map(|item| Some((item, Lines::item(tree, item)?)))
            .filter(|(_, (from, to))| *from <= start && end <= *to)
            .min_by_key(|(_, (from, to))| to - from)
            .map(|(item, _)| item)
    }

    /// The key of a call on the side `side`: the item of pass A that holds the call and the
    /// innermost node pair of its body that holds it.
    fn key(&self, call: &Call, side: usize, maps: &semilla_syntax::BodyMaps) -> Key {
        let expansion = self.record.expansion(call.top);
        let (kind, name) = expansion.map_or_default(|found| (found.k.clone(), found.n.clone()));
        let Some((file, start, end)) = &call.place else {
            return (String::new(), None, kind, name);
        };
        let Some(item) = self.item(file, *start, *end) else {
            return (String::new(), None, kind, name);
        };
        let text = &self.tree.rust_files[file];
        let (from, to) = (Lines::pos(text, *start), Lines::pos(text, *end));
        let pair = maps.pairs.get(&item.path).and_then(|pairs| {
            pairs
                .iter()
                .enumerate()
                .filter(|(_, pair)| pair.ranges[side].0 <= from && to <= pair.ranges[side].1)
                .min_by_key(|(_, pair)| (pair.ranges[side].1.0 - pair.ranges[side].0.0, pair.ranges[side].1.1))
                .map(|(index, _)| index)
        });
        (item.path.clone(), pair, kind, name)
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

/// The pairs of the calls of two sides (E2).
fn pair_calls(sides: &[Side<'_>; 2], maps: &semilla_syntax::BodyMaps) -> CallPairs {
    let mut groups: BTreeMap<Key, [Vec<usize>; 2]> = BTreeMap::new();
    sides.iter().enumerate().for_each(|(side, found)| {
        found
            .calls
            .iter()
            .enumerate()
            .for_each(|(index, call)| groups.entry(found.key(call, side, maps)).or_default()[side].push(index));
    });
    groups
        .into_values()
        .flat_map(|[old, new]| -> CallPairs {
            if old.len() == new.len() {
                old.into_iter().zip(new).map(|(one, other)| [Some(one), Some(other)]).collect()
            } else {
                old.into_iter()
                    .map(|one| [Some(one), None])
                    .chain(new.into_iter().map(|other| [None, Some(other)]))
                    .collect()
            }
        })
        .collect()
}

/// The key of a unit across the two versions: the crate, the kind, and the configuration
/// (the hash of the target name depends on the folder of the tree).
fn unit_key(unit: &ExpansionUnit) -> (String, String) {
    let stem = unit.target.rsplit_once('.').map_or(unit.target.as_str(), |(stem, _)| stem);
    (unit.config.clone(), stem.to_string())
}

/// [R118-2] The outcome of the compare of a step: each call with a difference, and each
/// definition that is not equal in the two versions.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Each call with at least one difference, in the order of the units and of the source.
    pub calls: Vec<CallResult>,
    /// Each changed definition: its path, its place, and where it changes.
    pub definitions: Vec<String>,
}

/// [R118-2] The compare of the expanded code of each macro call of a step.
#[must_use]
pub fn compare(versions: &Versions<'_>) -> Outcome {
    let (edits, maps) = semilla_syntax::diff_maps(versions.trees[0], versions.trees[1], &semilla_syntax::Renames::default());
    let changed = class::Changed::new(versions.trees, &edits);
    let mut units: BTreeMap<(String, String), [Option<&ExpansionUnit>; 2]> = BTreeMap::new();
    versions.units.iter().enumerate().for_each(|(side, list)| {
        list.iter().for_each(|unit| {
            units.entry(unit_key(unit)).or_default()[side].get_or_insert(unit);
        });
    });
    let pairs: Vec<[Side<'_>; 2]> = units
        .into_values()
        .filter_map(|[old, new]| {
            let read = |unit: Option<&ExpansionUnit>| unit.and_then(|unit| unit.macros.as_deref()).and_then(MacroRecord::read);
            Some([Side::new(read(old)?, versions.trees[0]), Side::new(read(new)?, versions.trees[1])])
        })
        .collect();
    let calls = pairs
        .iter()
        .flat_map(|sides| compare::Compare::new(sides, &changed).run(&pair_calls(sides, &maps)))
        .collect();
    let definitions: std::collections::BTreeSet<String> = pairs.iter().flat_map(|sides| changed.definitions(sides)).collect();
    Outcome {
        calls,
        definitions: definitions.into_iter().collect(),
    }
}
