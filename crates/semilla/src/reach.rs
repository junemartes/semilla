//! The walk of the reverse call graph from the changed bodies of a step (design 61.10, part A).
//!
//! "Equivalent" is a statement about the program, not about the text of one body. A body whose
//! own MIR is equal can change its result through a callee that the step changes. So the walk
//! starts at each body that the step changes (the start set) and follows the reverse call graph
//! of the two trees: a direct call, a call of a generic instance, a trait method call that can
//! resolve to a changed impl (also through `dyn`), a closure and the body that makes it. The
//! walk stops at the workspace border: the records have only the bodies of the workspace.
//!
//! Each reached caller gets one check in each configuration, with each changed callee inlined
//! (the check of `semilla-smt`, `mir.rs`): `different through X`, `equivalent (proved after
//! inlining X)`, or `reached through X, not decided (…)`. A caller that is not equivalent is a
//! changed body for its own callers; an equivalent caller stops the walk on that path.
//!
//! The soundness rule: the check treats a callee as an effect (the same call with the same
//! arguments gives the same result) only if the callee and each body that it can reach are
//! unchanged, or proved equivalent. So each body of the full reverse closure of the start set
//! that the walk did not prove equivalent (also a body past a limit) is in the set of the
//! bodies that each check must inline (`must_inline`). A callee of that set with no form, too
//! deep, or recursive gives "not decided".

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use semilla_verify::equiv::Verdict;

use super::{EquivSide, NormalOracle};

/// The depth limit of the walk: a caller further from the start set gets no check.
pub(crate) const MAX_DEPTH: usize = 4;
/// The most checked bodies of one configuration.
pub(crate) const MAX_BODIES: usize = 64;
/// [R77.2-2] The budget of the walk of one step in solver steps (each configuration, in their
/// order). The checks of one round run in parallel; the costs of the rounds before decide if a
/// round starts, so the result does not depend on the threads.
pub(crate) const WALK_STEPS: u64 = 60_000_000;
/// The most bodies of the reverse closure (a guard for a very large workspace).
const MAX_CLOSURE: usize = 20_000;

/// The walk of one configuration.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConfigReach {
    /// The names that each check must inline: the start set and each body of the reverse
    /// closure that the walk did not prove equivalent. Both the old and the new names.
    pub must_inline: Arc<BTreeSet<String>>,
    /// The trait method of each impl method of the start set and of the closure: a call of the
    /// trait method through a type parameter or `dyn` can resolve to it.
    pub trait_methods: BTreeMap<String, String>,
    /// The reached bodies with a result, in the order of the walk.
    pub bodies: Vec<(String, Vec<String>, Vec<String>, Verdict)>,
    /// The limits that stopped the walk.
    pub stops: Vec<String>,
    /// For each body of the start set: the reached bodies that are not equivalent, through a
    /// chain of such bodies.
    pub from: BTreeMap<String, BTreeSet<String>>,
}

/// The trait method path of an impl method record: `<shop::Food as shop::Tax>::rate` with
/// `impl_of` = `[shop::Food, shop::Tax]` gives `shop::Tax::rate`.
fn trait_method(record: &semilla_normal::BodyRecord) -> Option<String> {
    if record.impl_of.len() != 2 || !record.name.starts_with('<') {
        return None;
    }
    let method = record.name.rsplit("::").next()?;
    Some(format!("{}::{method}", record.impl_of[1]))
}

/// The names with records in two files or more in one tree (two targets with one crate name,
/// R61.14-1): each file is a source body, and a node of the walk (R61.16-1). A node of such a
/// name is the name, the mark `SOURCE`, and the file; a node of each other name is the name.
struct Sources {
    names: BTreeSet<String>,
    /// The source file of each target of each name (the old and the new names): the file of the
    /// first record of the target with a span, as in the compare.
    files: BTreeMap<(String, String), String>,
}

/// The mark between the name and the file in a node of a source body.
const SOURCE: char = '\u{1}';

