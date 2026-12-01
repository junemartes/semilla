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

#[path = "reach_walk.rs"]
mod walk;

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;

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
    /// [R128-4] For each body of the closure that is not in the start set: the callee through
    /// which the reverse walk reached it first (one step to the start set), by the names of the
    /// two bodies.
    pub toward: BTreeMap<String, String>,
}

/// [R128-6] The trait method of an impl method record: the trait item that the compiler gives
/// (`tm`), so a call of the trait method through a type parameter or `dyn` can resolve to it.
fn trait_method(record: &semilla_normal::BodyRecord) -> Option<String> {
    record.tm.clone()
}

/// The rename map of a step from the old names to the new names. An empty map keeps each name.
#[derive(Clone, Copy)]
struct Rename<'a> {
    renames: &'a [(String, String)],
}

impl Rename<'_> {
    /// The map that keeps each name.
    const IDENTITY: Rename<'static> = Rename { renames: &[] };

    /// The new name of an old name or of a text with old names.
    fn apply(self, text: &str) -> String {
        if self.renames.is_empty() {
            text.to_string()
        } else {
            semilla_normal::paths::rename(text, self.renames)
        }
    }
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
    fn new(sides: [&EquivSide; 2], rename: Rename<'_>) -> Sources {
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
                    names.insert(if index == 0 { rename.apply(name) } else { name.to_string() });
                    for (target, file) in targets {
                        files.insert((name.to_string(), target.to_string()), file.to_string());
                    }
                }
            }
        }
        // A name with two files in one side only: the files of the targets of the other side.
        for (index, side) in sides.iter().enumerate() {
            for (name, list) in &side.records {
                if !names.contains(&if index == 0 { rename.apply(name) } else { name.to_string() }) {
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
    fn new(sides: [&EquivSide; 2], rename: Rename<'_>, sources: &Sources) -> Graph {
        let mut graph = Graph {
            callers: BTreeMap::new(),
            callees: BTreeMap::new(),
            trait_of: BTreeMap::new(),
        };
        for (index, side) in sides.iter().enumerate() {
            let map = |name: &str| if index == 0 { rename.apply(name) } else { name.to_string() };
            for (name, list) in &side.records {
                for record in list {
                    let caller = sources.node(&map(name), record);
                    // [R128-1] A call into another crate of the workspace has a record of the
                    // side; a call with no record is no body of the workspace.
                    let calls = super::refs::calls(record)
                        .into_iter()
                        .filter(|callee| side.records.contains_key(callee) || record.callees.iter().any(|own| own == callee));
                    for callee in calls {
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
fn start_set(old: &EquivSide, new: &EquivSide, renames: &[(String, String)], rename: Rename<'_>) -> BTreeSet<String> {
    let mut start: BTreeSet<String> = super::changed_names(old, new, renames)
        .into_iter()
        .map(|name| rename.apply(&name))
        .collect();
    for (name, list) in &new.records {
        let old_list = old.records.get(rename_back(name, renames).as_str());
        let values = |list: &Vec<&semilla_normal::BodyRecord>| list.iter().map(|record| record.cv.clone()).collect::<BTreeSet<_>>();
        // [R128-2] A body whose drop glue changes runs other code with an equal text.
        let glue = |list: &Vec<&semilla_normal::BodyRecord>, map: Rename<'_>| {
            list.iter()
                .map(|record| super::refs::glue_key(record, |text| map.apply(text)))
                .collect::<BTreeSet<_>>()
        };
        // [R128-9] A body whose read layout changes runs other code with an equal text.
        let layouts = |list: &Vec<&semilla_normal::BodyRecord>, map: Rename<'_>| {
            list.iter()
                .map(|record| super::refs::layout_key(record, |text| map.apply(text)))
                .collect::<BTreeSet<_>>()
        };
        if let Some(old_list) = old_list
            && (values(old_list) != values(list)
                || glue(old_list, rename) != glue(list, Rename::IDENTITY)
                || layouts(old_list, rename) != layouts(list, Rename::IDENTITY))
        {
            start.insert(name.to_string());
        }
    }
    // The candidates of a call through `dyn Trait` (R61.3-3).
    let casts = |side: &EquivSide, map: Rename<'_>| -> BTreeSet<(String, String)> {
        side.records
            .values()
            .flatten()
            .flat_map(|record| record.dyn_casts.iter().map(|(t, ty)| (map.apply(t), map.apply(ty))))
            .collect()
    };
    let (before, after) = (casts(old, rename), casts(new, Rename::IDENTITY));
    for (trait_path, ty) in before.symmetric_difference(&after) {
        for list in new.records.values().chain(old.records.values()) {
            for record in list {
                let of_trait = record
                    .tm
                    .as_deref()
                    .and_then(|method| method.rsplit_once("::"))
                    .map(|(path, _)| rename.apply(path));
                if of_trait.as_deref() == Some(trait_path.as_str()) && record.impl_of.iter().any(|own| rename.apply(own) == *ty) {
                    start.insert(rename.apply(&record.name));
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
    rename: Rename<'_>,
    sources: &Sources,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for name in start {
        type Content = BTreeSet<(String, Vec<(String, String)>)>;
        if !sources.names.contains(name) {
            out.insert(name.clone());
            continue;
        }
        let by_file = |list: Option<&Vec<&semilla_normal::BodyRecord>>, map: Rename<'_>| -> BTreeMap<String, Content> {
            let mut files: BTreeMap<String, Content> = BTreeMap::new();
            for record in list.into_iter().flatten() {
                files
                    .entry(sources.file(record))
                    .or_default()
                    .insert((map.apply(&record.text), record.cv.clone()));
            }
            files
        };
        let (before, after) = (
            by_file(old.records.get(rename_back(name, renames).as_str()), rename),
            by_file(new.records.get(name.as_str()), Rename::IDENTITY),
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
    let rename = Rename { renames };
    let sources = Sources::new([old, new], rename);
    let start = start_nodes(&start_set(old, new, renames, rename), old, new, renames, rename, &sources);
    let graph = Graph::new([old, new], rename, &sources);
    let mut seen: BTreeSet<String> = start.clone();
    let mut queue: std::collections::VecDeque<String> = start.into_iter().collect();
    let mut complete = true;
    let mut toward: BTreeMap<String, String> = BTreeMap::new();
    while let Some(name) = queue.pop_front() {
        if seen.len() > MAX_CLOSURE {
            complete = false;
            break;
        }
        let new: Vec<String> = graph.callers_of(&name).into_iter().filter(|caller| seen.insert(caller.clone())).collect();
        for caller in &new {
            toward.entry(name_of(caller).to_string()).or_insert_with(|| name_of(&name).to_string());
        }
        queue.extend(new);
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
        toward,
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
        let rename = Rename { renames };
        let sources = Sources::new([old, new], rename);
        let start = start_nodes(&start_set(old, new, renames, rename), old, new, renames, rename, &sources);
        let graph = Graph::new([old, new], rename, &sources);
        // The full reverse closure, with the depth and the first parent of each body.
        let (depth, parent) = walk::reverse_closure(&start, &graph);
        let closure: Vec<String> = depth.keys().filter(|name| !start.contains(*name)).cloned().collect();
        // Each body of the closure is in the set to inline until the walk proves it equivalent.
        // The set has nodes; the check reads the names of the nodes, also the old names. A name
        // stays in the set while one of its nodes is in it.
        let mut must: BTreeSet<String> = start.iter().cloned().collect();
        must.extend(closure.iter().cloned());
        let mut out = ConfigReach {
            trait_methods: graph.trait_of.clone(),
            ..ConfigReach::default()
        };
        // The order of the checks: a body after its callees in the closure; in a cycle, the
        // body nearest to the start set first.
        let mut walk = walk::Walk::new(closure.iter().cloned().collect(), must);
        while !walk.pending.is_empty() {
            let ready = walk.ready(&graph, &depth);
            // The checks of one round run in parallel; each sees the set of the round before.
            let snapshot: Arc<BTreeSet<String>> = Arc::new(walk::names_of(&walk.must, renames));
            let jobs = walk.jobs(&ready, &graph, &depth, (*spent, limit, safety));
            let round = Round {
                solver,
                old,
                new,
                renames,
                must: &snapshot,
                sources: &sources,
                budget: crate::oracle::body_budget(limit, safety),
            };
            let results = round.checks(&jobs);
            *spent = spent.saturating_add(results.iter().map(|(_, cost)| *cost).sum());
            if std::env::var_os("SEMILLA_TIMING").is_some() {
                eprintln!("[timing] a round of the walk: {} checks, {} solver steps in all", results.len(), spent);
            }
            walk.record(jobs, results, &parent, &mut out);
        }
        walk.push_stops(limit, &mut out.stops);
        // The bodies that each changed body reaches: a chain of reached bodies that are not
        // equivalent.
        walk::reached_from(&start, &graph, &walk.open, &mut out);
        out.must_inline = Arc::new(walk::names_of(&walk.must, renames));
        out
    }
}

/// The inputs of the checks of one round of the walk: the two sides, the set to inline, and the
/// budget of each check.
#[derive(Clone, Copy)]
struct Round<'a> {
    solver: &'a semilla_smt::Solver,
    old: &'a EquivSide<'a>,
    new: &'a EquivSide<'a>,
    renames: &'a [(String, String)],
    must: &'a Arc<BTreeSet<String>>,
    sources: &'a Sources,
    budget: semilla_smt::budget::Budget,
}

impl Round<'_> {
    /// The checks of one round of the walk, in up to 8 threads: each caller with each body of
    /// `must` inlined, and no proof by an equal MIR text.
    fn checks(&self, jobs: &[(String, Vec<String>)]) -> Vec<(Verdict, u64)> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results: std::sync::Mutex<Vec<(usize, (Verdict, u64))>> = std::sync::Mutex::new(Vec::new());
        let threads = std::thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .clamp(1, 8)
            .min(jobs.len());
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((name, _)) = jobs.get(at) else { break };
                        let before = semilla_smt::budget::used();
                        let verdict = self.one(name);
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
    fn one(&self, node: &str) -> Verdict {
        let Round {
            solver,
            old,
            new,
            renames,
            must,
            sources,
            budget,
        } = *self;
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
                Some(a) => {
                    let pair = super::PairCheck {
                        solver,
                        old,
                        new,
                        renames,
                        with_renames: true,
                        changed: must,
                        equal_proof: false,
                        budget: Some(budget),
                    };
                    pair.check(a, b).verdict
                }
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
