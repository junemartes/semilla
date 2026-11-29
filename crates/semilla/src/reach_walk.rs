//! The walk of one configuration: the reverse closure of the start set, the rounds of checks
//! (a body after its callees), the stops of the walk, and the bodies that each start body
//! reaches.

use std::collections::{BTreeMap, BTreeSet};

use semilla_verify::equiv::Verdict;

use super::{ConfigReach, Graph, MAX_BODIES, MAX_CLOSURE, MAX_DEPTH, name_of, rename_back};

/// The reverse closure of `start` in the call graph: the depth and the first parent of each
/// body. The closure stops above `MAX_CLOSURE` bodies.
pub(super) fn reverse_closure(start: &BTreeSet<String>, graph: &Graph) -> (BTreeMap<String, usize>, BTreeMap<String, String>) {
    let mut depth: BTreeMap<String, usize> = BTreeMap::new();
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    let mut queue: std::collections::VecDeque<String> = start.iter().cloned().collect();
    for name in start {
        depth.insert(name.clone(), 0);
    }
    while let Some(name) = queue.pop_front() {
        if depth.len() > MAX_CLOSURE {
            break;
        }
        let next = depth[&name] + 1;
        for caller in graph.callers_of(&name) {
            if depth.contains_key(&caller) {
                continue;
            }
            depth.insert(caller.clone(), next);
            parent.insert(caller.clone(), name.clone());
            queue.push_back(caller);
        }
    }
    (depth, parent)
}

/// The names of the nodes, and the old name of each renamed one.
pub(super) fn names_of(nodes: &BTreeSet<String>, renames: &[(String, String)]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for node in nodes {
        let name = name_of(node);
        out.insert(name.to_string());
        let back = rename_back(name, renames);
        if back != name {
            out.insert(back);
        }
    }
    out
}

/// The state of the rounds of the walk.
pub(super) struct Walk {
    /// The nodes of the closure that no round took.
    pub(super) pending: BTreeSet<String>,
    proved: BTreeSet<String>,
    /// The checked nodes that are not equivalent.
    pub(super) open: BTreeSet<String>,
    /// The set to inline.
    pub(super) must: BTreeSet<String>,
    deep: usize,
    over_count: usize,
    over_time: usize,
    over_safety: usize,
    checked: usize,
}

impl Walk {
    pub(super) fn new(pending: BTreeSet<String>, must: BTreeSet<String>) -> Walk {
        Walk {
            pending,
            proved: BTreeSet::new(),
            open: BTreeSet::new(),
            must,
            deep: 0,
            over_count: 0,
            over_time: 0,
            over_safety: 0,
            checked: 0,
        }
    }

    /// The nodes of the next round: each pending node with no pending callee (but itself), or
    /// in a cycle the pending node nearest to the start set. The order is by depth, then name.
    pub(super) fn ready(&self, graph: &Graph, depth: &BTreeMap<String, usize>) -> Vec<String> {
        let pending = &self.pending;
        let mut ready: Vec<String> = pending
            .iter()
            .filter(|name| {
                graph
                    .callees
                    .get(*name)
                    .is_none_or(|callees| callees.iter().all(|callee| !pending.contains(callee) || callee == *name))
            })
            .cloned()
            .collect();
        if ready.is_empty() {
            let first = pending
                .iter()
                .min_by_key(|name| (depth[*name], (*name).clone()))
                .cloned()
                .unwrap_or_default();
            ready.push(first);
        }
        ready.sort_by_key(|name| (depth[name], name.clone()));
        ready
    }