impl Sources {
    /// The names of the new namespace with records in two files in one side.
    fn new(sides: [&EquivSide; 2], rename: &dyn Fn(&str) -> String) -> Sources {
        let mut names = BTreeSet::new();
        let mut files: BTreeMap<(String, String), String> = BTreeMap::new();
        for (index, side) in sides.iter().enumerate() {
            for (name, list) in &side.records {
                let mut targets: BTreeMap<&str, &str> = BTreeMap::new();
                for record in list {
                    if let Some(file) = file_of(record) {
                        targets.entry(record.target.as_str()).or_insert(file);
                    }
                }
                if targets.values().collect::<BTreeSet<_>>().len() > 1 {
                    names.insert(if index == 0 { rename(name) } else { name.to_string() });
                    for (target, file) in targets {
                        files.insert((name.to_string(), target.to_string()), file.to_string());
                    }
                }
            }
        }
        // A name with two files in one side only: the files of the targets of the other side.
        for (index, side) in sides.iter().enumerate() {
            for (name, list) in &side.records {
                if !names.contains(&if index == 0 { rename(name) } else { name.to_string() }) {
                    continue;
                }
                for record in list {
                    if let Some(file) = file_of(record) {
                        files.entry((name.to_string(), record.target.clone())).or_insert_with(|| file.to_string());
                    }
                }
            }
        }
        Sources { names, files }
    }

    /// The source file of a record: the file of its target.
    fn file(&self, record: &semilla_normal::BodyRecord) -> String {
        self.files
            .get(&(record.name.clone(), record.target.clone()))
            .cloned()
            .or_else(|| file_of(record).map(str::to_string))
            .unwrap_or_default()
    }

    /// The node of a record with the name `name` (in the new namespace).
    fn node(&self, name: &str, record: &semilla_normal::BodyRecord) -> String {
        if self.names.contains(name) {
            format!("{name}{SOURCE}{}", self.file(record))
        } else {
            name.to_string()
        }
    }

    /// The nodes of a callee `raw` (`name` in the new namespace) of a record of `side` in
    /// `target`: the body of the target, else each source body of the name.
    fn callee(&self, side: &EquivSide, raw: &str, name: &str, target: &str) -> Vec<String> {
        if !self.names.contains(name) {
            return vec![name.to_string()];
        }
        let list = side.records.get(raw).map_or_default(Vec::as_slice);
        let own: BTreeSet<String> = list
            .iter()
            .filter(|record| record.target == target)
            .map(|record| self.node(name, record))
            .collect();
        let found = if own.is_empty() {
            list.iter().map(|record| self.node(name, record)).collect()
        } else {
            own
        };
        if found.is_empty() {
            vec![name.to_string()]
        } else {
            found.into_iter().collect()
        }
    }
}

/// The source file of a record.
fn file_of(record: &semilla_normal::BodyRecord) -> Option<&str> {
    record.span.as_ref().map(|span| span.file.as_str())
}

/// The name of a node (R61.16-1).
fn name_of(node: &str) -> &str {
    node.split(SOURCE).next().unwrap_or(node)
}

/// The file of a node of a source body.
fn node_file(node: &str) -> Option<&str> {
    node.split_once(SOURCE).map(|(_, file)| file)
}

/// The names of the bodies of one side, in the namespace of the new tree.
struct Graph {
    /// callee → callers.
    callers: BTreeMap<String, BTreeSet<String>>,
    /// caller → callees (the forward edges, for the order of the checks and the cause).
    callees: BTreeMap<String, BTreeSet<String>>,
    /// An impl method → its trait method.
    trait_of: BTreeMap<String, String>,
}

