//! The bodies of the step for the graph compare (`works`): the root bodies, and the pairs of
//! the nested bodies of each root body by the one matcher.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::matcher::{Key, Ladder, Thing};
use semilla_syntax::{NodePair, Workspace};

use super::{
    FlowGraph, FlowSide, GraphPair, Lines, NESTED_THRESHOLD, NestedSide, Work, body_tables, edit_in_body, nested_kind, nested_names, no_body_node,
    same_shape, short_source, source_text,
};
use crate::MirPlace;

/// The bodies of the step for the graph compare (R60.3-9 before batch 11d, now R72.1-1, part f).
/// A nested body (a closure, a coroutine, a constant block, a nested function: a body whose name
/// has the name of a body of the same item first) pairs by the one matcher, not by its number:
/// the identity is the smallest node pair of the tree compare that holds the node of the body;
/// then an equal source text and graph; then the best similarity of the source texts; the other
/// bodies are added or removed.
///
/// The old texts of each graph get the new names of the nested bodies (a closure type in a
/// generic argument), and an old nested body with no pair gets a name that no new text has.
pub(super) fn works(
    outcome: &crate::StepOutcome,
    index: &crate::checks::BodyIndex,
    map: &mut crate::mirmap::MirMap,
    lines: &mut Lines,
    sides: [&Workspace; 2],
    reverse: &BTreeMap<&String, &String>,
) -> Vec<Work> {
    let bodies: Vec<&crate::BodyComparison> = outcome.bodies.iter().filter(|body| !body.graphs.is_empty()).collect();
    let items: Vec<Option<String>> = bodies.iter().map(|body| index.item_of(body)).collect();
    let set = BodySet {
        outcome,
        sides,
        reverse,
        bodies,
        items,
    };
    let root = set.roots();
    let mut out = WorksOut::default();
    for (at, body) in set.bodies.iter().enumerate() {
        if root[at].is_none() {
            out.works.push(Work {
                name: body.name.clone(),
                shown: body.name.clone(),
                place: body_place(body),
                status: body.status.clone(),
                item: set.items[at].clone(),
                graphs: body.graphs.clone(),
                tables: body_tables(body),
            });
        }
    }
    // The nested bodies of each root body.
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, found) in root.iter().enumerate() {
        if let Some(found) = found {
            groups.entry(*found).or_default().push(at);
        }
    }
    for (top, members) in groups {
        set.group_works(top, &members, map, lines, &mut out);
    }
    out.finish()
}

/// The place of a body in the output: `src/lib.rs:12`.
fn body_place(body: &crate::BodyComparison) -> String {
    body.span
        .as_ref()
        .map_or_else(|| "no place".to_string(), |(file, line)| format!("{file}:{line}"))
}

/// The place of a nested body in the output: `src/lib.rs:12`, or `src/lib.rs:-12` on the old side.
fn place_text(lines: &mut Lines, side: usize, place: Option<&MirPlace>) -> Option<String> {
    place
        .and_then(|place| lines.span(side, place))
        .map(|(file, start, _)| format!("{file}:{}{start}", if side == 0 { "-" } else { "" }))
}

/// The bodies of the step with a graph, the item of each body, and the inputs of the pairs.
struct BodySet<'o, 'r> {
    outcome: &'o crate::StepOutcome,
    sides: [&'o Workspace; 2],
    reverse: &'r BTreeMap<&'r String, &'r String>,
    bodies: Vec<&'o crate::BodyComparison>,
    items: Vec<Option<String>>,
}

/// The works of the step, and the new names of the old nested bodies.
#[derive(Default)]
struct WorksOut {
    works: Vec<Work>,
    /// The new name of each old nested body that pairs with a body of a different name.
    names: BTreeMap<String, String>,
    new_names: BTreeSet<String>,
    unpaired_old: Vec<String>,
}

/// The nested bodies of one root body on the two sides, with their pairs.
struct NestedGroup {
    item: Option<String>,
    lists: [Vec<NestedSide>; 2],
    /// The partner of each body on each side.
    partner: [Vec<Option<usize>>; 2],
    /// The weak key of the pair of each new body.
    weak: Vec<Option<Key>>,
}

impl BodySet<'_, '_> {
    /// The parent of a body: the longest name of a body of the same item that is a first part
    /// of its name.
    fn parent(&self, by_name: &BTreeMap<&str, usize>, at: usize) -> Option<usize> {
        let name = &self.bodies[at].name;
        let mut end = name.len();
        while let Some(cut) = name[..end].rfind("::") {
            if let Some(&other) = by_name.get(&name[..cut])
                && self.items[other].is_some()
                && self.items[other] == self.items[at]
            {
                return Some(other);
            }
            end = cut;
        }
        None
    }

