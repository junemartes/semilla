//! The merge of the comparisons of the checked configurations: the key of each body (its name
//! and its source body), the status, the graphs, and the elements over the configurations.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::causes::CallPlace;
use semilla_core::treejudge::Lines;
use semilla_verify::{BodyComparison, BodyStatus};

use super::{BodyKey, PreparedSets, SetState, changed_consts, changed_glue, changed_layouts, combine, graph_pair, mir_diff, target_files};

/// The byte range of each body by its name and place (design 40.2): the "after" records win.
pub(super) fn body_ranges(prepared: &PreparedSets) -> BTreeMap<(String, (String, usize)), (usize, usize)> {
    let mut ranges: BTreeMap<(String, (String, usize)), (usize, usize)> = BTreeMap::new();
    for (state, _) in prepared {
        for levels in [&state.sides.before, &state.sides.after] {
            for record in levels.get("n0").into_iter().flatten() {
                if let Some((span, range)) = record.span.as_ref().and_then(|span| Some((span, span.range?))) {
                    ranges.insert((record.name.clone(), (span.file.clone(), span.line_start)), range);
                }
            }
        }
    }
    ranges
}

/// [R139-1] [R139-2] The places of each body by its name, from the N0 records of the two trees:
/// the lines of the span of its definition on each side, and, for a body from a macro expansion,
/// the lines of the outermost macro call. [R147-4] The second value has the file and the byte
/// range of that call on each side. An old body has the name that the rename map of the
/// compare gives it (a body that a tree step removes has its old name with the end of R149-4),
/// as its result has.
pub(super) fn body_places(prepared: &PreparedSets) -> BTreeMap<String, (Vec<Lines>, Vec<CallPlace>)> {
    let mut places: BTreeMap<String, (BTreeSet<Lines>, BTreeSet<CallPlace>)> = BTreeMap::new();
    let sides = prepared
        .iter()
        .flat_map(|(state, _)| [(Some(&state.renames), &state.sides.before), (None, &state.sides.after)]);
    sides
        .flat_map(|(renames, levels)| levels.get("n0").into_iter().flatten().map(move |record| (renames, record)))
        .filter_map(|(renames, record)| Some((renames, record, record.span.as_ref()?)))
        .for_each(|(renames, record, span)| {
            let old = renames.is_some();
            let name = renames.and_then(|renames| renames.get(&record.name)).unwrap_or(&record.name);
            let lines = |(file, first, last): (&str, usize, usize)| Lines {
                old,
                file: file.to_string(),
                first,
                last,
            };
            let own = lines((&span.file, span.line_start, span.line_end));
            let call = span.call.as_ref().map(|(file, first, last)| lines((file, *first, *last)));
            let entry = places.entry(name.clone()).or_default();
            entry.0.extend(std::iter::once(own).chain(call));
            // [R147-4] The outermost macro call of a body that a macro makes.
            entry
                .1
                .extend(span.call_bytes.as_ref().map(|(file, start, end)| (old, file.clone(), (*start, *end))));
        });
    places
        .into_iter()
        .map(|(name, (lines, calls))| (name, (lines.into_iter().collect(), calls.into_iter().collect())))
        .collect()
}

/// [R141-1] The pairs of the definitions that each old body names, by the name of the body after
/// the renames: each entry `OLD → NEW` of the rename map of the compare whose old path is a path
/// in the MIR text of the body. The compare of two bodies is a function of the two bodies and of
/// these pairs.
pub(super) fn body_names(prepared: &PreparedSets) -> BTreeMap<String, Vec<String>> {
    let mut names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (state, _) in prepared {
        let moved: Vec<(&String, &String)> = state.renames.iter().filter(|(old, new)| old != new).collect();
        for record in state.sides.before.get("n0").into_iter().flatten() {
            let name = state.renames.get(&record.name).unwrap_or(&record.name);
            let entries = moved
                .iter()
                .filter(|(old, _)| PathText(&record.text).names(old))
                .map(|(old, new)| format!("{old} → {new}"));
            names.entry(name.clone()).or_default().extend(entries);
        }
    }
    names.into_iter().map(|(name, list)| (name, list.into_iter().collect())).collect()
}