impl Graph {
    /// The graph of the source bodies (R61.16-1): a name of `sources` is one node for each file.
    /// A call in a record goes to the body of the callee in the target of the record, else to
    /// each source body of the callee.
    fn new(sides: [&EquivSide; 2], rename: &dyn Fn(&str) -> String, sources: &Sources) -> Graph {
        let mut graph = Graph {
            callers: BTreeMap::new(),
            callees: BTreeMap::new(),
            trait_of: BTreeMap::new(),
        };
        for (index, side) in sides.iter().enumerate() {
            let map = |name: &str| if index == 0 { rename(name) } else { name.to_string() };
            for (name, list) in &side.records {
                for record in list {
                    let caller = sources.node(&map(name), record);
                    for callee in &record.callees {
                        for node in sources.callee(side, callee, &map(callee), &record.target) {
                            graph.add(node, caller.clone());
                        }
                    }
                    // A generic body calls the callee that its instance resolves.
                    for instance in &record.inst {
                        for (_, resolved) in &instance.c {
                            for node in sources.callee(side, resolved, &map(resolved), &record.target) {
                                for generic in sources.callee(side, &instance.g, &map(&instance.g), &record.target) {
                                    graph.add(node.clone(), generic);
                                }
                            }
                        }
                    }
                    if let Some(method) = trait_method(record) {
                        graph.trait_of.insert(caller.clone(), map(&method));
                    }
                }
            }
        }
        graph
    }

    fn add(&mut self, callee: String, calling: String) {
        if callee == calling {
            return;
        }
        self.callees.entry(calling.clone()).or_default().insert(callee.clone());
        self.callers.entry(callee).or_default().insert(calling);
    }

    /// The direct callers of a body: the callers of its name, and for an impl method the
    /// callers of its trait method (a call through a type parameter or `dyn`).
    fn callers_of(&self, name: &str) -> BTreeSet<String> {
        let mut out = self.callers.get(name).cloned().unwrap_or_default();
        if let Some(method) = self.trait_of.get(name) {
            out.extend(self.callers.get(method).cloned().unwrap_or_default());
            // A trait method of two source bodies: the callers of each one.
            let prefix = format!("{method}{SOURCE}");
            for (_, callers) in self.callers.range(prefix.clone()..).take_while(|(callee, _)| callee.starts_with(&prefix)) {
                out.extend(callers.iter().cloned());
            }
        }
        out.remove(name);
        out
    }

    /// The callees of a body that are in a set: a name of the set, or the trait method of an
    /// impl method of the set.
    fn callees_in(&self, name: &str, set: &BTreeSet<String>) -> Vec<String> {
        let mut out = BTreeSet::new();
        for callee in self.callees.get(name).into_iter().flatten() {
            if set.contains(callee) {
                out.insert(callee.clone());
            }
            for (method, of) in &self.trait_of {
                if of == name_of(callee) && set.contains(method) {
                    out.insert(method.clone());
                }
            }
        }
        out.into_iter().collect()
    }
}

/// The start set of one configuration: each body with a different N0 text or of one side only
/// (an edit, a changed graph, a changed instance, a changed closure, a changed constant value
/// in the text of a body), each body with a different constant value (`cv`), and each impl
/// method of a type that a `dyn` candidate set adds or removes. The new names.
fn start_set(old: &EquivSide, new: &EquivSide, renames: &[(String, String)], rename: &dyn Fn(&str) -> String) -> BTreeSet<String> {
    let mut start: BTreeSet<String> = super::changed_names(old, new, renames).into_iter().map(|name| rename(&name)).collect();
    for (name, list) in &new.records {
        let old_list = old.records.get(rename_back(name, renames).as_str());
        let values = |list: &Vec<&semilla_normal::BodyRecord>| list.iter().map(|record| record.cv.clone()).collect::<BTreeSet<_>>();
        if let Some(old_list) = old_list
            && values(old_list) != values(list)
        {
            start.insert(name.to_string());
        }
    }
    // The candidates of a call through `dyn Trait` (R61.3-3).
    let casts = |side: &EquivSide, map: &dyn Fn(&str) -> String| -> BTreeSet<(String, String)> {
        side.records
            .values()
            .flatten()
            .flat_map(|record| record.dyn_casts.iter().map(|(t, ty)| (map(t), map(ty))))
            .collect()
    };
    let identity = |text: &str| text.to_string();
    let (before, after) = (casts(old, rename), casts(new, &identity));
    for (trait_path, ty) in before.symmetric_difference(&after) {
        for list in new.records.values().chain(old.records.values()) {
            for record in list {
                if record.impl_of.len() == 2 && rename(&record.impl_of[1]) == *trait_path && rename(&record.impl_of[0]) == *ty {
                    start.insert(rename(&record.name));
                }
            }
        }
    }
    start
}

