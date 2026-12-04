//! [R147-2] [R147-3] The changed source ranges of a step and the equality of each macro
//! definition in the two versions.
//!
//! The changed ranges of each side are the places of the pairs of the tree intent file that a
//! statement of code writes, removes, or carries, and each token that a statement writes. The
//! equality of a definition: the identity of the record (the digest of a `macro_rules!` macro,
//! the crate hash of a built-in macro or of a macro of a crate outside the workspace); for a
//! proc macro of a crate of the workspace, no changed file of its package, of each member that
//! it depends on, and of the lock file.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::macros::Definition;
use semilla_core::treejudge::PairPlaces;
use semilla_core::treeorigins::{TokenOrigin, TokenOrigins};
use semilla_syntax::Workspace;

use super::{Call, Lines, Side};

/// The changed byte ranges of each file of one side, each with the statements of its pair.
pub(super) type Ranges = BTreeMap<String, Vec<((usize, usize), Vec<usize>)>>;

/// [R147-2] The source ranges that a statement of the tree intent file changes, and the changed
/// files, of a step.
pub(super) struct Changed {
    /// The changed byte ranges of each file of each side, each with its statements.
    pub(super) ranges: [Ranges; 2],
    files: BTreeSet<String>,
    pub(super) crates: [BTreeMap<String, semilla_syntax::CrateInfo>; 2],
}

impl Changed {
    /// [R147-2] The changed ranges of each side are the places of the pairs of the tree intent
    /// file that a statement of code writes, removes, or carries (the pairs that only hold a
    /// changed pair, the kept pairs, and the pairs of a comment statement do not count). Each
    /// token of the new tree that a statement writes (its origin from the check of the library)
    /// is a changed range of the new side too: a statement can write a token inside a pair that
    /// holds more than a macro call (a string in the input of `format!(…).parse()`).
    pub(super) fn new(trees: [&Workspace; 2], pairs: &[PairPlaces], origins: Option<&TokenOrigins>) -> Changed {
        let mut ranges: [Ranges; 2] = Default::default();
        origins
            .into_iter()
            .flat_map(|origins| &origins.files)
            .flat_map(|(file, tokens)| tokens.iter().map(move |token| (file, token)))
            .filter_map(|(file, (bytes, origin))| match origin {
                TokenOrigin::Made(statement) => Some((file, *bytes, *statement)),
                TokenOrigin::Old { .. } => None,
            })
            .for_each(|(file, bytes, statement)| ranges[1].entry(file.clone()).or_default().push((bytes, vec![statement])));
        pairs
            .iter()
            .filter(|pair| pair.code)
            .flat_map(|pair| {
                pair.places
                    .iter()
                    .zip(&pair.bytes)
                    .map(move |(place, bytes)| (place, bytes, &pair.statements))
            })
            .for_each(|(place, bytes, statements)| {
                ranges[usize::from(!place.old)]
                    .entry(place.file.clone())
                    .or_default()
                    .push((*bytes, statements.clone()));
            });
        let files = trees[0]
            .files
            .iter()
            .filter(|(path, entry)| trees[1].files.get(*path).is_none_or(|other| other.hash != entry.hash))
            .map(|(path, _)| path.clone())
            .chain(trees[1].files.keys().filter(|path| !trees[0].files.contains_key(*path)).cloned())
            .collect();
        let crates = [0, 1].map(|side| trees[side].crates.iter().map(|info| (info.name.clone(), info.clone())).collect());
        Changed { ranges, files, crates }
    }

    /// True if a source range of a side overlaps a changed range.
    fn overlaps(&self, side: usize, file: &str, (start, end): (usize, usize)) -> bool {
        self.ranges[side]
            .get(file)
            .is_some_and(|ranges| ranges.iter().any(|((from, to), _)| *from < end.max(start + 1) && start < *to))
    }

    /// The cause of a change of a member crate: a changed file of its package or of a member
    /// that it depends on, or a changed lock file. `None`: the crate is equal.
    fn member_change(&self, name: &str, seen: &mut BTreeSet<String>) -> Option<String> {
        if !seen.insert(name.to_string()) {
            return None;
        }
        let Some(info) = self.crates[1].get(name).or_else(|| self.crates[0].get(name)) else {
            return Some(format!("the crate `{name}` is a member in one version only"));
        };
        let prefix = if info.dir.is_empty() { String::new() } else { format!("{}/", info.dir) };
        self.files
            .iter()
            .find(|path| path.starts_with(&prefix) || path.as_str() == "Cargo.lock")
            .map(|path| format!("the step changes `{path}`"))
            .or_else(|| info.deps.iter().find_map(|dep| self.member_change(dep, seen)))
    }