/// A MIR text.
struct PathText<'t>(&'t str);

impl PathText<'_> {
    /// True if the text has the path as a whole path: no character of a name is next to it.
    fn names(&self, path: &str) -> bool {
        let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        self.0.match_indices(path).any(|(at, _)| {
            let before = self.0[..at].chars().next_back();
            let after = self.0[at + path.len()..].chars().next();
            !part(before) && !part(after) && !self.0[..at].ends_with("::")
        })
    }
}

/// The place of each source body of a name with more than one (R61.14-1), and the one file of
/// the records of each name of `two_files` in the configuration of `state`.
pub(super) fn source_files<'a>(state: &'a SetState, two_files: &BTreeSet<String>) -> SourceFiles<'a> {
    // The place of each source body of a name with more than one (R61.14-1): the span
    // of its record in its file; the "after" records win, then the first place.
    let mut source_places: BTreeMap<(&str, &str), (String, usize)> = BTreeMap::new();
    // The one file of the records of each name of `two_files` in this configuration:
    // the "after" records win. `None`: the records of a tree are in two files.
    let mut one_file: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for levels in [&state.sides.after, &state.sides.before] {
        let records: Vec<&semilla_normal::BodyRecord> = levels.get("n0").into_iter().flatten().collect();
        let mut places: BTreeMap<(&str, &str), (String, usize)> = BTreeMap::new();
        let mut files: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (name, targets) in target_files(levels) {
            if two_files.contains(name) {
                files.insert(name, targets.into_values().collect());
            }
        }
        for record in &records {
            let Some(span) = &record.span else { continue };
            let place = (span.file.clone(), span.line_start);
            match places.get_mut(&(record.name.as_str(), span.file.as_str())) {
                Some(known) if place < *known => *known = place,
                Some(_) => {}
                None => {
                    places.insert((record.name.as_str(), span.file.as_str()), place);
                }
            }
        }
        for (key, place) in places {
            source_places.entry(key).or_insert(place);
        }
        for (name, files) in files {
            one_file
                .entry(name)
                .or_insert_with(|| if files.len() == 1 { files.first().copied() } else { None });
        }
    }
    (source_places, one_file)
}

/// The place of each source body by its name and file, and the one file of each name.
pub(super) type SourceFiles<'a> = (BTreeMap<(&'a str, &'a str), (String, usize)>, BTreeMap<&'a str, Option<&'a str>>);

/// The key of each comparison of one configuration.
pub(super) struct KeyOf<'a> {
    pub(super) source_places: &'a BTreeMap<(&'a str, &'a str), (String, usize)>,
    pub(super) one_file: &'a BTreeMap<&'a str, Option<&'a str>>,
    pub(super) two_files: &'a BTreeSet<String>,
    pub(super) many: &'a BTreeSet<String>,
    pub(super) own: &'a BTreeMap<String, (String, usize)>,
}

impl KeyOf<'_> {
    /// The key of a comparison: its name, and the place of its source body.
    fn key(&self, comparison: &semilla_normal::BodyComparison) -> BodyKey {
        let name = &comparison.name;
        if let Some(file) = &comparison.place {
            return (
                name.clone(),
                self.source_places
                    .get(&(name.as_str(), file.as_str()))
                    .cloned()
                    .or_else(|| Some((file.clone(), 0))),
            );
        }
        if self.two_files.contains(name) {
            // A comparison of a name with two source bodies that is not split: its
            // records are in one file in this configuration. Records in two files of
            // one tree with no split (records with no target) give no source body.
            let file = self.one_file.get(name.as_str()).copied().flatten();
            return (
                name.clone(),
                file.and_then(|file| self.source_places.get(&(name.as_str(), file)).cloned()),
            );
        }
        (name.clone(), if self.many.contains(name) { None } else { self.own.get(name).cloned() })
    }
}

