//! [R160-8] The compiled level of the program behind the boundary of `semilla-level` (design
//! 160): [`Compiled`] gives each answer of the trait from the oracle, the record store, the live
//! records, and the verifier.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use semilla_core::Step;
use semilla_core::view::WorkspaceGraph;
use semilla_level::{Ask, At, Checked, ExpandView, Level, MacroSides, TreePairs, Used, Workspaces};
use semilla_repo::buildcode::BuildCode;
use semilla_report::TargetHidden;
use semilla_syntax::Workspace;
use semilla_verify::StepOutcome;

use crate::confignote::config_note;
use crate::guard::Guard;
use crate::oracle::{ConfigLog, NormalOracle};
use crate::stepmemo::{StepMemo, StoredSteps};

/// The compiled level of the program: the state that lives as long as the process.
#[derive(Default)]
pub struct Compiled {
    /// The step results of this process (design 37.21). A second check of an equal step with
    /// equal inputs reads its result here.
    step_memo: BTreeMap<String, StepOutcome>,
    /// The configurations of the steps that this process compared. The log lives as long as
    /// the step results, because a step result from `step_memo` writes no log.
    config_log: ConfigLog,
    /// [R96.10-1] The oracle of the checks of this command, by the build code state, the mode,
    /// and the state "after the commit": a second check of a step (a derived identity, a
    /// `--reason` with two `=`) reads the builds, the records, and the compares of the first one
    /// from its memos.
    oracle: Option<(String, Arc<NormalOracle>)>,
}

/// [R96.10-1] The value of the slot if it has the key, else a new value from `make` (the slot
/// keeps it with the key).
fn reuse<T>(slot: &mut Option<(String, std::sync::Arc<T>)>, key: String, make: impl FnOnce() -> T) -> std::sync::Arc<T> {
    if let Some((_, value)) = slot.as_ref().filter(|(known, _)| *known == key) {
        return value.clone();
    }
    let built_value = std::sync::Arc::new(make());
    *slot = Some((key, built_value.clone()));
    built_value
}

impl Compiled {
    /// An oracle of a command with no log of the configurations and no memo of an earlier
    /// check.
    fn oracle(at: At<'_>, code: BuildCode) -> NormalOracle {
        NormalOracle {
            repo: at.repo.clone(),
            code,
            mode: at.mode,
            log: Arc::default(),
            added: Mutex::default(),
        }
    }

    fn check_normal(&mut self, ask: &Ask<'_>, log: &ConfigLog) -> Option<Arc<NormalOracle>> {
        let Ask { at, code, .. } = ask;
        let oracle_key = format!("{code:?} {:?}", at.mode);
        if ask.no_bodies {
            None
        } else {
            let (repo, mode) = (at.repo.clone(), at.mode);
            Some(reuse(&mut self.oracle, oracle_key, || NormalOracle {
                repo,
                code: (*code).clone(),
                mode,
                log: log.clone(),
                added: Mutex::default(),
            }))
        }
    }

    /// [R140-1] Gives the oracle the pairs of each step with a tree intent file: they pair the
    /// bodies of the compare of the step. [R147-1] The origins of the tokens pair the macro calls.
    fn put_tree_pairs(pairs: &[TreePairs], oracle: &NormalOracle) {
        for file in pairs {
            oracle.put_tree_pairs(file.key.clone(), file.pairs.clone(), file.images.clone(), file.origins.clone());
        }
    }

    fn check_lists(ask: &Ask<'_>) -> Result<()> {
        let Ask { at, set, skip, code, .. } = ask;
        // A feature of the list that no tree of a step has is an error of the command.
        if !ask.no_bodies {
            let oracle = Self::oracle(*at, (*code).clone());
            set.steps
                .iter()
                .filter(|step| !skip.contains(&step.index))
                .try_for_each(|step| oracle.check_list(step))?;
        }
        Ok(())
    }

