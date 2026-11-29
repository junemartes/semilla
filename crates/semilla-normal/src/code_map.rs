//! The code map of one set of paths on the two sides: the members, their callers, the roots,
//! and the code that moves between two roots.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::{CodeMap, MapSet, Side, body_names_of, called_paths, one_text, resolve_target, transform};

/// The two sides with the index of the skeletons of the callee paths of each side.
struct MapSides<'a> {
    sides: &'a [Side; 2],
    indexes: &'a [OnceCell<BTreeMap<String, Vec<String>>>; 2],
}

/// [`crate::code_map`] of one set on the two sides; `calls_of` keeps the callers of each member
/// that an earlier set of the same call found (`done`: the members with their callers).
pub(crate) fn one_code_map(
    sides: &[Side; 2],
    indexes: &[OnceCell<BTreeMap<String, Vec<String>>>; 2],
    renames: &BTreeMap<String, String>,
    set: &MapSet,
    calls_of: &mut [BTreeMap<String, BTreeSet<String>>; 2],
    done: &mut [BTreeSet<String>; 2],
) -> CodeMap {
    let map = MapSides { sides, indexes };
    let mut out = CodeMap::default();
    let (members, forced) = map.members(renames, set, &mut out.missing);
    map.find_callers(&members, calls_of, done);
    let callers = &*calls_of;
    let mut inner: [BTreeSet<String>; 2] = Default::default();
    for side in 0..2 {
        for member in &members[side] {
            let list = callers[side].get(member);
            let only_members = list.is_some_and(|list| !list.is_empty() && list.iter().all(|caller| members[side].contains(caller)));
            if only_members && !forced[side].contains(member) {
                inner[side].insert(member.clone());
            }
        }
        out.inner[side] = inner[side].iter().cloned().collect();
    }
    let roots: [BTreeSet<&String>; 2] = [0, 1].map(|side| members[side].iter().filter(|member| !inner[side].contains(*member)).collect());
    for side in 0..2 {
        out.alone[side] = roots[side]
            .iter()
            .filter(|name| !roots[1 - side].contains(**name))
            .map(|name| (*name).clone())
            .collect();
    }
    for name in roots[0].intersection(&roots[1]) {
        out.roots.push(map.map_root(name, &inner));
    }
    cross_moves(&mut out);
    out
}

impl MapSides<'_> {
    /// The members of each side: the body names of each path, and the roots of a public item
    /// (the forced members). Each path with no body goes to `missing`.
    fn members(&self, renames: &BTreeMap<String, String>, set: &MapSet, missing: &mut Vec<String>) -> ([BTreeSet<String>; 2], [BTreeSet<String>; 2]) {
        let mut members: [BTreeSet<String>; 2] = Default::default();
        let mut forced: [BTreeSet<String>; 2] = Default::default();
        for (side, paths) in [(0, &set.old), (1, &set.new)] {
            for path in paths {
                // The old side has the names after the rename map.
                let new_path = renames.get(path).unwrap_or(path);
                let mut found = body_names_of(&self.sides[side], if side == 0 { new_path } else { path });
                if found.is_empty() && side == 0 {
                    found = body_names_of(&self.sides[side], path);
                }
                if found.is_empty() {
                    missing.push(path.clone());
                }
                let public = set.roots[side].contains(path);
                for name in found {
                    if public {
                        forced[side].insert(name.clone());
                    }
                    members[side].insert(name);
                }
            }
        }
        (members, forced)
    }

    /// The calls of each body of a side to a member: the caller names of each member (one scan
    /// of the bodies for the members that no earlier set of the call has).
    fn find_callers(
        &self,
        members: &[BTreeSet<String>; 2],
        calls_of: &mut [BTreeMap<String, BTreeSet<String>>; 2],
        done: &mut [BTreeSet<String>; 2],
    ) {
        for side in 0..2 {
            let open: BTreeSet<&String> = members[side].iter().filter(|member| !done[side].contains(*member)).collect();
            if open.is_empty() {
                continue;
            }
            let lasts: BTreeSet<&str> = open.iter().map(|name| name.rsplit("::").next().unwrap_or(name)).collect();
            for name in self.sides[side].names.keys() {
                let Some((text, _)) = one_text(&self.sides[side], name) else { continue };
                if !lasts.iter().any(|last| text.contains(last)) {
                    continue;
                }
                for path in called_paths(text) {
                    if let Some(target) = resolve_target(&self.sides[side], &self.indexes[side], path)
                        && open.contains(&target.name)
                        && target.name != *name
                    {
                        calls_of[side].entry(target.name.clone()).or_default().insert(name.clone());
                    }
                }
            }
            done[side].extend(open.into_iter().cloned());
        }
    }

    /// The map of one root of the two sides, with the inner members of each side as the bodies
    /// that the map can follow.
    fn map_root(&self, name: &str, inner: &[BTreeSet<String>; 2]) -> transform::MapRoot {
        let (Some(old), Some(new)) = (one_text(&self.sides[0], name), one_text(&self.sides[1], name)) else {
            return transform::MapRoot {
                name: name.to_owned(),
                refused: Some(format!("`{name}` has more than one text or no element data")),
                ..Default::default()
            };
        };
        let (sides, indexes) = (self.sides, self.indexes);
        let lookup = |side: usize| {
            move |path: &str| -> Option<(transform::MapBody<'_>, transform::Target)> {
                let target = resolve_target(&sides[side], &indexes[side], path)?;
                if !inner[side].contains(&target.name) {
                    return None;
                }
                let (key, _) = sides[side].names.get_key_value(&target.name)?;
                let (text, record) = one_text(&sides[side], key)?;
                Some((
                    transform::MapBody {
                        name: key.as_str(),
                        text,
                        record,
                    },
                    target,
                ))
            }
        };
        let (old_lookup, new_lookup) = (lookup(0), lookup(1));
        transform::map_root(
            transform::MapBody {
                name,
                text: old.0,
                record: old.1,
            },
            transform::MapBody {
                name,
                text: new.0,
                record: new.1,
            },
            [&old_lookup, &new_lookup],
        )
    }
}

/// [R104.7-1] Code that moves between two roots of the set: a removed region of one root and an
/// added region of another root, equal under one map of the locals.
fn cross_moves(out: &mut CodeMap) {
    for from in out.roots.iter().filter(|root| root.refused.is_none()) {
        for to in out.roots.iter().filter(|root| root.refused.is_none() && root.name != from.name) {
            if let Some((old, new)) = transform::cross_match(&from.forms[0], from.args[0], &to.forms[1], to.args[1]) {
                out.crossed.push((from.name.clone(), to.name.clone(), old, new));
            }
        }
    }
}