    /// The root body of each nested body. `None`: a root body.
    fn roots(&self) -> Vec<Option<usize>> {
        let by_name: BTreeMap<&str, usize> = self.bodies.iter().enumerate().map(|(at, body)| (body.name.as_str(), at)).collect();
        let mut root: Vec<Option<usize>> = vec![None; self.bodies.len()];
        for (at, slot) in root.iter_mut().enumerate() {
            let mut current = at;
            let mut depth = 0;
            while let Some(up) = self.parent(&by_name, current) {
                current = up;
                depth += 1;
                if depth > self.bodies.len() {
                    break;
                }
            }
            if current != at {
                *slot = Some(current);
            }
        }
        root
    }

    /// The works of the nested bodies of one root body.
    fn group_works(&self, top: usize, members: &[usize], map: &mut crate::mirmap::MirMap, lines: &mut Lines, out: &mut WorksOut) {
        let empty: Vec<NodePair> = Vec::new();
        let item = self.items[top].clone();
        let old_item = item
            .as_ref()
            .map(|item| self.reverse.get(item).map_or_else(|| item.clone(), |old| (*old).clone()));
        let pairs = old_item
            .as_ref()
            .and_then(|old| self.outcome.node_pairs.get(old))
            .map_or(&empty[..], Vec::as_slice);
        let edit = match (&item, &old_item) {
            (Some(item), Some(old)) => edit_in_body(&self.outcome.edits, item, old, self.sides),
            _ => true,
        };
        let lists = self.nested_sides(members, map);
        let no_node = match (&item, &old_item) {
            (Some(item), Some(old)) => no_body_node(item, old, self.sides),
            _ => false,
        };
        let one_identity = pairs.is_empty() && (!edit || no_node);
        let (partner, weak) = self.pair_nested(&lists, pairs, one_identity);
        let group = NestedGroup { item, lists, partner, weak };
        self.push_new_works(&group, lines, out);
        self.push_old_works(&group, lines, out);
    }

    /// The two sides of each nested body, in the order of their places.
    fn nested_sides(&self, members: &[usize], map: &mut crate::mirmap::MirMap) -> [Vec<NestedSide>; 2] {
        let mut lists: [Vec<NestedSide>; 2] = [Vec::new(), Vec::new()];
        for &member in members {
            for side in 0..2 {
                let found: Vec<(String, FlowSide)> = self.bodies[member]
                    .graphs
                    .iter()
                    .map(|pair| (pair.config.clone(), if side == 0 { pair.old.clone() } else { pair.new.clone() }))
                    .filter(|(_, found)| !matches!(found, FlowSide::NoBody))
                    .collect();
                if found.is_empty() {
                    continue;
                }
                let place = found.iter().find_map(|(_, found)| match found {
                    FlowSide::Graph(graph) => graph.points.first().and_then(|point| point.place().cloned()),
                    _ => None,
                });
                let node = place.as_ref().and_then(|place| map.node(side, place));
                let source = place.as_ref().and_then(|place| source_text(self.sides[side], place)).unwrap_or_default();
                lists[side].push(NestedSide {
                    body: member,
                    sides: found,
                    place,
                    node: node.as_ref().map(|node| node.start),
                    end: node.as_ref().map(|node| node.end),
                    source,
                    kind: nested_kind(&self.bodies[member].name),
                });
            }
        }
        for list in &mut lists {
            list.sort_by(|a, b| a.place.cmp(&b.place).then(a.body.cmp(&b.body)));
        }
        lists
    }