/// The merged state of the comparisons over the configurations.
#[derive(Default)]
pub(super) struct Merged {
    pub(super) spans: BTreeMap<String, (String, usize)>,
    combined: BTreeMap<BodyKey, BodyStatus>,
    /// The configurations of each body: those that compile it, and those where it is not equal.
    compiled: BTreeMap<BodyKey, Vec<String>>,
    differs: BTreeMap<BodyKey, Vec<String>>,
    configs: BTreeMap<BodyKey, BTreeSet<String>>,
    /// The MIR elements that differ, over the configurations (design 40.3). `None`: a
    /// configuration has no element data for a changed body.
    elements: BTreeMap<BodyKey, Option<semilla_normal::elements::ElementDiff>>,
    /// The control flow graphs of each body, for each configuration (design 60).
    graphs: BTreeMap<BodyKey, Vec<semilla_verify::flow::GraphPair>>,
    ranges: BTreeMap<(String, (String, usize)), (usize, usize)>,
    /// [R139-1] [R147-4] The places and the macro calls of each body by its name (see
    /// [`body_places`]).
    places: BTreeMap<String, (Vec<Lines>, Vec<CallPlace>)>,
    /// [R141-1] The pairs of the definitions that each body names (see [`body_names`]).
    pub(super) names: BTreeMap<String, Vec<String>>,
    /// The keys of a name of `two_files` with no source file: no span (see `KeyOf::key`).
    no_file: BTreeSet<BodyKey>,
}

impl Merged {
    pub(super) fn new(ranges: BTreeMap<(String, (String, usize)), (usize, usize)>, places: BTreeMap<String, (Vec<Lines>, Vec<CallPlace>)>) -> Merged {
        Merged {
            ranges,
            places,
            ..Merged::default()
        }
    }