    /// [R93.1-1] The stored step results for the check of a change set: the inputs of the check
    /// of each step that the step does not have. `None`: no database, or a check with no MIR.
    fn stored_steps(ask: &Ask<'_>, log: &ConfigLog) -> Option<StoredSteps> {
        let Ask { at, set, skip, code, .. } = ask;
        if ask.no_bodies {
            return None;
        }
        let db = semilla_repo::db::database_for(&at.repo.cache_dir()).or_else(|| semilla_repo::db::open_database(&at.repo.cache_dir()))?;
        let oracle = NormalOracle {
            repo: at.repo.clone(),
            code: (*code).clone(),
            mode: at.mode,
            log: std::sync::Arc::default(),
            added: std::sync::Mutex::default(),
        };
        let driver = semilla_host::cargo::find_driver().ok();
        // Each variable of Semilla can change a check (a test switch, a budget); the timing
        // lines change no result.
        let variables: Vec<String> = std::env::vars()
            .filter(|(name, _)| name.starts_with("SEMILLA_") && name != "SEMILLA_TIMING")
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let common = format!("mode {:?}\ntools {}\nvariables {variables:?}", at.mode, ask.tools);
        let mut inputs = BTreeMap::new();
        for step in &set.steps {
            // The build code state of the two trees: the folder set of each tree (its key), and
            // the settings of its builds outside the tree.
            let tree = |tree: &str| match oracle.root(tree) {
                Ok((root, marked)) => format!(
                    "{} {marked} {}",
                    root.display(),
                    semilla_host::cargo::settings_key(&root.join("build"), driver.as_deref())
                ),
                Err(error) => format!("no folder set: {error:#}"),
            };
            inputs.insert(
                step.index,
                format!(
                    "{common}\nskipped {}\nhost files {:?}\nbefore {}\nafter {}",
                    skip.contains(&step.index),
                    code.host_files(step),
                    tree(&step.tree_before),
                    tree(&step.tree_after)
                ),
            );
        }
        Some(StoredSteps {
            db,
            inputs,
            log: log.clone(),
            noted: 0,
        })
    }

    fn start_steps(normal: &NormalOracle, steps: Vec<&Step>) {
        for step in steps {
            normal.start_step(step);
        }
    }

    /// The expansion records of the two versions of a step: the cache of the records has them,
    /// or a build of the two trees makes them.
    fn expansions(&self, at: At<'_>, code: BuildCode, step: &Step) -> Result<Arc<[Vec<semilla_verify::expand::ExpansionUnit>; 2]>> {
        let oracle = NormalOracle {
            repo: at.repo.clone(),
            code,
            mode: at.mode,
            log: self.config_log.clone(),
            added: Mutex::default(),
        };
        semilla_verify::BodyOracle::expansions(&oracle, step).context("the compiled build of the two trees gives no expansion records")
    }
}

impl Level for Compiled {
    fn async_writes() {
        crate::recstore::async_writes();
    }

    fn join_writes() {
        crate::recstore::join_writes();
    }

    fn live_on() {
        crate::live::turn_on();
    }

    fn progress_lines(cache: &Path, trees: &[(usize, String)]) -> Vec<String> {
        crate::live::progress_lines(cache, trees)
    }

    fn clean_store(cache: &Path, used: Used) -> Result<usize> {
        let mut live = crate::recstore::Live {
            pairs: used.pairs,
            texts: used.texts,
            bodies: BTreeSet::new(),
        };
        for tree in &used.trees {
            // [R93.4-1] The pointer lists of the records folders of the tree, in each folder set.
            for set in ["shared", "build-code"] {
                let Ok(keys) = std::fs::read_dir(cache.join(set)) else {
                    continue;
                };
                for key in keys.flatten() {
                    let Ok(folders) = std::fs::read_dir(key.path().join("mir").join(tree)) else {
                        continue;
                    };
                    for folder in folders.flatten() {
                        let list = std::fs::read_to_string(folder.path().join(crate::recstore::BODIES_FILE)).unwrap_or_default();
                        live.bodies
                            .extend(list.lines().filter(|line| *line != "-" && !line.is_empty()).map(str::to_string));
                    }
                }
            }
        }
        crate::recstore::clean_database(cache, &live)
    }

