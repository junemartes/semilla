//! [R118-2] The compare of the expanded code of the two versions of a step (design 118).
//!
//! The driver records the expanded code of each macro call (design 117). This module reads the
//! records of the two versions, pairs the calls by the tree intent file of the step, and gives
//! each pair of calls whose expansion changes its result from the records of the driver
//! (R147-3, [`result`]): no node of an expansion is paired.
//!
//! [R147-1] The pair of two calls comes from the tree intent file of the step: a call of the new
//! source pairs with the call of the old source whose tokens it has (the origin of each token from
//! the check of the library: each old token of the call is a token of one old call, in order; a
//! statement writes each other token). A call that a statement adds has no old partner, a call
//! that a statement removes has no new partner, and a call in code that a statement moves,
//! copies, or carries pairs with its old call. A call that an expansion makes belongs to the
//! source call that makes it. A call with no place in a file of the tree (a pass of the compiler)
//! has no tokens: it belongs to the crate of its unit, and it pairs only when each of the two
//! units has exactly one call of its kind and its macro name. Each other call has no partner:
//! it is added or removed. No syntax diff of the two source trees runs.

mod class;
mod direct;
mod result;
#[cfg(test)]
mod tests;
mod view;

use std::collections::BTreeMap;

use semilla_core::macros::{MacroRecord, Region};
use semilla_core::treejudge::PairPlaces;
use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_syntax::Workspace;
use semilla_syntax::tree::Pos;

pub use direct::{Direct, DirectKind};
pub use result::MadeItems;

use crate::expand::{Expansion, ExpansionUnit};

/// The name of the phase of the compare in the timing of a run.
pub(crate) const PHASE: &str = "the compare of the expanded code";

/// [R127-1] The name of the counts of the places of the source files in the timing of a run: the
/// line indexes and the item ranges that the compare of the expanded code computes.
pub(crate) const PLACES: &str = "the places of the source files";

/// The two versions of a step: the units of each version, its source tree, and the map of its
/// tree intent file.
pub struct Versions<'a> {
    pub units: [&'a [ExpansionUnit]; 2],
    pub trees: [&'a Workspace; 2],
    /// [R147-1] The pairs of the tree intent file and the origin of each token of the new tree.
    /// `None`: the step has no tree intent file, so no call pairs and no source range changes.
    pub map: Option<TreeMap<'a>>,
}

/// [R147-1] The map of a tree intent file: each pair (the kept ones too) with its places, and the
/// origin of each token of the new tree.
#[derive(Clone, Copy)]
pub struct TreeMap<'a> {
    pub pairs: &'a [PairPlaces],
    pub origins: &'a TokenOrigins,
}

/// [R127-7] The counts of the compares of the expanded code in the timing of a run: from the
/// store, and computed.
pub const STORED: &str = "the stored compares of the expanded code";

/// [R127-7] The name of the phase of the key of a stored compare in the timing of a run.
const KEY_PHASE: &str = "the key of a stored compare of the expanded code";