    /// Adds the comparisons of one configuration.
    pub(super) fn add_comparisons(&mut self, state: &SetState, keys: &KeyOf<'_>) {
        let name = state.config.name();
        // The N0 record of each name and target of each side (design 64, part D).
        let by_key = |levels: &'_ semilla_normal::Levels| -> std::collections::HashMap<(String, String), usize> {
            levels
                .get("n0")
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, record)| ((record.name.clone(), record.target.clone()), index))
                .collect()
        };
        let (before_keys, after_keys) = (by_key(&state.sides.before), by_key(&state.sides.after));
        let record_of = |levels: &'_ semilla_normal::Levels,
                         keys: &std::collections::HashMap<(String, String), usize>,
                         key: &Option<(String, String)>|
         -> Option<Vec<(String, String)>> {
            let index = *keys.get(key.as_ref()?)?;
            // Only the constant values: the rest of a record is large.
            Some(levels.get("n0")?.get(index)?.cv.clone())
        };
        // R73.2-1: the initial values of the statics with interior mutability.
        let statics_of = |levels: &'_ semilla_normal::Levels,
                          keys: &std::collections::HashMap<(String, String), usize>,
                          key: &Option<(String, String)>|
         -> Option<Vec<(String, String)>> {
            let index = *keys.get(key.as_ref()?)?;
            Some(levels.get("n0")?.get(index)?.sv.clone())
        };
        // [R128-9] The layouts that a record reads through code from outside the workspace.
        let layouts_of = |levels: &'_ semilla_normal::Levels,
                          keys: &std::collections::HashMap<(String, String), usize>,
                          key: &Option<(String, String)>|
         -> Option<Vec<semilla_normal::LayoutUse>> {
            let index = *keys.get(key.as_ref()?)?;
            Some(levels.get("n0")?.get(index)?.layouts.clone())
        };
        // [R128-10] The drop glue of the types of the workspace that a record can drop.
        let glue_of = |levels: &'_ semilla_normal::Levels,
                       keys: &std::collections::HashMap<(String, String), usize>,
                       key: &Option<(String, String)>|
         -> Option<Vec<semilla_normal::GlueUse>> {
            let index = *keys.get(key.as_ref()?)?;
            Some(levels.get("n0")?.get(index)?.glue.clone())
        };
        for comparison in state.comparisons.iter() {
            let key = keys.key(comparison);
            if key.1.is_none() && keys.two_files.contains(&key.0) {
                self.no_file.insert(key.clone());
            }
            if !comparison.graphs.is_empty() {
                self.graphs.entry(key.clone()).or_default().extend(comparison.graphs.iter().map(|pair| {
                    let consts = changed_consts(
                        record_of(&state.sides.before, &before_keys, &pair.old_key).as_ref(),
                        record_of(&state.sides.after, &after_keys, &pair.new_key).as_ref(),
                    );
                    let statics = changed_consts(
                        statics_of(&state.sides.before, &before_keys, &pair.old_key).as_ref(),
                        statics_of(&state.sides.after, &after_keys, &pair.new_key).as_ref(),
                    );
                    let layouts = changed_layouts(
                        layouts_of(&state.sides.before, &before_keys, &pair.old_key).as_ref(),
                        layouts_of(&state.sides.after, &after_keys, &pair.new_key).as_ref(),
                    );
                    let glue = changed_glue(
                        glue_of(&state.sides.before, &before_keys, &pair.old_key).as_ref(),
                        glue_of(&state.sides.after, &after_keys, &pair.new_key).as_ref(),
                    );
                    graph_pair(&name, pair, consts, statics, layouts, glue)
                }));
            }
            if !comparison.config.is_empty() {
                self.configs.entry(key.clone()).or_default().extend(comparison.config.iter().cloned());
            }
            let status = match comparison.status.clone() {
                semilla_normal::BodyStatus::Equal { level, proof } => BodyStatus::Equal { level, proof },
                semilla_normal::BodyStatus::Different { cfg_changed } => BodyStatus::Different { cfg_changed },
                semilla_normal::BodyStatus::BeforeOnly => BodyStatus::BeforeOnly,
                semilla_normal::BodyStatus::AfterOnly => BodyStatus::AfterOnly,
            };
            let found = match &status {
                BodyStatus::Equal { .. } => Some(semilla_normal::elements::ElementDiff::default()),
                BodyStatus::Different { .. } => comparison.elements.clone(),
                _ => None,
            };
            let entry = self
                .elements
                .entry(key.clone())
                .or_insert_with(|| Some(semilla_normal::elements::ElementDiff::default()));
            match (entry.as_mut(), found) {
                (Some(known), Some(found)) => known.merge(found),
                _ => *entry = None,
            }
            self.compiled.entry(key.clone()).or_default().push(name.clone());
            if !matches!(status, BodyStatus::Equal { .. }) {
                self.differs.entry(key.clone()).or_default().push(name.clone());
            }
            let merged = match self.combined.remove(&key) {
                Some(old) => combine(old, status),
                None => status,
            };
            self.combined.insert(key, merged);
        }
    }

    /// The comparisons for the verifier: one comparison for each body key.
    pub(super) fn into_comparisons(mut self) -> Vec<BodyComparison> {
        self.combined
            .into_iter()
            .map(|(key, status)| {
                // The output names the configurations if the body is equal in one or more of
                // them, and not equal in one or more (batch 5u, part A). The combined status is
                // not `Equal`, so the note cannot make a fact neutral.
                let all = self.compiled.remove(&key).unwrap_or_default();
                let differs_in = self.differs.remove(&key).filter(|list| list.len() < all.len()).unwrap_or_default();
                let equal_in = if differs_in.is_empty() {
                    Vec::new()
                } else {
                    all.into_iter().filter(|config| !differs_in.contains(config)).collect()
                };
                let config = self.configs.remove(&key).into_iter().flatten().collect();
                let found = self
                    .elements
                    .remove(&key)
                    .flatten()
                    .filter(|_| matches!(status, BodyStatus::Different { .. }))
                    .map(mir_diff);
                let graphs = self.graphs.remove(&key).unwrap_or_default();
                // A name with two source bodies gets no span by its name only (R61.16-1): the span
                // of the name can be the span of the other body.
                let by_name = !self.no_file.contains(&key);
                let (name, place) = key;
                let span = place.or_else(|| self.spans.get(&name).filter(|_| by_name).cloned());
                let range = span.as_ref().and_then(|span| self.ranges.get(&(name.clone(), span.clone())).copied());
                let (places, calls) = self.places.get(&name).cloned().unwrap_or_default();
                BodyComparison {
                    names: self.names.get(&name).cloned().unwrap_or_default(),
                    places,
                    calls,
                    graphs,
                    span,
                    status,
                    config,
                    differs_in,
                    equal_in,
                    stopped: Vec::new(),
                    name,
                    range,
                    elements: found,
                }
            })
            .collect()
    }
}