    fn build_warnings() -> Vec<String> {
        crate::oracle::build_warnings()
    }

    fn print_times() {
        // The parts of that time.
        crate::oracle::MARK_TIME.print("give the records to the build configuration rules");
        crate::oracle::N0_TIME.print("compare the bodies at N0");
        crate::oracle::FORM_TIME.print("read the forms of the body checks");
        crate::oracle::STD_FORM_TIME.print("read the forms of the callees of the body checks");
        crate::oracle::SOLVE_TIME.print("run the body checks");
        // The count of the forms that loaded on need.
        let loaded = semilla_normal::lazy::LOADED.swap(0, std::sync::atomic::Ordering::Relaxed);
        if loaded > 0 {
            semilla_core::timing::count(crate::recstore::READ_PHASE, "forms loaded on need", loaded);
        }
        crate::recstore::count_work();
    }

    fn target_hidden(sides: [&Workspace; 2], cfg: &str) -> Vec<TargetHidden> {
        semilla_verify::target_hidden(sides, &semilla_verify::print_cfg_atoms(cfg))
    }

    fn check<F: FnOnce() -> Result<Workspaces>>(&mut self, ask: Ask<'_>, load: F) -> Result<Checked> {
        let Ask { at, set, skip, code, .. } = ask;
        let log = self.config_log.clone();
        let normal = self.check_normal(&ask, &log);
        // A command with no build reads the front end records of the store.
        let reader = Self::oracle(at, code.clone());
        if let Some(oracle) = &normal {
            Self::put_tree_pairs(&ask.pairs, oracle);
        }
        Self::put_tree_pairs(&ask.pairs, &reader);
        let bodies = Guard {
            inner: normal.as_deref(),
            stored: &reader,
            skip,
            code,
        };
        Self::check_lists(&ask)?;
        // The key of a step result has each input of the step check that is not in the step.
        let stored = Self::stored_steps(&ask, &log);
        let mut memo = StepMemo {
            results: std::mem::take(&mut self.step_memo),
            inputs: format!("{:?} {} {skip:?} {code:?}", at.mode, ask.no_bodies),
            stored,
        };
        // The task of the builds of each step with no result in the memo starts now:
        // the builds read only the trees, so they run while this thread loads the
        // two syntax trees and checks the syntax of the step.
        let to_build: Vec<&Step> = match &normal {
            Some(_) => set
                .steps
                .iter()
                .filter(|step| !step.syntax_only && !skip.contains(&step.index) && !memo.has(step))
                .collect(),
            None => Vec::new(),
        };
        let exprs = semilla_verify::NoOracle;
        let (report, facts, started, workspaces) = std::thread::scope(|scope| -> Result<_> {
            if let (Some(normal), false) = (&normal, to_build.is_empty()) {
                scope.spawn(move || Self::start_steps(normal, to_build));
            }
            let workspaces = load()?;
            // The check of a step makes its own copy of its two workspaces (it puts the
            // name records into the copy); each other reader reads the shared value.
            let mut load = |tree: &str| workspaces.get(tree).cloned().with_context(|| format!("no workspace for tree {tree}"));
            let started = std::time::Instant::now();
            let (report, outcomes) = semilla_verify::verify_changeset_shared(set, &mut load, &mut (&bodies, &exprs, &mut memo), ask.options);
            let facts = outcomes.into_iter().map(|outcome| outcome.report).collect();
            Ok((report, facts, started, workspaces))
        })?;
        self.step_memo = memo.results;
        // The configurations outside the list of each step with a list that is not the
        // full list: they name the option for each condition that the list does not cover.
        let others: BTreeMap<usize, Vec<semilla_verify::OtherConfig>> = set
            .steps
            .iter()
            .filter(|step| !semilla_verify::BodyOracle::full_list(&bodies, step))
            .map(|step| (step.index, semilla_verify::BodyOracle::other_configs(&bodies, step)))
            .collect();
        let configs = config_note(set, &log, &workspaces, &others);
        Ok(Checked {
            report,
            facts,
            configs,
            started,
        })
    }

