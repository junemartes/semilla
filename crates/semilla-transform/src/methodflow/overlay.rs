//! Pair graph nodes using the checked token images. Without a carried
//! token, only one old and one new operation of the same intent
//! statements can pair. All remaining nodes retain just their own side.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::methodflow::{MethodEdge, MethodGraph, MethodNode};
use semilla_core::view::Status::{self, Added, Changed, Removed, Same};

use super::{Graph, Method, Owners, Point};

impl Graph {
    pub(super) fn overlay(map: &super::Map, old: Option<&Method<'_>>, new: Option<&Method<'_>>, include_unpaired: bool) -> Option<MethodGraph> {
        let owners: Owners = old.iter().chain(&new).flat_map(|m| m.owners.iter().copied()).collect();
        if owners.is_empty() && !include_unpaired {
            return None;
        }
        let left = old.map_or_default(Self::build);
        let right = new.map_or_default(Self::build);
        let pairs = match (old, new) {
            (Some(before), Some(after)) => left.align(&right, map, before, after),
            _ => BTreeMap::new(),
        };
        let mut nodes: Vec<_> = left
            .nodes
            .iter()
            .enumerate()
            .map(|(i, point)| {
                let other = pairs.get(&i).map(|j| &right.nodes[*j]);
                let mut node = Self::merge(Some(point), other);
                if node.status == Changed
                    && let (Some(a), Some(b), Some(next), Some(left), Some(right)) = (old, new, other, &mut node.old, &mut node.new)
                {
                    a.highlight(point, left);
                    b.highlight(next, right);
                }
                node
            })
            .collect();
        let mut ids: BTreeMap<_, _> = pairs.iter().map(|(&i, &j)| (j, i)).collect();
        right.nodes.iter().enumerate().for_each(|(j, point)| {
            ids.entry(j).or_insert_with(|| {
                let id = nodes.len();
                nodes.push(Self::merge(None, Some(point)));
                id
            });
        });
        // Old indices already match the overlay. A new child can appear
        // before its parent, so remap parents after all indices are known.
        for enclosing in nodes.iter_mut().filter_map(|node| node.new.as_mut()?.enclosing.as_mut()) {
            enclosing.parent = ids[&enclosing.parent];
        }
        let edges = Self::routes(&left, &right, &ids, &nodes);
        Some(MethodGraph {
            old: old.map(|method| method.site.clone()),
            new: new.map(|method| method.site.clone()),
            statements: owners.into_iter().collect(),
            nodes,
            edges,
        })
    }

    fn align(&self, right: &Self, map: &super::Map, old: &Method<'_>, new: &Method<'_>) -> BTreeMap<usize, usize> {
        // Entry and exit are the boundaries of the paired method.
        let mut pairs = BTreeMap::from([(0, 0), (1, 1)]);
        let mut taken = BTreeSet::from([0, 1]);
        let dest: BTreeMap<_, _> = right
            .nodes
            .iter()
            .enumerate()
            .flat_map(|(j, point)| point.spans.iter().flat_map(move |&(lo, hi)| (lo..hi).map(move |token| (token, j))))
            .collect();
        let mut votes = BTreeMap::new();
        let images = &map.images[old.file].0;
        self.nodes.iter().enumerate().for_each(|(i, point)| {
            point
                .spans
                .iter()
                .flat_map(|&(lo, hi)| lo..hi)
                .filter_map(|token| {
                    let (file, index) = images[token].as_ref()?;
                    if file != new.file {
                        return None;
                    }
                    let &j = dest.get(index)?;
                    let anchored = point.spans[0].0 == token && right.nodes[j].spans[0].0 == *index;
                    Some((j, anchored))
                })
                .for_each(|(j, anchored)| {
                    let score = votes.entry((i, j)).or_insert((false, 0usize));
                    score.0 |= anchored;
                    score.1 += 1;
                });
        });
        let mut ranked: Vec<_> = votes.into_iter().collect();
        ranked.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
        let mut paired = taken.clone();
        pairs.extend(ranked.into_iter().filter_map(|((i, j), _)| {
            if paired.contains(&i) || !taken.insert(j) {
                return None;
            }
            paired.insert(i);
            Some((i, j))
        }));
        // A broad replacement can wrap an unchanged operation in a
        // new guard. Recover unique identical calls before substitutions.
        self.unique_replacements(right, &mut pairs, true);
        self.unique_replacements(right, &mut pairs, false);
        pairs
    }