    /// The cause of a change of a definition between the two versions, or `None` if it is
    /// equal.
    fn definition_change(&self, sides: &[Side<'_>; 2], old: Option<&Definition>, new: Option<&Definition>, place: Option<String>) -> Option<String> {
        let (old, new) = match (old, new) {
            (Some(old), Some(new)) => (old, new),
            (Some(known), None) => return self.one_record(sides, known, 0),
            (None, Some(known)) => return self.one_record(sides, known, 1),
            (None, None) => return None,
        };
        let is_member = self.crates.iter().any(|crates| crates.contains_key(&new.c));
        if new.k == "proc" && is_member {
            return self
                .member_change(&new.c, &mut BTreeSet::new())
                .map(|cause| format!("proc macro crate `{}`: {cause}", new.c));
        }
        (old.i != new.i).then(|| match (new.k.as_str(), place) {
            ("rules", Some(place)) => format!("the `macro_rules!` definition at {place} changes"),
            ("builtin", _) => "the built-in macro changes with the tool chain".to_string(),
            _ => format!("the crate `{}` of the macro changes (its version or the lock file)", new.c),
        })
    }

    /// [R119-12] The cause of a change of a definition that the record of one version has (the
    /// other version calls it nowhere), or `None` if it is equal. A version that has no call
    /// still has the definition: a proc macro of a member crate is equal when its crate is
    /// equal; a `macro_rules!` macro of the crate of the unit (its identity is its text) is
    /// equal when pass A changes no range of its definition; a macro of another crate is equal
    /// when its crate has one hash in the two versions (the crates that each unit loads).
    fn one_record(&self, sides: &[Side<'_>; 2], known: &Definition, side: usize) -> Option<String> {
        let version = if side == 0 { "new" } else { "old" };
        if known.k == "proc" && self.crates.iter().any(|crates| crates.contains_key(&known.c)) {
            return self
                .member_change(&known.c, &mut BTreeSet::new())
                .map(|cause| format!("proc macro crate `{}`: {cause}", known.c));
        }
        if known.i.starts_with("text ") {
            let (file, start, end) = known.s.and_then(|place| Some((sides[side].record.file(place)?, place.1, place.2)))?;
            return self
                .overlaps(side, file, (start, end))
                .then(|| format!("the `macro_rules!` definition in `{file}` changes (the {version} version calls it nowhere)"));
        }
        let hashes = |at: usize| -> BTreeSet<&str> {
            sides[at]
                .record
                .index
                .c
                .iter()
                .filter(|(name, _)| *name == known.c)
                .map(|(_, hash)| hash.as_str())
                .collect()
        };
        let (old, new) = (hashes(0), hashes(1));
        if old.is_empty() || new.is_empty() {
            let missing = if old.is_empty() { "old" } else { "new" };
            return Some(format!(
                "the record of the {missing} version has no hash of the crate `{}` (the {version} version calls the macro nowhere)",
                known.c
            ));
        }
        (old != new).then(|| format!("the crate `{}` of the macro changes (its hash)", known.c))
    }
}

impl Changed {
    /// Each definition of two records that is not equal in the two versions: its path, its
    /// place, and its cause.
    pub(super) fn definitions(&self, sides: &[Side<'_>; 2]) -> Vec<String> {
        let paths: BTreeSet<&str> = sides
            .iter()
            .flat_map(|side| side.record.index.d.iter().map(|found| found.p.as_str()))
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let find = |side: usize| sides[side].record.index.d.iter().find(|found| found.p == path);
                let place = (0..2).rev().find_map(|side| Self::definition_place(&sides[side], find(side)?));
                let cause = self.definition_change(sides, find(0), find(1), place.clone())?;
                Some(format!("`{path}` ({}): {cause}", place.unwrap_or_else(|| "outside the tree".to_string())))
            })
            .collect()
    }

    /// The place of a definition in the tree of a side, as `FILE:LINE`.
    fn definition_place(found: &Side<'_>, definition: &Definition) -> Option<String> {
        let place = definition.s?;
        let file = found.record.file(place)?;
        Some(format!("{file}:{}", Lines::pos(found.tree.rust_files.get(file)?, place.1).0))
    }

    /// [R147-3] Each definition of the chain of a pair of calls that is not equal in the two
    /// versions, with its cause: the definitions of each expansion that the call makes (the call
    /// and each call inside its expansion), by their def paths.
    pub(super) fn chain_definitions(&self, sides: &[Side<'_>; 2], calls: [Option<&Call>; 2]) -> Vec<String> {
        let paths: BTreeSet<&str> = [0, 1]
            .into_iter()
            .filter_map(|side| Some((&sides[side], calls[side]?)))
            .flat_map(|(found, call)| found.chain_definitions(call))
            .map(|definition| definition.p.as_str())
            .collect();
        paths
            .into_iter()
            .filter_map(|path| {
                let find = |side: usize| sides[side].record.index.d.iter().find(|found| found.p == path);
                let place = find(1).and_then(|found| Self::definition_place(&sides[1], found));
                let cause = self.definition_change(sides, find(0), find(1), place)?;
                Some(format!("`{path}`: {cause}"))
            })
            .collect()
    }
}

impl Side<'_> {
    /// The definitions of each expansion that a call makes: the call and each call inside its
    /// expansion.
    pub(super) fn chain_definitions(&self, call: &Call) -> Vec<&Definition> {
        let record = &self.record;
        let indexes: BTreeSet<usize> = (0..record.index.x.len())
            .filter(|expansion| record.chain(*expansion).first() == Some(&call.top))
            .filter_map(|expansion| record.expansion(expansion)?.d)
            .collect();
        indexes.into_iter().filter_map(|index| record.index.d.get(index)).collect()
    }
}