    /// R72.1-1 (part f): the nested bodies pair by the one matcher. The identity: a body with
    /// no place on the two sides (a record with no graph) keeps its name: Semilla has no node
    /// for it; else the smallest node pair of the tree compare that holds the node of the body
    /// (the definition of the body in its item); an item with no edit in its body and no node
    /// pair (a moved item), or with no body node (a `const`, a `static`: R71.2-1), is one
    /// identity. Then an equal source text and an equal graph, then the best similarity of the
    /// source texts, then the source order.
    fn pair_nested(&self, lists: &[Vec<NestedSide>; 2], pairs: &[NodePair], one_identity: bool) -> ([Vec<Option<usize>>; 2], Vec<Option<Key>>) {
        let thing = |side: usize, found: &NestedSide| -> Thing {
            let identity = if found.place.is_none() {
                Some(format!("name\u{0}{}", self.bodies[found.body].name))
            } else if let Some(pair) = found.holder(side, pairs) {
                Some(format!("holder\u{0}{pair}"))
            } else {
                one_identity.then(|| "item".to_string())
            };
            let shape = found.first_graph().filter(|graph| !graph.coroutine).map(|graph| {
                format!(
                    "{:?}",
                    (
                        graph
                            .points
                            .iter()
                            .map(|point| (point.kind.clone(), point.text.clone()))
                            .collect::<Vec<_>>(),
                        graph.arrows
                    )
                )
            });
            let content = (!found.source.is_empty()).then(|| format!("{}\u{0}{:?}", found.source, shape));
            Thing {
                group: found.kind.clone(),
                identity,
                content,
            }
        };
        let things: [Vec<Thing>; 2] = [
            lists[0].iter().map(|found| thing(0, found)).collect(),
            lists[1].iter().map(|found| thing(1, found)).collect(),
        ];
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|word| !word.is_empty())
                .map(str::to_string)
                .collect()
        };
        let source_words: [Vec<Vec<String>>; 2] = [
            lists[0].iter().map(|found| words(&found.source)).collect(),
            lists[1].iter().map(|found| words(&found.source)).collect(),
        ];
        let similarity = |a: usize, b: usize| {
            if lists[0][a].source.is_empty() || lists[1][b].source.is_empty() {
                0.0
            } else {
                semilla_core::matcher::token_similarity(&source_words[0][a], &source_words[1][b])
            }
        };
        let ladder = Ladder {
            similarity: &similarity,
            threshold: NESTED_THRESHOLD,
            in_order: semilla_core::matcher::ListOrder,
        };
        let mut partner: [Vec<Option<usize>>; 2] = [vec![None; lists[0].len()], vec![None; lists[1].len()]];
        let mut weak: Vec<Option<Key>> = vec![None; lists[1].len()];
        for pair in semilla_core::matcher::pair(&things[0], &things[1], &ladder) {
            partner[0][pair.old] = Some(pair.new);
            partner[1][pair.new] = Some(pair.old);
            weak[pair.new] = pair.key.weak().then_some(pair.key);
        }
        (partner, weak)
    }

    /// The name and the place of a nested body in the output.
    fn shown(&self, lines: &mut Lines, side: usize, found: &NestedSide) -> (String, String) {
        let name = &self.bodies[found.body].name;
        let shown = if found.source.is_empty() {
            name.clone()
        } else {
            format!("{name} {}", short_source(&found.source))
        };
        (
            shown,
            place_text(lines, side, found.place.as_ref()).unwrap_or_else(|| body_place(self.bodies[found.body])),
        )
    }

    /// The works of the new nested bodies of a group, each with its old partner.
    fn push_new_works(&self, group: &NestedGroup, lines: &mut Lines, out: &mut WorksOut) {
        let bodies = &self.bodies;
        for (b, found) in group.lists[1].iter().enumerate() {
            out.new_names.insert(bodies[found.body].name.clone());
            let old = group.partner[1][b].map(|a| &group.lists[0][a]);
            let (mut shown, place) = self.shown(lines, 1, found);
            // R72.1-3: a pair by a weak key says so.
            if let Some(key) = group.weak[b] {
                let _ = write!(shown, " ({})", key.words());
            }
            let name = bodies[found.body].name.clone();
            // A pair by the name keeps the status of the MIR compare; a different pair has no
            // proof of an equal MIR text.
            let status = match old {
                Some(old) if old.body == found.body => bodies[found.body].status.clone(),
                Some(_) => crate::BodyStatus::Different { cfg_changed: false },
                None => crate::BodyStatus::AfterOnly,
            };
            if let Some(old) = old
                && old.body != found.body
            {
                out.names.insert(bodies[old.body].name.clone(), name.clone());
            }
            // [R98.1-1] The table of the MIR compare pairs the bodies by the name: a pair of two
            // names has no table.
            let tables = match old {
                Some(old) if old.body == found.body => body_tables(bodies[found.body]),
                _ => Vec::new(),
            };
            out.works.push(Work {
                name,
                shown,
                place,
                status,
                item: group.item.clone(),
                graphs: nested_graphs(old, Some(found)),
                tables,
            });
        }
    }

    /// The works of the old nested bodies of a group with no partner.
    fn push_old_works(&self, group: &NestedGroup, lines: &mut Lines, out: &mut WorksOut) {
        for (a, found) in group.lists[0].iter().enumerate() {
            if group.partner[0][a].is_some() {
                continue;
            }
            out.unpaired_old.push(self.bodies[found.body].name.clone());
            let (shown, place) = self.shown(lines, 0, found);
            out.works.push(Work {
                name: self.bodies[found.body].name.clone(),
                shown,
                place,
                status: crate::BodyStatus::BeforeOnly,
                item: group.item.clone(),
                graphs: nested_graphs(Some(found), None),
                tables: Vec::new(),
            });
        }
    }
}