    fn built(&self, before: &str, after: &str, name: &str) -> bool {
        let key = (before.to_string(), after.to_string());
        self.config_log
            .lock()
            .is_ok_and(|log| log.get(&key).is_some_and(|configs| configs.checked.iter().any(|checked| checked == name)))
    }

    fn check_list(at: At<'_>, code: &BuildCode, step: &Step) -> Result<()> {
        Self::oracle(at, code.clone()).check_list(step)
    }

    fn expand<F: FnOnce() -> Result<[Workspace; 2]>>(
        &self,
        at: At<'_>,
        code: BuildCode,
        step: &Step,
        view: ExpandView<'_>,
        trees: F,
    ) -> Result<String> {
        let units = self.expansions(at, code, step)?;
        let trees = trees()?;
        semilla_verify::expand::view(
            view.place,
            [&units[0], &units[1]],
            [&trees[0], &trees[1]],
            view.full,
            view.sides,
            view.again,
        )
        .map_err(|error| anyhow::anyhow!(error))
    }

    fn expand_macros<F: FnOnce() -> Result<MacroSides>>(&self, at: At<'_>, code: BuildCode, step: &Step, sides: F) -> Result<String> {
        let units = self.expansions(at, code, step)?;
        let (trees, map) = sides()?;
        let versions = semilla_verify::macros::Versions {
            units: [&units[0], &units[1]],
            trees: [&trees[0], &trees[1]],
            map: map.as_ref().map(|(pairs, origins)| semilla_verify::macros::TreeMap {
                pairs: pairs.as_slice(),
                origins: origins.as_ref(),
            }),
        };
        // [R127-7] The outcome of the check of the step is in the store by the digest of its inputs.
        let store = crate::recstore::PhaseDb::of(&at.repo.cache_dir(), &step.tree_before, &step.tree_after);
        Ok(semilla_verify::macros::Outcome::of_store(&versions, store.as_deref()).text())
    }

    fn body_hashes(at: At<'_>, code: BuildCode, tree: &str) -> Result<BTreeMap<String, String>> {
        let records = Self::oracle(at, code).records(tree, "n0")?;
        Ok(semilla_normal::body_hashes(&records))
    }