impl Versions<'_> {
    /// [R127-7] The inputs of the compare, each one a list of bytes: for each pair of units of
    /// the two versions ([`Versions::unit_pairs`], in its order) the bytes of the two files of the
    /// macro record of each unit (the index and the code; none: no bytes) and the expansion
    /// record of the unit (R147-3: the made items and the context of each call), then the stored form
    /// of each source tree, and the map of the tree intent file (the places of each pair, and the
    /// token origins). The compare reads no other data: the names of the units only pair them (a
    /// step with no build has no name of a configuration), and the program is a part of each key
    /// of the store.
    fn inputs(&self) -> Vec<Vec<u8>> {
        let file = |path: Option<std::path::PathBuf>| path.and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
        let record = |unit: Option<&ExpansionUnit>| {
            let index = unit.and_then(|unit| unit.macros.clone());
            let code = index.as_ref().map(|index| index.with_extension("nodes"));
            let list = unit.map_or_default(|unit| serde_json::to_vec(&unit.list).unwrap_or_default());
            [file(index), file(code), list]
        };
        self.unit_pairs()
            .into_values()
            .flat_map(|[old, new]| record(old).into_iter().chain(record(new)))
            .chain(self.trees.map(semilla_syntax::stored::encode))
            .chain([serde_json::to_vec(&self.map.map(|map| (map.pairs, map.origins))).unwrap_or_default()])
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

/// The record of one unit of one version, with its calls.
struct Side<'a> {
    record: MacroRecord,
    tree: &'a Workspace,
    /// [R147-3] The expansion record of the driver for the unit: the made items and the context
    /// of each call.
    list: &'a [Expansion],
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

/// [R147-3] The result of a pair of macro calls whose expansion changes: its place, its direct
/// changes, and the data of the records of the driver.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallResult {
    /// The macro name of the call.
    pub name: String,
    /// The kind of the expansion of the call (`bang`, `attr`, `derive`, `pass`, …).
    pub kind: String,
    /// The place of the call in each version (`FILE:LINE`).
    pub places: [Option<String>; 2],
    /// The file and the byte range of the call in each version: one call of the source has
    /// one range in each unit that builds it.
    pub(crate) ranges: [Option<(String, usize, usize)>; 2],
    /// [R147-2] The statements of the tree intent file that change the call directly.
    pub direct: Vec<Direct>,
    /// [R147-3] The items that the call makes: new, removed, and kept.
    pub items: MadeItems,
    /// [R147-3] The sources of the changed tokens of the context of the call, when only such
    /// tokens change (R65.1-4): "only the context of the call changes: the line of the call".
    pub context: Option<String>,
    /// [R128-16] The place of the call changes, and only the tokens of the context that hold the
    /// place of the call change: only the position changes.
    pub moves: bool,
    /// [R147-3] Each definition of the chain of the call that is not equal in the two versions
    /// (by its identity in the record), with its cause.
    pub definitions: Vec<String>,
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
}

impl<'a> Side<'a> {
    /// The side of a unit with a macro record. `None`: the unit has no record.
    fn of(unit: &'a ExpansionUnit, tree: &'a Workspace) -> Option<Side<'a>> {
        Some(Side::new(MacroRecord::read(unit.macros.as_deref()?)?, tree, &unit.list))
    }

    fn new(record: MacroRecord, tree: &'a Workspace, list: &'a [Expansion]) -> Side<'a> {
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
        Side {
            record,
            tree,
            list,
            calls,
            files,
        }
    }

    /// The expansion of the call in the source of a region.
    fn top(record: &MacroRecord, region: &Region) -> usize {
        record.chain(region.x).first().copied().unwrap_or(region.x)
    }

    /// The innermost item of the tree that holds a byte range of a file.
    fn item(&self, file: &str, start: usize, end: usize) -> Option<&'a semilla_syntax::Item> {
        self.files.get(file)?.item(start, end)
    }

    /// [R147-1] The smallest call of the side whose place holds a byte range of a file.
    fn holder(&self, file: &str, (start, end): (usize, usize)) -> Option<usize> {
        self.calls
            .iter()
            .enumerate()
            .filter_map(|(index, call)| Some((index, call.place.as_ref()?)))
            .filter(|(_, (at, from, to))| at == file && *from <= start && end <= *to)
            .min_by_key(|(_, (_, from, to))| to - from)
            .map(|(index, _)| index)
    }

    /// The kind of the expansion of a call and the name of its macro.
    fn name(&self, call: &Call) -> (String, String) {
        self.record.expansion(call.top).map_or_default(|found| (found.k.clone(), found.n.clone()))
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

/// [R147-1] The pairs of the calls of two sides by the map of the tree intent file.
struct CallMap<'m> {
    origins: Option<&'m TokenOrigins>,
}