/// The nodes of the start set (R61.16-1): a name of `sources` gives the node of each file whose
/// records differ (the texts or the constant values); if no file differs, each node of the name.
fn start_nodes(
    start: &BTreeSet<String>,
    old: &EquivSide,
    new: &EquivSide,
    renames: &[(String, String)],
    rename: &dyn Fn(&str) -> String,
    sources: &Sources,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for name in start {
        type Content = BTreeSet<(String, Vec<(String, String)>)>;
        if !sources.names.contains(name) {
            out.insert(name.clone());
            continue;
        }
        let by_file = |list: Option<&Vec<&semilla_normal::BodyRecord>>, map: &dyn Fn(&str) -> String| -> BTreeMap<String, Content> {
            let mut files: BTreeMap<String, Content> = BTreeMap::new();
            for record in list.into_iter().flatten() {
                files
                    .entry(sources.file(record))
                    .or_default()
                    .insert((map(&record.text), record.cv.clone()));
            }
            files
        };
        let identity = |text: &str| text.to_string();
        let (before, after) = (
            by_file(old.records.get(rename_back(name, renames).as_str()), rename),
            by_file(new.records.get(name.as_str()), &identity),
        );
        let files: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        let changed: Vec<&String> = files.iter().copied().filter(|file| before.get(*file) != after.get(*file)).collect();
        let chosen = if changed.is_empty() { files.into_iter().collect() } else { changed };
        out.extend(chosen.into_iter().map(|file| format!("{name}{SOURCE}{file}")));
    }
    out
}

/// The old name of a new name (the rename map of the step backward).
fn rename_back(name: &str, renames: &[(String, String)]) -> String {
    if renames.is_empty() {
        return name.to_string();
    }
    let back: Vec<(String, String)> = renames.iter().map(|(old, new)| (new.clone(), old.clone())).collect();
    semilla_normal::paths::rename(name, &back)
}

/// [R84.1-2] The reverse closure of the changed bodies of one configuration, with no check
/// (design 84): the start set and each body that can reach it through the reverse call graph
/// of the two trees (the graph of the walk). No solver proves a caller equivalent, so each body
/// of the closure stays in the set of the changed bodies, and a body that calls one of them has
/// no proof by an equal MIR text. A closure past [`MAX_CLOSURE`] bodies names each body of the
/// two trees (the safe side).
pub(super) fn closure_config(old: &EquivSide, new: &EquivSide, renames: &[(String, String)]) -> ConfigReach {
    let rename = |text: &str| {
        if renames.is_empty() {
            text.to_string()
        } else {
            semilla_normal::paths::rename(text, renames)
        }
    };
    let sources = Sources::new([old, new], &rename);
    let start = start_nodes(&start_set(old, new, renames, &rename), old, new, renames, &rename, &sources);
    let graph = Graph::new([old, new], &rename, &sources);
    let mut seen: BTreeSet<String> = start.clone();
    let mut queue: std::collections::VecDeque<String> = start.into_iter().collect();
    let mut complete = true;
    while let Some(name) = queue.pop_front() {
        if seen.len() > MAX_CLOSURE {
            complete = false;
            break;
        }
        for caller in graph.callers_of(&name) {
            if seen.insert(caller.clone()) {
                queue.push_back(caller);
            }
        }
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    if complete {
        for node in &seen {
            let name = name_of(node);
            names.insert(name.to_string());
            let back = rename_back(name, renames);
            if back != name {
                names.insert(back);
            }
        }
    } else {
        names.extend(old.records.keys().map(std::string::ToString::to_string));
        names.extend(new.records.keys().map(std::string::ToString::to_string));
    }
    ConfigReach {
        must_inline: Arc::new(names),
        trait_methods: graph.trait_of.clone(),
        ..ConfigReach::default()
    }
}

/// The limits of the walks of a step: the time that the walks used, the time limit, and the
/// safety time limit.
pub(super) struct ReachLimits<'a> {
    pub spent: &'a mut u64,
    pub limit: u64,
    pub safety: std::time::Instant,
}

