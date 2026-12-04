//! [R147-2] The direct changes of a macro call: the statements of the tree intent file with a
//! pair in the definition of a macro of its chain, in the code of a proc macro crate of the
//! workspace that its chain runs, or in the input of the call. The kind of each one comes from
//! the macro record of the compiler (the kind of each definition, its place, and its crate) and
//! from the crates of cargo, with no rule on a name.
//!
//! A pair is in a range when it overlaps the range and does not hold more than the range: a
//! statement that moves a module carries a definition inside it, and does not change it.

use std::collections::BTreeSet;

use super::class::Changed;
use super::{Call, Lines, Side};

/// [R147-2] The kind of a direct change of a macro call.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum DirectKind {
    /// The definition of the macro with this def path changes (`macro_rules!`, a `macro` item).
    Definition(String),
    /// The code of the proc macro crate with this name changes.
    ProcCrate(String),
    /// The input of the call changes: the tokens of the call, and for an attribute or a derive
    /// the item under it.
    Input,
}

/// [R147-2] One direct change of a macro call: a statement of the tree intent file and its kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Direct {
    pub statement: usize,
    pub kind: DirectKind,
}

impl Changed {
    /// [R147-2] The direct changes of a pair of calls: those of the old call in the old tree and
    /// those of the new call in the new tree, each one time.
    /// A call with no partner (added or removed) whose input has no changed range has the
    /// statements of the smallest changed range that holds the call: the statement adds or
    /// removes the code that holds the call.
    pub(super) fn direct(&self, sides: &[Side<'_>; 2], calls: [Option<&Call>; 2]) -> Vec<Direct> {
        let mut found: BTreeSet<Direct> = [0, 1]
            .into_iter()
            .filter_map(|side| Some((side, calls[side]?)))
            .flat_map(|(side, call)| self.call_direct(&sides[side], side, call))
            .collect();
        let alone = [0, 1].into_iter().find(|side| calls[1 - side].is_none());
        let place = alone.and_then(|side| Some((side, calls[side]?.place.as_ref()?)));
        if let Some((side, (file, start, end))) = place.filter(|_| !found.iter().any(|direct| direct.kind == DirectKind::Input)) {
            found.extend(self.holding(side, file, (*start, *end)).into_iter().map(|statement| Direct {
                statement,
                kind: DirectKind::Input,
            }));
        }
        found.into_iter().collect()
    }

    /// The statements of the smallest changed range of a side that holds a range of a file.
    fn holding(&self, side: usize, file: &str, (start, end): (usize, usize)) -> Vec<usize> {
        self.ranges[side]
            .get(file)
            .into_iter()
            .flatten()
            .filter(|((from, to), _)| *from <= start && end <= *to)
            .min_by_key(|((from, to), _)| to - from)
            .map_or_else(Vec::new, |(_, statements)| statements.clone())
    }

    /// The direct changes of one call of one side: each definition of an expansion of the call
    /// (the call and each call that its expansion makes), and the input of the call.
    fn call_direct(&self, found: &Side<'_>, side: usize, call: &Call) -> Vec<Direct> {
        let record = &found.record;
        let of_definitions = found
            .chain_definitions(call)
            .into_iter()
            .flat_map(|definition| match definition.k.as_str() {
                "rules" => definition
                    .s
                    .and_then(|place| Some((record.file(place)?, (place.1, place.2))))
                    .map_or_else(Vec::new, |(file, range)| self.statements_in(side, file, range))
                    .into_iter()
                    .map(|statement| Direct {
                        statement,
                        kind: DirectKind::Definition(definition.p.clone()),
                    })
                    .collect(),
                "proc" => self
                    .crate_statements(side, &definition.c, &mut BTreeSet::new())
                    .into_iter()
                    .map(|statement| Direct {
                        statement,
                        kind: DirectKind::ProcCrate(definition.c.clone()),
                    })
                    .collect(),
                _ => Vec::new(),
            });
        let of_input = Self::input_ranges(found, call)
            .into_iter()
            .flat_map(|(file, range)| self.statements_in(side, &file, range))
            .map(|statement| Direct {
                statement,
                kind: DirectKind::Input,
            });
        of_definitions.chain(of_input).collect()
    }

    /// The input of a call in its file: the range of the call, and for an attribute or a derive
    /// the item that holds the call site.
    fn input_ranges(found: &Side<'_>, call: &Call) -> Vec<(String, (usize, usize))> {
        let Some((file, start, end)) = &call.place else {
            return Vec::new();
        };
        let item = found
            .record
            .expansion(call.top)
            .filter(|expansion| matches!(expansion.k.as_str(), "attr" | "derive"))
            .and_then(|_| found.item(file, *start, *end))
            .and_then(|item| Lines::item(found.tree, item));
        std::iter::once((*start, *end)).chain(item).map(|range| (file.clone(), range)).collect()
    }

    /// The statements of the changed ranges of a side that are in a range of a file.
    fn statements_in(&self, side: usize, file: &str, (start, end): (usize, usize)) -> Vec<usize> {
        self.ranges[side]
            .get(file)
            .into_iter()
            .flatten()
            .filter(|((from, to), _)| *from < end.max(start + 1) && start < *to)
            .filter(|((from, to), _)| !(*from <= start && end <= *to && to - from > end - start))
            .flat_map(|(_, statements)| statements.iter().copied())
            .collect()
    }

    /// The statements of the changed ranges of a side in the files of a member crate and of each
    /// member that it depends on. A crate that is no member of the workspace has none.
    fn crate_statements(&self, side: usize, name: &str, seen: &mut BTreeSet<String>) -> Vec<usize> {
        if !seen.insert(name.to_string()) {
            return Vec::new();
        }
        let Some(info) = self.crates[side].get(name) else {
            return Vec::new();
        };
        let prefix = if info.dir.is_empty() { String::new() } else { format!("{}/", info.dir) };
        let own: Vec<usize> = self.ranges[side]
            .iter()
            .filter(|(file, _)| file.starts_with(&prefix))
            .flat_map(|(_, ranges)| ranges.iter().flat_map(|(_, statements)| statements.iter().copied()))
            .collect();
        let deps: Vec<usize> = info.deps.iter().flat_map(|dep| self.crate_statements(side, dep, seen)).collect();
        own.into_iter().chain(deps).collect()
    }
}