impl NestedSide {
    /// The smallest node pair of the tree compare that holds the node of the body.
    fn holder(&self, side: usize, pairs: &[NodePair]) -> Option<usize> {
        let (start, end) = (self.node?, self.end?);
        pairs
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.ranges[side].0 <= start && end <= pair.ranges[side].1)
            .max_by(|(_, a), (_, b)| {
                a.ranges[side]
                    .0
                    .cmp(&b.ranges[side].0)
                    .then(b.ranges[side].1.cmp(&a.ranges[side].1))
                    .then(a.equal.cmp(&b.equal))
            })
            .map(|(at, _)| at)
    }

    /// The first graph of the body.
    fn first_graph(&self) -> Option<FlowGraph> {
        self.sides.iter().find_map(|(_, side)| match side {
            FlowSide::Graph(graph) => Some(graph.clone()),
            _ => None,
        })
    }
}

/// The configurations of a list of sides, in their first order.
fn configs(list: &[(String, FlowSide)]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for (config, _) in list {
        if !seen.contains(config) {
            seen.push(config.clone());
        }
    }
    seen
}

/// The graph pairs of a pair of nested bodies: for each configuration, the graphs of the two
/// sides in their order.
fn nested_graphs(old: Option<&NestedSide>, new: Option<&NestedSide>) -> Vec<GraphPair> {
    let empty: Vec<(String, FlowSide)> = Vec::new();
    let (a, b) = (old.map_or(&empty, |found| &found.sides), new.map_or(&empty, |found| &found.sides));
    let mut order = configs(a);
    order.extend(configs(b).into_iter().filter(|config| !configs(a).contains(config)));
    let mut found = Vec::new();
    for config in order {
        let x: Vec<&FlowSide> = a.iter().filter(|(name, _)| *name == config).map(|(_, side)| side).collect();
        let y: Vec<&FlowSide> = b.iter().filter(|(name, _)| *name == config).map(|(_, side)| side).collect();
        for at in 0..x.len().max(y.len()) {
            let old = x.get(at).map_or(FlowSide::NoBody, |side| (*side).clone());
            let new = y.get(at).map_or(FlowSide::NoBody, |side| (*side).clone());
            found.push(GraphPair {
                config: config.clone(),
                same: false,
                old,
                new,
                consts: Vec::new(),
                statics: Vec::new(),
                layouts: Vec::new(),
                glue: Vec::new(),
            });
        }
    }
    found
}

impl WorksOut {
    /// The works with the new names of the old nested bodies in the old texts, the same shape
    /// of each pair, in the order of the names.
    fn finish(self) -> Vec<Work> {
        let WorksOut {
            works: mut out,
            mut names,
            new_names,
            unpaired_old,
        } = self;
        // An old nested body with no pair whose name a new body has: its old name in a text must
        // not be equal to the new name.
        for name in unpaired_old {
            if new_names.contains(&name) {
                names.insert(name.clone(), format!("{name} (old)"));
            }
        }
        if !names.is_empty() {
            for work in &mut out {
                for pair in &mut work.graphs {
                    if let FlowSide::Graph(graph) = &mut pair.old {
                        for point in &mut graph.points {
                            point.text = nested_names(&point.text, &names);
                            for text in &mut point.calls {
                                *text = nested_names(text, &names);
                            }
                        }
                    }
                }
            }
        }
        // The same shape after the new names (R60.3-7).
        for work in &mut out {
            for pair in &mut work.graphs {
                pair.same = matches!((&pair.old, &pair.new), (FlowSide::Graph(old), FlowSide::Graph(new)) if same_shape(old, new));
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name).then(a.place.cmp(&b.place)));
        out
    }
}
