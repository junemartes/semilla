//! The pairs of the graphs of a body on the two sides, by target (design 60).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Group, graph, target_stem};

/// The graphs of a group, by target.
type Graphs = BTreeMap<String, Vec<Option<Arc<graph::RecordGraph>>>>;

/// A pair of targets. A side is `None` if the target has no partner.
type TargetPair<'g> = (Option<&'g String>, Option<&'g String>);

/// The texts of a target with no texts.
static NO_TEXTS: BTreeSet<String> = BTreeSet::new();

/// The graphs of a body on the two sides (design 60), for each pair of targets. The targets
/// pair as in [`super::element_diff`]. A target with no partner gives a pair with one side. A
/// target with more than one record takes the graph of its first record.
///
/// R61.16-2: no pair depends on the order of the targets (the hash in a target name depends
/// on the folders of the build). The pairs are in the order of the target names without the
/// hash, then of the texts. Two targets of one name without the hash on one side pair by the
/// build settings of their units, else only if the texts of each side are equal; else the name
/// gives one pair that is not compared.
pub(super) fn graph_pairs(old: Option<&Group>, new: Option<&Group>, names: [&str; 2]) -> Vec<graph::GraphPair> {
    let first = |group: Option<&Group>, target: &String| -> Option<Arc<graph::RecordGraph>> { group?.graphs.get(target)?.first()?.clone() };
    let empty = BTreeMap::new();
    let (a, b) = (old.map_or(&empty, |group| &group.graphs), new.map_or(&empty, |group| &group.graphs));
    // `None` in a pair of targets: a pair that is not compared.
    let mut pairs: Vec<Option<TargetPair>> = Vec::new();
    let mut open: Vec<(bool, bool)> = Vec::new();
    if a.keys().eq(b.keys()) {
        pairs.extend(a.keys().zip(b.keys()).map(|(x, y)| Some((Some(x), Some(y)))));
    } else if a.len() == 1 && b.len() == 1 {
        pairs.push(Some((a.keys().next(), b.keys().next())));
    } else {
        Sides { old, new }.stem_pairs(a, b, &mut pairs, &mut open);
    }
    let mut found: Vec<TargetPair> = pairs.iter().flatten().copied().collect();
    found.sort_by(|(a, b), (c, d)| {
        let stems = |x: Option<&String>, y: Option<&String>| {
            (
                x.map(|target| target_stem(target).to_string()),
                y.map(|target| target_stem(target).to_string()),
            )
        };
        stems(*a, *b)
            .cmp(&stems(*c, *d))
            .then_with(|| (texts(old, *a), texts(new, *b)).cmp(&(texts(old, *c), texts(new, *d))))
    });
    let mut out: Vec<graph::GraphPair> = found
        .into_iter()
        .map(|(left, right)| graph::GraphPair {
            old_body: left.is_some(),
            new_body: right.is_some(),
            old: left.and_then(|target| first(old, target)),
            new: right.and_then(|target| first(new, target)),
            old_key: left.map(|target| (names[0].to_string(), target.clone())),
            new_key: right.map(|target| (names[1].to_string(), target.clone())),
            not_compared: false,
        })
        .collect();
    out.extend(open.into_iter().map(|(old_body, new_body)| graph::GraphPair {
        old_body,
        new_body,
        not_compared: true,
        ..graph::GraphPair::default()
    }));
    out
}

/// The texts of a target of a group, or no texts.
fn texts<'g>(group: Option<&'g Group>, target: Option<&String>) -> &'g BTreeSet<String> {
    target.and_then(|target| group?.texts.get(target)).unwrap_or(&NO_TEXTS)
}

/// The targets of each name without the hash.
fn stems(map: &Graphs) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for target in map.keys() {
        found.entry(target_stem(target).to_string()).or_default().push(target.clone());
    }
    found
}

/// The groups of the two sides.
struct Sides<'g> {
    old: Option<&'g Group>,
    new: Option<&'g Group>,
}

impl<'g> Sides<'g> {
    /// The pairs of the targets with different names: the targets pair by their names without
    /// the hash.
    fn stem_pairs(&self, a: &'g Graphs, b: &'g Graphs, pairs: &mut Vec<Option<TargetPair<'g>>>, open: &mut Vec<(bool, bool)>) {
        let (x, y) = (stems(a), stems(b));
        let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
        for key in keys {
            let left: Vec<&String> = x
                .get(key)
                .into_iter()
                .flatten()
                .filter_map(|target| a.get_key_value(target).map(|(target, _)| target))
                .collect();
            let right: Vec<&String> = y
                .get(key)
                .into_iter()
                .flatten()
                .filter_map(|target| b.get_key_value(target).map(|(target, _)| target))
                .collect();
            if left.len() <= 1 && right.len() <= 1 {
                pairs.push(Some((left.first().copied(), right.first().copied())));
                continue;
            }
            self.same_stem_pairs(&left, &right, pairs, open);
        }
    }

    /// Two targets of one name without the hash. A side with no target: no choice, a pair with
    /// one side for each target. Else the targets pair by the build settings of their units (a
    /// library with `panic="unwind"` and with `panic="abort"`), if each side has the same
    /// distinct settings; else only if each target of a side has the same texts, so that each
    /// pair has the same content.
    fn same_stem_pairs(&self, left: &[&'g String], right: &[&'g String], pairs: &mut Vec<Option<TargetPair<'g>>>, open: &mut Vec<(bool, bool)>) {
        if left.is_empty() || right.is_empty() {
            pairs.extend(
                left.iter()
                    .map(|x| Some((Some(*x), None)))
                    .chain(right.iter().map(|y| Some((None, Some(*y))))),
            );
            return;
        }
        if let (Some(x), Some(y)) = (settings(self.old, left), settings(self.new, right))
            && x.keys().eq(y.keys())
        {
            for (unit, target) in &x {
                let left = left.iter().copied().find(|found| *found == target);
                let right = y.get(unit).and_then(|target| right.iter().copied().find(|found| *found == target));
                pairs.push(Some((left, right)));
            }
        } else if left.len() == right.len() && one_text(self.old, left) && one_text(self.new, right) {
            pairs.extend(left.iter().zip(right).map(|(x, y)| Some((Some(*x), Some(*y)))));
        } else {
            pairs.push(None);
            open.push((!left.is_empty(), !right.is_empty()));
        }
    }
}

/// The target of each build setting of the units of the targets, if each target has a distinct
/// setting that is not empty.
fn settings(group: Option<&Group>, list: &[&String]) -> Option<BTreeMap<String, String>> {
    let map: BTreeMap<String, String> = list
        .iter()
        .filter_map(|target| Some((group?.units.get(*target)?.clone(), (*target).clone())))
        .collect();
    (map.len() == list.len() && !map.contains_key("")).then_some(map)
}

/// True if each target of the list has the same texts.
fn one_text(group: Option<&Group>, list: &[&String]) -> bool {
    list.windows(2).all(|two| texts(group, Some(two[0])) == texts(group, Some(two[1])))
}