impl NormalOracle {
    /// The walk of one configuration (design 61.10, part A). The nodes of the walk are the
    /// source bodies (R61.16-1): a name with records in two files is a node for each file, so a
    /// change of one of them reaches only the callers of that one.
    pub(super) fn reach_config(
        solver: &semilla_smt::Solver,
        old: &EquivSide,
        new: &EquivSide,
        renames: &[(String, String)],
        limits: ReachLimits<'_>,
    ) -> ConfigReach {
        let ReachLimits { spent, limit, safety } = limits;
        let rename = |text: &str| {
            if renames.is_empty() {
                text.to_string()
            } else {
                semilla_normal::paths::rename(text, renames)
            }
        };
        let sources = Sources::new([old, new], &rename);
        let start = start_nodes(&start_set(old, new, renames, &rename), old, new, renames, &rename, &sources);
        let graph = Graph::new([old, new], &rename, &sources);
        // The full reverse closure, with the depth and the first parent of each body.
        let mut depth: BTreeMap<String, usize> = BTreeMap::new();
        let mut parent: BTreeMap<String, String> = BTreeMap::new();
        let mut queue: std::collections::VecDeque<String> = start.iter().cloned().collect();
        for name in &start {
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
        let closure: Vec<String> = depth.keys().filter(|name| !start.contains(*name)).cloned().collect();
        // Each body of the closure is in the set to inline until the walk proves it equivalent.
        // The set has nodes; the check reads the names of the nodes, also the old names. A name
        // stays in the set while one of its nodes is in it.
        let mut must: BTreeSet<String> = start.iter().cloned().collect();
        must.extend(closure.iter().cloned());
        let names = |nodes: &BTreeSet<String>| -> BTreeSet<String> {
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
        };
        let mut out = ConfigReach {
            trait_methods: graph.trait_of.clone(),
            ..ConfigReach::default()
        };
        // The order of the checks: a body after its callees in the closure; in a cycle, the
        // body nearest to the start set first.
        let mut pending: BTreeSet<String> = closure.iter().cloned().collect();
        let mut proved: BTreeSet<String> = BTreeSet::new();
        // The checked nodes that are not equivalent.
        let mut open: BTreeSet<String> = BTreeSet::new();
        let (mut deep, mut over_count, mut over_time, mut over_safety) = (0usize, 0usize, 0usize, 0usize);
        let mut checked = 0usize;
        while !pending.is_empty() {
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
            // The checks of one round run in parallel; each sees the set of the round before.
            let snapshot: Arc<BTreeSet<String>> = Arc::new(names(&must));
            let nodes = must.clone();
            let mut jobs: Vec<(String, Vec<String>)> = Vec::new();
            for name in &ready {
                pending.remove(name);
                let through = graph.callees_in(name, &nodes);
                if through.is_empty() {
                    // Each changed callee is proved equivalent: the change does not reach it.
                    proved.insert(name.clone());
                    must.remove(name);
                    continue;
                }
                if depth[name] > MAX_DEPTH {
                    deep += 1;
                    continue;
                }
                if checked >= MAX_BODIES {
                    over_count += 1;
                    continue;
                }
                if *spent >= limit || std::time::Instant::now() >= safety {
                    if std::time::Instant::now() >= safety {
                        over_safety += 1;
                    } else {
                        over_time += 1;
                    }
                    continue;
                }
                checked += 1;
                jobs.push((name.clone(), through));
            }
            let results = Self::reach_checks(
                solver,
                old,
                new,
                renames,
                &snapshot,
                &jobs,
                &sources,
                crate::oracle::body_budget(limit, safety),
            );
            *spent = spent.saturating_add(results.iter().map(|(_, cost)| *cost).sum());
            if std::env::var_os("SEMILLA_TIMING").is_some() {
                eprintln!("[timing] a round of the walk: {} checks, {} solver steps in all", results.len(), spent);
            }
            for ((name, through), (verdict, _)) in jobs.into_iter().zip(results) {
                if matches!(verdict, Verdict::Equivalent(_)) {
                    proved.insert(name.clone());
                    must.remove(&name);
                } else {
                    open.insert(name.clone());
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
        if deep > 0 {
            out.stops
                .push(format!("the walk stopped at depth {MAX_DEPTH}: {deep} more caller(s) not checked"));
        }
        if over_count > 0 {
            out.stops.push(format!(
                "the walk stopped at {MAX_BODIES} checked bodies: {over_count} more caller(s) not checked"
            ));
        }
        if over_time > 0 {
            out.stops.push(format!(
                "the walk stopped at its budget ({limit} solver steps): {over_time} more caller(s) not checked"
            ));
        }
        if over_safety > 0 {
            out.stops.push(format!(
                "the walk stopped at the safety time limit: {over_safety} more caller(s) not checked"
            ));
        }
        // The bodies that each changed body reaches: a chain of reached bodies that are not
        // equivalent.
        for name in &start {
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
        out.must_inline = Arc::new(names(&must));
        out
    }

    /// The checks of one round of the walk, in up to 8 threads: each caller with each body of
    /// `must` inlined, and no proof by an equal MIR text.
    #[allow(clippy::too_many_arguments)]
    fn reach_checks(
        solver: &semilla_smt::Solver,
        old: &EquivSide,
        new: &EquivSide,
        renames: &[(String, String)],
        must: &Arc<BTreeSet<String>>,
        jobs: &[(String, Vec<String>)],
        sources: &Sources,
        budget: semilla_smt::budget::Budget,
    ) -> Vec<(Verdict, u64)> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: std::sync::Mutex<Vec<(usize, (Verdict, u64))>> = std::sync::Mutex::new(Vec::new());
        let threads = std::thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .clamp(1, 8)
            .min(jobs.len().max(1));
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((name, _)) = jobs.get(at) else { break };
                        let before = semilla_smt::budget::used();
                        let verdict = Self::reach_one(solver, old, new, renames, must, name, sources, budget);
                        let cost = semilla_smt::budget::used() - before;
                        results
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push((at, (verdict, cost)));
                    }
                });
            }
        });
        let mut results = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        results.sort_by_key(|(at, _)| *at);
        results.into_iter().map(|(_, verdict)| verdict).collect()
    }

    /// The check of one reached caller. A name with more than one source body (two packages
    /// with a target of one kind and one name, R61.14-1) has a check for each: the name is
    /// equivalent only if each one is, and a difference of one is the result.
    #[allow(clippy::too_many_arguments)]
    fn reach_one(
        solver: &semilla_smt::Solver,
        old: &EquivSide,
        new: &EquivSide,
        renames: &[(String, String)],
        must: &Arc<BTreeSet<String>>,
        node: &str,
        sources: &Sources,
        budget: semilla_smt::budget::Budget,
    ) -> Verdict {
        // A node of a source body (R61.16-1): only the records of its file.
        let name = name_of(node);
        let bodies: Vec<&semilla_normal::BodyRecord> = new
            .bodies(name)
            .into_iter()
            .filter(|record| node_file(node).is_none_or(|file| sources.file(record) == file))
            .collect();
        if bodies.is_empty() {
            return Verdict::NotDecided("the new tree has no record of the body".into());
        }
        let mut result: Option<Verdict> = None;
        for b in bodies {
            let verdict = match old.find(&rename_back(name, renames), &b.target, &b.unit) {
                None => Verdict::NotDecided("the old tree has no record of the body".into()),
                Some(a) => Self::check_pair(solver, a, b, old, new, renames, true, must, false, Some(budget)).verdict,
            };
            let rank = |verdict: &Verdict| match verdict {
                Verdict::Different { .. } => 2,
                Verdict::NotDecided(_) | Verdict::NotChecked(_) | Verdict::MirChanges(_) => 1,
                Verdict::Equivalent(_) => 0,
            };
            if result.as_ref().is_none_or(|known| rank(&verdict) > rank(known)) {
                result = Some(verdict);
            }
        }
        result.unwrap_or_else(|| Verdict::NotDecided("no check".into()))
    }
}