    /// Replaces the guessed external calls of the graph with the calls from the MIR, when the N0
    /// records of the tree are in the cache (design 10.2: full paths and signature badges).
    fn external_calls(at: At<'_>, code: &BuildCode, tree: &str, workspace: &Workspace, graph: &mut WorkspaceGraph) {
        // [R99.6-1] The records of the folder from the reader of the store: the one list in
        // memory (R86.3-2), with the result of `semilla_normal::read_records` (R88.2-1).
        use crate::recstore::RecordStore as _;
        use semilla_core::view::{GraphEdge, GraphEdgeKind, GraphNode, GraphNodeKind, Status};
        // The folder set of the tree. A command with `--no-build-code` reads no record of a
        // tree with changed build code.
        let Ok((root, marked)) = (NormalOracle {
            repo: at.repo.clone(),
            code: code.clone(),
            mode: at.mode,
            log: std::sync::Arc::default(),
            added: std::sync::Mutex::default(),
        })
        .root(tree) else {
            return;
        };
        let settings = semilla_host::cargo::settings_key(&root.join("build"), semilla_host::cargo::find_driver().ok().as_deref());
        let cache = root.join("mir").join(tree).join(format!("n0-s{settings}"));
        if !cache.join(".complete").exists() || (!marked && cache.join(crate::oracle::BUILD_CODE_FILE).exists()) {
            return;
        }
        let Ok(records) = crate::recstore::store().records(&cache) else {
            return;
        };
        let mut calls: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
        // [R99.6-1] The functions of the workspace whose file ends the file of a span, one time
        // for each file of a span, in the order of the items.
        let mut functions: BTreeMap<&str, Vec<&semilla_syntax::Item>> = BTreeMap::new();
        for record in &records {
            let Some(span) = &record.span else { continue };
            let candidates = functions.entry(span.file.as_str()).or_insert_with(|| {
                workspace
                    .items
                    .values()
                    .filter(|item| item.kind == semilla_syntax::ItemKind::Fn && span.file.ends_with(&item.file))
                    .collect()
            });
            let item = candidates
                .iter()
                .copied()
                .filter(|item| item.line_start <= span.line_start && span.line_start <= item.line_end)
                .min_by_key(|item| item.line_end - item.line_start);
            let Some(item) = item else { continue };
            for external in &record.externals {
                calls
                    .entry(item.path.clone())
                    .or_default()
                    .entry(external.path.clone())
                    .or_default()
                    .extend(external.badges.iter().cloned());
            }
        }
        if calls.is_empty() {
            return;
        }
        // The MIR knows the real calls of these functions: drop their guessed external edges.
        graph
            .edges
            .retain(|edge| !(edge.kind == GraphEdgeKind::Call && edge.to.starts_with("ext::") && calls.contains_key(&edge.from)));
        for (from, targets) in calls {
            for (path, badges) in targets {
                let id = format!("ext::{path}");
                match graph.nodes.iter_mut().find(|node| node.id == id) {
                    Some(node) => {
                        node.badges = node
                            .badges
                            .iter()
                            .cloned()
                            .chain(badges.iter().cloned())
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect();
                    }
                    None => graph.nodes.push(GraphNode {
                        id: id.clone(),
                        label: path.clone(),
                        kind: GraphNodeKind::External,
                        parent: None,
                        status: Status::Same,
                        changes: 0,
                        badges: badges.into_iter().collect(),
                        entry: false,
                        test: false,
                        file: None,
                    }),
                }
                graph.edges.push(GraphEdge {
                    from: from.clone(),
                    to: id,
                    kind: GraphEdgeKind::Call,
                    status: Status::Same,
                });
            }
        }
        // Remove the external nodes without an edge.
        let used: BTreeSet<String> = graph.edges.iter().map(|edge| edge.to.clone()).collect();
        graph.nodes.retain(|node| node.kind != GraphNodeKind::External || used.contains(&node.id));
    }
}

#[cfg(test)]
mod tests {
    // [R96.10-1] One oracle for the checks of a command: a second check with the same build code
    // state and mode reads the memos of the first one.
    // rule+ R96.10-1
    #[test]
    fn a_second_check_with_the_same_key_gets_the_same_oracle() {
        let mut slot = None;
        let one = super::reuse(&mut slot, "code mode".to_string(), || 1u32);
        let two = super::reuse(&mut slot, "code mode".to_string(), || 2u32);
        assert!(std::sync::Arc::ptr_eq(&one, &two) && *two == 1);
    }

    // [R96.10-1] The negative case: another key gets a new oracle, and the slot keeps it.
    // rule- R96.10-1
    #[test]
    fn a_check_with_another_key_gets_a_new_oracle() {
        let mut slot = None;
        let one = super::reuse(&mut slot, "code mode".to_string(), || 1u32);
        let other = super::reuse(&mut slot, "other code".to_string(), || 2u32);
        assert!(!std::sync::Arc::ptr_eq(&one, &other) && *other == 2);
        assert_eq!(*super::reuse(&mut slot, "other code".to_string(), || 3u32), 2);
    }
}