    fn unique_replacements(&self, right: &Self, pairs: &mut BTreeMap<usize, usize>, exact: bool) {
        let unmatched = |graph: &Self, used: &BTreeSet<usize>| {
            let mut candidates = BTreeMap::new();
            graph
                .nodes
                .iter()
                .enumerate()
                .filter(|(index, point)| !used.contains(index) && !point.owners.is_empty())
                .for_each(|(id, point)| {
                    candidates
                        .entry((point.owners.clone(), exact.then(|| point.label.text.trim_end_matches('?').to_string())))
                        .and_modify(|candidate| *candidate = None)
                        .or_insert(Some(id));
                });
            candidates
        };
        let left = unmatched(self, &pairs.keys().copied().collect());
        let next = unmatched(right, &pairs.values().copied().collect());
        pairs.extend(left.into_iter().filter_map(|(key, id)| {
            let (i, j) = (id?, (*next.get(&key)?)?);
            let (a, b) = (&self.nodes[i].label, &right.nodes[j].label);
            // Adding ? makes an ordinary call a decision at the same site.
            (exact || a.kind == b.kind).then_some((i, j))
        }));
    }

    fn merge(old: Option<&Point>, new: Option<&Point>) -> MethodNode {
        let status = match (old, new) {
            (Some(a), Some(b)) if a.label.text == b.label.text && a.label.kind == b.label.kind => Same,
            (Some(_), Some(_)) => Changed,
            (None, _) => Added,
            (_, None) => Removed,
        };
        let owners: Owners = old.iter().chain(&new).flat_map(|point| point.owners.iter().copied()).collect();
        MethodNode {
            old: old.map(|point| point.label.clone()),
            new: new.map(|point| point.label.clone()),
            status,
            statements: owners.into_iter().collect(),
        }
    }

    fn routes(left: &Self, right: &Self, ids: &BTreeMap<usize, usize>, nodes: &[MethodNode]) -> Vec<MethodEdge> {
        let mut routes = BTreeMap::new();
        for &(from, to, label) in &left.edges {
            routes.entry((from, to)).or_insert_with(Routes::default).old.insert(label);
        }
        for &(from, to, label) in &right.edges {
            routes.entry((ids[&from], ids[&to])).or_insert_with(Routes::default).new.insert(label);
        }
        let mut edges = routes
            .into_iter()
            .flat_map(|((from, to), routes)| routes.join(from, to, nodes))
            .collect::<Vec<_>>();
        // A bypass of a removed operation belongs to the removal, even
        // when a different step also edits the following statement. Follow
        // each branch label separately at a fork.
        let mut writers = BTreeMap::<_, Owners>::new();
        for edge in edges.iter().filter(|edge| edge.status != Same) {
            writers
                .entry((edge.from, edge.old.clone().or_else(|| edge.new.clone())))
                .or_default()
                .extend(&edge.statements);
        }
        edges
            .iter_mut()
            .filter(|edge| edge.status != Same && edge.statements.is_empty())
            .for_each(|edge| {
                let key = (edge.from, edge.old.clone().or_else(|| edge.new.clone()));
                edge.statements.extend(&writers[&key]);
                if edge.statements.is_empty() {
                    edge.statements.clone_from(&nodes[edge.from].statements);
                }
            });
        edges
    }
}

#[derive(Default)]
struct Routes {
    old: BTreeSet<&'static str>,
    new: BTreeSet<&'static str>,
}

impl Routes {
    fn join(self, from: usize, to: usize, nodes: &[MethodNode]) -> Vec<MethodEdge> {
        let mut edges = Vec::new();
        let mut add = |status: Status, old: Option<&str>, new: Option<&str>| {
            let endpoints = [&nodes[from], &nodes[to]];
            let owners: Owners = endpoints
                .iter()
                .filter(|node| status != Same && (node.status == status))
                .flat_map(|node| &node.statements)
                .copied()
                .collect();
            edges.push(MethodEdge {
                from,
                to,
                old: old.map(str::to_string),
                new: new.map(str::to_string),
                status,
                statements: owners.into_iter().collect(),
            });
        };
        for label in self.old.intersection(&self.new) {
            add(Same, Some(label), Some(label));
        }
        let old: Vec<_> = self.old.difference(&self.new).copied().collect();
        let new: Vec<_> = self.new.difference(&self.old).copied().collect();
        if let ([a], [b]) = (old.as_slice(), new.as_slice()) {
            add(Changed, Some(a), Some(b));
            return edges;
        }
        for label in old {
            add(Removed, Some(label), None);
        }
        for label in new {
            add(Added, None, Some(label));
        }
        edges
    }
}