impl CallMap<'_> {
    /// [R147-1] The pairs of the calls of two sides: a call with a place by the origins of its
    /// tokens, a call with no place by its kind and its macro name in order.
    fn pair_calls(&self, sides: &[Side<'_>; 2]) -> CallPairs {
        let placed = |side: usize| -> Vec<usize> {
            (0..sides[side].calls.len())
                .filter(|index| sides[side].calls[*index].place.is_some())
                .collect()
        };
        let [old, new] = [placed(0), placed(1)];
        let partners: Vec<(usize, Option<usize>)> = new.iter().map(|index| (*index, self.partner(sides, *index))).collect();
        let taken: std::collections::BTreeSet<usize> = partners.iter().filter_map(|(_, partner)| *partner).collect();
        let placeless = Self::placeless(sides);
        partners
            .into_iter()
            .map(|(index, partner)| [partner, Some(index)])
            .chain(old.into_iter().filter(|index| !taken.contains(index)).map(|index| [Some(index), None]))
            .chain(placeless)
            .collect()
    }

    /// [R147-1] The old call of a new call: the one old call that holds each old token of the new
    /// call, in the order of the old file. `None`: a statement writes each token of the call, the
    /// old tokens are in two old calls or out of order, or the step has no tree intent file.
    fn partner(&self, sides: &[Side<'_>; 2], new: usize) -> Option<usize> {
        let (file, start, end) = sides[1].calls[new].place.as_ref()?;
        let olds: Vec<(String, (usize, usize))> = self
            .origins?
            .range(file, (*start, *end))
            .into_iter()
            .filter_map(|origin| match origin {
                TokenOrigin::Old { file, bytes } => Some((file, bytes)),
                TokenOrigin::Made(_) => None,
            })
            .collect();
        let in_order = olds.windows(2).all(|two| two[0].0 == two[1].0 && two[0].1.1 <= two[1].1.0);
        let holders: std::collections::BTreeSet<Option<usize>> = olds.iter().map(|(file, bytes)| sides[0].holder(file, *bytes)).collect();
        match holders.into_iter().collect::<Vec<_>>().as_slice() {
            [Some(old)] if in_order => Some(*old),
            _ => None,
        }
    }

    /// [R147-1] The pairs of the calls with no place. Such a call belongs to its owner by the
    /// record of the compiler: the record gives it no call site in a file of the tree and no
    /// parent expansion, so its owner is the crate of the unit. It pairs with the call of the
    /// same kind and the same macro name of the partner unit only when each unit has exactly one
    /// such call; else it has no partner.
    fn placeless(sides: &[Side<'_>; 2]) -> CallPairs {
        let mut groups: BTreeMap<(String, String), [Vec<usize>; 2]> = BTreeMap::new();
        sides.iter().enumerate().for_each(|(side, found)| {
            found
                .calls
                .iter()
                .enumerate()
                .filter(|(_, call)| call.place.is_none())
                .for_each(|(index, call)| groups.entry(found.name(call)).or_default()[side].push(index));
        });
        groups
            .into_values()
            .flat_map(|[old, new]| {
                if let ([one], [other]) = (old.as_slice(), new.as_slice()) {
                    return vec![[Some(*one), Some(*other)]];
                }
                old.into_iter()
                    .map(|one| [Some(one), None])
                    .chain(new.into_iter().map(|other| [None, Some(other)]))
                    .collect()
            })
            .collect()
    }
}

/// The key of a unit across the two versions: the crate, the kind, and the configuration
/// (the hash of the target name depends on the folder of the tree).
fn unit_key(unit: &ExpansionUnit) -> (String, String) {
    let stem = unit.target.rsplit_once('.').map_or(unit.target.as_str(), |(stem, _)| stem);
    (unit.config.clone(), stem.to_string())
}

/// [R118-2] The outcome of the compare of a step: each pair of calls whose expansion changes,
/// and each definition that is not equal in the two versions.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    /// Each pair of calls whose expansion changes, in the order of the units and of the source.
    pub calls: Vec<CallResult>,
    /// Each changed definition: its path, its place, and where it changes.
    pub definitions: Vec<String>,
}

/// [R118-2] The compare of the expanded code of each macro call of a step.
#[must_use]
pub fn compare(versions: &Versions<'_>) -> Outcome {
    // [R147-1] The calls pair by the origins of their tokens, and the changed source ranges are
    // the places of the pairs of the tree intent file: no syntax diff of the two source trees.
    let step = CallMap {
        origins: versions.map.map(|map| map.origins),
    };
    let changed = class::Changed::new(
        versions.trees,
        versions.map.map_or(&[], |map| map.pairs),
        versions.map.map(|map| map.origins),
    );
    let pairs: Vec<[Side<'_>; 2]> = versions
        .unit_pairs()
        .into_values()
        .filter_map(|[old, new]| Some([Side::of(old?, versions.trees[0])?, Side::of(new?, versions.trees[1])?]))
        .collect();
    let calls: Vec<CallResult> = pairs
        .iter()
        .flat_map(|sides| result::Results { sides, changed: &changed }.run(&step.pair_calls(sides)))
        .collect();
    let definitions: std::collections::BTreeSet<String> = pairs.iter().flat_map(|sides| changed.definitions(sides)).collect();
    Outcome {
        calls,
        definitions: definitions.into_iter().collect(),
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
}
