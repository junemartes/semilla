//! The new names of the generic parameters of a renamed impl item (design 38.10).

use std::collections::{BTreeMap, BTreeSet};

use super::{Levels, Marks, generic_lists, generic_starts, replace_words};

/// The generic parameters of a renamed impl item with new names (design 38.10): the body name
/// `a::W::<T>::get` becomes `a::W::<U>::value`, and the body text has `U` for `T`. The old
/// records of such a body get the new names of the parameters. A pair applies only if exactly
/// one body name of each tree fits the paths, each argument is a plain name, and no new name is
/// a word of an old body text (and no old name a word of a new body text). `None` if no pair
/// applies.
pub(super) fn param_names(before: &Levels, after: &Levels, usable: &[(String, String)], marks: &Marks) -> Option<(Levels, Marks)> {
    let changes: Vec<(String, BTreeMap<String, String>)> = usable
        .iter()
        .filter(|(from, to)| from != to && from.matches("::").count() >= 2)
        .filter_map(|(from, to)| param_change(before, after, from, to))
        .collect();
    if changes.is_empty() {
        return None;
    }
    // A different body names the old start in its text and in its callees: it gets the new
    // start (`genren::W::<T>::get` becomes `genren::W::<U>::get`).
    let starts: Vec<(String, String)> = changes.iter().map(|(start, map)| (start.clone(), replace_words(start, map))).collect();
    let rename = ParamRename { changes, starts };
    let mut levels = before.clone();
    for record in levels.values_mut().flat_map(|records| records.make_mut().iter_mut()) {
        if let Some(map) = rename.change(&record.name) {
            record.name = replace_words(&record.name, map);
            record.text = replace_words(&record.text, map);
        } else {
            record.text = rename.other(&record.text);
        }
        for callee in &mut record.callees {
            *callee = rename.other(callee);
        }
    }
    Some((
        levels,
        Marks {
            opaque: rename.names(&marks.opaque),
            stop: rename.names(&marks.stop),
        },
    ))
}

/// The start of the old body name and the map of the old parameter names to the new ones for
/// one rename pair. `None` if the pair does not apply.
fn param_change(before: &Levels, after: &Levels, from: &str, to: &str) -> Option<(String, BTreeMap<String, String>)> {
    let (old, new) = (generic_starts(before, from), generic_starts(after, to));
    let (Some(old), Some(new), 1, 1) = (old.first(), new.first(), old.len(), new.len()) else {
        return None;
    };
    let (old_lists, new_lists) = (generic_lists(old)?, generic_lists(new)?);
    if old_lists.len() != new_lists.len() || old_lists.iter().zip(&new_lists).any(|(a, b)| a.len() != b.len()) {
        return None;
    }
    let map: BTreeMap<String, String> = old_lists
        .iter()
        .flatten()
        .zip(new_lists.iter().flatten())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect();
    // A parameter with the name of a path segment (`impl<W> W<W>`) is not changed.
    if map.is_empty()
        || map
            .keys()
            .chain(map.values())
            .any(|name| from.split("::").chain(to.split("::")).any(|segment| segment == name))
    {
        return None;
    }
    let (old_words, new_words) = (words(&body_texts(before, old)), words(&body_texts(after, new)));
    if map.values().any(|name| old_words.contains(name)) || map.keys().any(|name| new_words.contains(name)) {
        return None;
    }
    Some((old.clone(), map))
}

/// The texts of the bodies at `start` and below it.
fn body_texts(levels: &Levels, start: &str) -> Vec<String> {
    levels
        .values()
        .flatten()
        .filter(|record| record.name == start || record.name.strip_prefix(start).is_some_and(|rest| rest.starts_with("::")))
        .map(|record| record.text.clone())
        .collect()
}

/// The words of the texts: the runs of letters, digits, and `_`.
fn words(texts: &[String]) -> BTreeSet<String> {
    texts
        .iter()
        .flat_map(|text| {
            text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|word| !word.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The parameter changes that apply, and the old and the new start of each one.
struct ParamRename {
    changes: Vec<(String, BTreeMap<String, String>)>,
    starts: Vec<(String, String)>,
}

impl ParamRename {
    /// The parameter map of the body `name`, if the body is at a changed start or below it.
    fn change(&self, name: &str) -> Option<&BTreeMap<String, String>> {
        self.changes
            .iter()
            .find(|(start, _)| name == start || name.strip_prefix(start.as_str()).is_some_and(|rest| rest.starts_with("::")))
            .map(|(_, map)| map)
    }

    /// The text of a different body, with the new start for each old start that is a full name.
    fn other(&self, text: &str) -> String {
        let mut text = text.to_string();
        for (old, new) in &self.starts {
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(at) = rest.find(old.as_str()) {
                let after = &rest[at + old.len()..];
                let start_ok = rest[..at].chars().last().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == ':'));
                let end_ok = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                out.push_str(&rest[..at]);
                out.push_str(if start_ok && end_ok { new } else { old });
                rest = after;
            }
            out.push_str(rest);
            text = out;
        }
        text
    }

    /// The names with the new parameter names.
    fn names(&self, names: &BTreeSet<String>) -> BTreeSet<String> {
        names
            .iter()
            .map(|name| self.change(name).map_or_else(|| name.clone(), |map| replace_words(name, map)))
            .collect()
    }
}