    /// The checks of a round: each ready node with its changed callees. A node with no changed
    /// callee is proved; a node past a limit of the walk is counted as a stop. `limits` is the
    /// time that the walks used, the time limit, and the safety time limit.
    pub(super) fn jobs(
        &mut self,
        ready: &[String],
        graph: &Graph,
        depth: &BTreeMap<String, usize>,
        limits: (u64, u64, std::time::Instant),
    ) -> Vec<(String, Vec<String>)> {
        let (spent, limit, safety) = limits;
        let nodes = self.must.clone();
        let mut jobs: Vec<(String, Vec<String>)> = Vec::new();
        for name in ready {
            self.pending.remove(name);
            let through = graph.callees_in(name, &nodes);
            if through.is_empty() {
                // Each changed callee is proved equivalent: the change does not reach it.
                self.proved.insert(name.clone());
                self.must.remove(name);
                continue;
            }
            if depth[name] > MAX_DEPTH {
                self.deep += 1;
                continue;
            }
            if self.checked >= MAX_BODIES {
                self.over_count += 1;
                continue;
            }
            if spent >= limit || std::time::Instant::now() >= safety {
                if std::time::Instant::now() >= safety {
                    self.over_safety += 1;
                } else {
                    self.over_time += 1;
                }
                continue;
            }
            self.checked += 1;
            jobs.push((name.clone(), through));
        }
        jobs
    }

    /// Records the verdicts of a round: an equivalent node leaves the set to inline, and each
    /// node goes to `out.bodies` with its changed callees and its chain to the start set.
    pub(super) fn record(
        &mut self,
        jobs: Vec<(String, Vec<String>)>,
        results: Vec<(Verdict, u64)>,
        parent: &BTreeMap<String, String>,
        out: &mut ConfigReach,
    ) {
        for ((name, through), (verdict, _)) in jobs.into_iter().zip(results) {
            if matches!(verdict, Verdict::Equivalent(_)) {
                self.proved.insert(name.clone());
                self.must.remove(&name);
            } else {
                self.open.insert(name.clone());
            }
            let mut chain = vec![name.clone()];
            while let Some(next) = parent.get(chain.last().map_or_default(String::as_str)) {
                chain.push(next.clone());
            }
            let chain: Vec<String> = chain.iter().map(|node| name_of(node).to_string()).collect();
            let mut shown: Vec<String> = Vec::new();
            for node in &through {
                if !shown.iter().any(|known| known == name_of(node)) {
                    shown.push(name_of(node).to_string());
                }
            }
            out.bodies.push((name_of(&name).to_string(), shown, chain, verdict));
        }
    }

    /// The stop lines of the walk: one for each limit that a caller passed.
    pub(super) fn push_stops(&self, limit: u64, stops: &mut Vec<String>) {
        let Walk {
            deep,
            over_count,
            over_time,
            over_safety,
            ..
        } = *self;
        if deep > 0 {
            stops.push(format!("the walk stopped at depth {MAX_DEPTH}: {deep} more caller(s) not checked"));
        }
        if over_count > 0 {
            stops.push(format!(
                "the walk stopped at {MAX_BODIES} checked bodies: {over_count} more caller(s) not checked"
            ));
        }
        if over_time > 0 {
            stops.push(format!(
                "the walk stopped at its budget ({limit} solver steps): {over_time} more caller(s) not checked"
            ));
        }
        if over_safety > 0 {
            stops.push(format!(
                "the walk stopped at the safety time limit: {over_safety} more caller(s) not checked"
            ));
        }
    }
}

/// The bodies that each start body reaches: a chain of reached bodies that are not equivalent.
pub(super) fn reached_from(start: &BTreeSet<String>, graph: &Graph, open: &BTreeSet<String>, out: &mut ConfigReach) {
    for name in start {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo = vec![name.clone()];
        while let Some(next) = todo.pop() {
            for caller in graph.callers_of(&next) {
                if open.contains(&caller) && seen.insert(caller.clone()) {
                    todo.push(caller);
                }
            }
        }
        if !seen.is_empty() {
            out.from
                .entry(name_of(name).to_string())
                .or_default()
                .extend(seen.iter().map(|node| name_of(node).to_string()));
        }
    }
}
