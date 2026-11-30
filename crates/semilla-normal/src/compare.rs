//! The parts of `compare_with`: the two sides after the rename maps, and the comparison of
//! each body name.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BodyComparison, BodyStatus, Levels, Marks, Only, Side, element_diff, generic_renames, graph_pairs, is_child, ladder, lifetime_names, param_names,
    source_bodies, usable_renames,
};

/// The two sides of a comparison after the rename maps, and true when the records name their
/// target.
pub(crate) fn sides(
    before: &Levels,
    after: &Levels,
    renames: &BTreeMap<String, String>,
    before_marks: &Marks,
    after_marks: &Marks,
) -> (Side, Side, bool) {
    // The names of the impl items that lost or got a lifetime (design 37.2).
    let lifetime_renames = lifetime_names(before, after, before_marks);
    let (before, before_marks) = lifetime_renames
        .as_ref()
        .map_or((before, before_marks), |(levels, marks)| (levels, marks));
    let mut rename_pairs = usable_renames(before, renames);
    // The generic parameters of a renamed impl item that got new names (design 38.10).
    let params = param_names(before, after, &rename_pairs, before_marks);
    let (before, before_marks) = params.as_ref().map_or((before, before_marks), |(levels, marks)| (levels, marks));
    let generic = generic_renames(before, after, &rename_pairs, renames);
    // [R104.2-1] An exact pair replaces the plain pair with the same key.
    rename_pairs.retain(|(key, _)| !generic.iter().any(|(other, _)| other == key));
    rename_pairs.extend(generic);
    // The records of the driver in wrapper mode name their target. Old records (and the command
    // mode) do not, and then all records of a name form one set.
    let use_targets = [before, after]
        .iter()
        .all(|levels| levels.values().flatten().all(|record| !record.target.is_empty()));
    let mut before = Side::new(before, &rename_pairs, use_targets, before_marks);
    let mut after = Side::new(after, &[], use_targets, after_marks);
    before.link(&mut after);
    (before, after, use_targets)
}

/// The comparison of the body names of two sides, with the results in the order of the calls.
pub(crate) struct Compare<'a> {
    pub(crate) before: &'a Side,
    pub(crate) after: &'a Side,
    pub(crate) use_targets: bool,
    /// The names that the step declares as added.
    pub(crate) added: &'a [String],
    pub(crate) results: Vec<BodyComparison>,
}

impl Compare<'_> {
    /// True when the step declares the name, or a parent of the name, as added.
    pub(crate) fn declared(&self, name: &str) -> bool {
        self.added.iter().any(|new| name == new || is_child(name, new))
    }

    /// A body that gets no proof: equal only with the same N0 text, raw or after the rename map.
    fn stopped(&self, name: &str, status: BodyStatus) -> BodyStatus {
        match &status {
            BodyStatus::Equal { level, proof } if self.before.stop.contains(name) || self.after.stop.contains(name) => {
                let same_text = level == "n0" || (level == "n1" && proof.iter().all(|step| step == "rename-map"));
                if same_text {
                    status
                } else {
                    BodyStatus::Different { cfg_changed: true }
                }
            }
            _ => status,
        }
    }

    /// The configurations of a name on the two sides, sorted and with no repeat.
    fn config(&self, name: &str) -> Vec<String> {
        let sides = [self.before.config.get(name), self.after.config.get(name)];
        sides
            .into_iter()
            .flatten()
            .flatten()
            .cloned()
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect()
    }

    /// A name with more than one source body: one comparison for each source body (R61.14-1).
    /// False when the name has no source bodies.
    pub(crate) fn split(&mut self, name: &str, original: &str) -> bool {
        let (before, after) = (self.before, self.after);
        let bodies = if self.use_targets {
            source_bodies(before, after, name)
        } else {
            Vec::new()
        };
        let declared = self.declared(name);
        for (file, targets) in &bodies {
            let (old, new) = (Only::new(before, name, targets), Only::new(after, name, targets));
            let place = Some(file.clone());
            let (old_group, new_group) = (old.groups.get("n0"), new.groups.get("n0"));
            match (old_group.is_some(), new_group.is_some()) {
                (true, true) => {
                    let status = self.stopped(name, ladder(&old, &new, name));
                    let elements = if matches!(status, BodyStatus::Different { .. }) {
                        element_diff(&old, &new, name)
                    } else {
                        None
                    };
                    let graphs = graph_pairs(old_group, new_group, [original, name]);
                    let config = self.config(name);
                    self.results.push(BodyComparison {
                        name: name.to_owned(),
                        status,
                        config,
                        elements,
                        graphs,
                        place,
                    });
                }
                (true, false) => {
                    let graphs = graph_pairs(old_group, None, [original, name]);
                    let config = self.config(name);
                    self.results.push(BodyComparison {
                        name: original.to_owned(),
                        status: BodyStatus::BeforeOnly,
                        config,
                        elements: None,
                        graphs,
                        place,
                    });
                }
                (false, true) if !declared => {
                    let graphs = graph_pairs(None, new_group, [name, name]);
                    let config = self.config(name);
                    self.results.push(BodyComparison {
                        name: name.to_owned(),
                        status: BodyStatus::AfterOnly,
                        config,
                        elements: None,
                        graphs,
                        place,
                    });
                }
                _ => {}
            }
        }
        !bodies.is_empty()
    }

    /// The comparison of a name of the old side with one body: a body of the old side only, or
    /// the ladder of the two bodies.
    pub(crate) fn old_body(&mut self, name: &str, original: &str) {
        let (before, after) = (self.before, self.after);
        if !after.names.contains_key(name) {
            let graphs = graph_pairs(before.group("n0", name), None, [original, name]);
            let config = self.config(name);
            self.results.push(BodyComparison {
                name: original.to_owned(),
                status: BodyStatus::BeforeOnly,
                config,
                elements: None,
                graphs,
                place: None,
            });
            return;
        }
        let status = self.stopped(name, ladder(before, after, name));
        let elements = if matches!(status, BodyStatus::Different { .. }) {
            element_diff(before, after, name)
        } else {
            None
        };
        let graphs = graph_pairs(before.group("n0", name), after.group("n0", name), [original, name]);
        let config = self.config(name);
        self.results.push(BodyComparison {
            name: name.to_owned(),
            status,
            config,
            elements,
            graphs,
            place: None,
        });
    }

    /// The comparison of a name of the new side only, with one body.
    pub(crate) fn new_body(&mut self, name: &str) {
        let graphs = graph_pairs(None, self.after.group("n0", name), [name, name]);
        let config = self.config(name);
        self.results.push(BodyComparison {
            name: name.to_owned(),
            status: BodyStatus::AfterOnly,
            config,
            elements: None,
            graphs,
            place: None,
        });
    }
}
