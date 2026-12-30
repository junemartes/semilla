use super::summary_line;
use super::{
    App, BTreeMap, BTreeSet, BuildCode, ChangeSet, CheckResult, NormalOracle, Options, Report, Step, StepOutcome, Workspace, mark_not_checked,
    mark_tree, reuse,
};
use anyhow::{Context, Result, bail};
use semilla_compiled::confignote::config_note;
use semilla_compiled::guard::Guard;
use semilla_compiled::stepmemo::StepMemo;

impl App {
    /// Checks a change set, or one step of it, with the build code state of the full change set.
    /// Each stored step must have a tree intent file.
    pub(super) fn check_set_with(&mut self, set: &ChangeSet, require_groups: bool, code: &BuildCode) -> Result<CheckResult> {
        Self::require_tree_intents(set)?;
        // The list of the option of a reviewer command replaces the list of each step.
        let option_list = semilla_repo::configs::overrides(set).unwrap_or_default();
        let mut set = semilla_repo::configs::listed(set);
        // A step between two trees with no cargo package has no compiled code to compare.
        for step in &mut set.steps {
            step.syntax_only |= !self.repo.has_manifest(&step.tree_before)? && !self.repo.has_manifest(&step.tree_after)?;
        }
        let set = &set;
        // A command with `--no-build-code` does not check a step that uses a tree with changed
        // build code. Such a step gets its syntax facts, with no MIR data.
        let note = code.note(self.mode.runs_build_code());
        let skip: BTreeSet<usize> = note
            .as_ref()
            .map_or_default(semilla_core::report::BuildCodeNote::not_checked)
            .into_iter()
            .collect();
        let log = self.config_log.clone();
        let normal = self.check_normal(code, &log);
        // A command with no build reads the front end records of the store.
        let reader = NormalOracle {
            repo: self.repo.clone(),
            code: code.clone(),
            mode: self.mode,
            log: std::sync::Arc::default(),
            added: std::sync::Mutex::default(),
        };
        if let Some(oracle) = &normal {
            self.put_tree_pairs(set, oracle)?;
        }
        self.put_tree_pairs(set, &reader)?;
        let bodies = Guard {
            inner: normal.as_deref(),
            stored: &reader,
            skip: &skip,
            code,
        };
        self.check_lists(set, &skip, code)?;
        let trees: BTreeSet<String> = set.steps.iter().flat_map(|s| [s.tree_before.clone(), s.tree_after.clone()]).collect();
        // The key of a step result has each input of the step check that is not in the step.
        let stored = self.stored_steps(set, &skip, code, &log);
        let mut memo = StepMemo {
            results: std::mem::take(&mut self.step_memo),
            inputs: format!("{:?} {} {skip:?} {code:?}", self.mode, self.no_bodies),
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
        // The head tree differs from the tree of the last step only in its
        // formatting when the check of the library accepts the empty mapping, as for each tree of
        // a session.
        let head_formatting_only = set.steps.last().is_some_and(|last| {
            self.tree_difference(&last.tree_after, &set.head_tree)
                .is_ok_and(|difference| difference.is_none())
        });
        let Checked {
            mut report,
            mut outcomes,
            started,
            cache,
        } = CheckRun {
            set,
            bodies: &bodies,
            memo: &mut memo,
            normal: &normal,
            to_build,
            trees: &trees,
            require_groups,
            head_formatting_only,
        }
        .run(self)?;
        self.step_memo = memo.results;
        // The end of the check of a change set is on the time line.
        let _end_span = semilla_core::tasks::span("the end of the check of a change set");
        CheckMarks {
            set,
            code,
            note: note.as_ref(),
            skip: &skip,
            cache: &cache,
        }
        .apply(&mut report, &mut outcomes);
        report.build_code = note;
        // The configurations outside the list of each step with a list that is not the
        // full list: they name the option for each condition that the list does not cover.
        let others: BTreeMap<usize, Vec<semilla_verify::OtherConfig>> = set
            .steps
            .iter()
            .filter(|step| !semilla_verify::BodyOracle::full_list(&bodies, step))
            .map(|step| (step.index, semilla_verify::BodyOracle::other_configs(&bodies, step)))
            .collect();
        report.configs = config_note(set, &log, &cache, &others).map(|note| semilla_core::report::ConfigNote { option_list, ..note });
        Self::check_timings(started);
        // The test rule of `tests` groups needs the test items of all trees.
        let test_items: BTreeSet<String> = cache
            .values()
            .flat_map(|ws| ws.items.values().filter(|i| ws.test_code(&i.path) == Some(true)).map(|i| i.path.clone()))
            .collect();
        semilla_report::organize::check_test_groups(set, &test_items, &mut report);
        // Each step with a tree intent file shows its form, and no map of Semilla.
        self.put_tree_forms(set, report.steps.iter_mut().chain(outcomes.iter_mut().map(|outcome| &mut outcome.report)))?;
        report.phase = if self.no_bodies { "syntax".into() } else { "full".into() };
        report.finish();
        // A build with a limit of the sandbox missing comes first: code of the change set could
        // change the result. A file of the records folder that is not a record comes next.
        for (index, warning) in semilla_compiled::oracle::build_warnings().into_iter().enumerate() {
            report.warnings.insert(index, warning);
        }
        report.warnings.extend(self.tool_warnings());
        Ok(Self::check_output(set, report))
    }
    fn require_tree_intents(set: &ChangeSet) -> Result<()> {
        if let Some(step) = set.steps.iter().find(|step| step.agent.tree_intent.is_none()) {
            bail!(
                "step {} {} has no tree intent file `.semilla/intent/step.intent`: an earlier version of Semilla stored it, and Semilla checks only a step with a tree intent file",
                step.index,
                semilla_core::text::quoted(&step.intent)
            );
        }
        Ok(())
    }

    fn check_lists(&self, set: &ChangeSet, skip: &BTreeSet<usize>, code: &BuildCode) -> Result<()> {
        // A feature of the list that no tree of a step has is an error of the command.
        if !self.no_bodies {
            let oracle = NormalOracle {
                repo: self.repo.clone(),
                code: code.clone(),
                mode: self.mode,
                log: std::sync::Arc::default(),
                added: std::sync::Mutex::default(),
            };
            set.steps
                .iter()
                .filter(|step| !skip.contains(&step.index))
                .try_for_each(|step| oracle.check_list(step))?;
        }
        Ok(())
    }

    fn check_timings(started: std::time::Instant) {
        semilla_repo::timing::timing("verify the change set (with the body checks)", started);
        // The parts of that time.
        semilla_compiled::oracle::MARK_TIME.print("give the records to the build configuration rules");
        semilla_compiled::oracle::N0_TIME.print("compare the bodies at N0");
        semilla_compiled::oracle::FORM_TIME.print("read the forms of the body checks");
        semilla_compiled::oracle::STD_FORM_TIME.print("read the forms of the callees of the body checks");
        semilla_compiled::oracle::SOLVE_TIME.print("run the body checks");
        // The count of the forms that loaded on need.
        let loaded = semilla_normal::lazy::LOADED.swap(0, std::sync::atomic::Ordering::Relaxed);
        if loaded > 0 {
            semilla_core::timing::count(semilla_compiled::recstore::READ_PHASE, "forms loaded on need", loaded);
        }
        semilla_compiled::recstore::count_work();
        semilla_core::timing::print_all();
    }

    fn check_output(set: &ChangeSet, report: Report) -> CheckResult {
        let _text_span = semilla_core::tasks::span("the text and the change tree of a check");
        let text = format!("{}{}", semilla_report::views::text_report(&report.steps), summary_line(&report));
        // The change tree of a change set is the tree of the tree intent files of
        // its steps: no syntax diff of Semilla. Each stored step has a file.
        let forms: Vec<(usize, &semilla_core::treeform::TreeForm)> = report
            .steps
            .iter()
            .filter_map(|step| step.tree.as_ref().map(|form| (step.step, form)))
            .collect();
        let mut tree = semilla_core::treeform::FormTree { forms }.tree();
        if let Some(note) = &report.build_code {
            // The tree of one step has no step numbers on its nodes.
            let lone = match set.steps.as_slice() {
                [step] => Some(step.index),
                _ => None,
            };
            mark_tree(&mut tree, note, lone);
        }
        CheckResult { report, text, tree }
    }
    fn check_normal(&mut self, code: &BuildCode, log: &semilla_compiled::oracle::ConfigLog) -> Option<std::sync::Arc<NormalOracle>> {
        let oracle_key = format!("{code:?} {:?}", self.mode);
        if self.no_bodies {
            None
        } else {
            let (repo, mode) = (self.repo.clone(), self.mode);
            Some(reuse(&mut self.oracle, oracle_key, || NormalOracle {
                repo,
                code: code.clone(),
                mode,
                log: log.clone(),
                added: std::sync::Mutex::default(),
            }))
        }
    }
}

struct CheckMarks<'a> {
    set: &'a ChangeSet,
    code: &'a BuildCode,
    note: Option<&'a semilla_core::report::BuildCodeNote>,
    skip: &'a BTreeSet<usize>,
    cache: &'a BTreeMap<String, std::sync::Arc<Workspace>>,
}

impl CheckMarks<'_> {
    fn apply(&self, report: &mut Report, outcomes: &mut [StepOutcome]) {
        let Self { note, skip, .. } = *self;
        for step in report
            .steps
            .iter_mut()
            .chain(outcomes.iter_mut().map(|outcome| &mut outcome.report))
            .filter(|step| skip.contains(&step.step))
        {
            let change = note
                .as_ref()
                .and_then(|note| note.changes.iter().find(|change| change.steps.contains(&step.step)))
                .map_or(step.step, |change| change.step);
            mark_not_checked(step, &format!("build code changed in step {change}"));
        }
        // Each proof of a step that used changed build code has the mark. The facts for a
        // build code file of the step go first in each output.
        for step in report.steps.iter_mut().chain(outcomes.iter_mut().map(|outcome| &mut outcome.report)) {
            self.mark_step(step);
        }
    }
    fn mark_step(&self, step: &mut semilla_core::StepReport) {
        let Self { set, code, note, cache, .. } = *self;
        let mark = note.as_ref().and_then(|note| note.mark_of(step.step));
        let paths = code.change_paths(step.step);
        for fact in &mut step.facts {
            fact.build_code = mark;
            fact.build_code_change = fact.file.as_ref().is_some_and(|file| paths.contains(file));
        }
        for claim in &mut step.claims {
            claim.build_code = mark;
        }
        // A build code change shows its diff. A fact of an item has no content: the first
        // such fact of a file gets the change of the file.
        let Some(trees) = set.steps.iter().find(|change| change.index == step.step).and_then(|change| {
            cache
                .get(&change.tree_before)
                .map(|ws| &**ws)
                .zip(cache.get(&change.tree_after).map(|ws| &**ws))
        }) else {
            return;
        };
        let mut seen: BTreeSet<String> = step
            .facts
            .iter()
            .filter(|fact| fact.build_code_change && fact.content.is_some())
            .filter_map(|fact| fact.file.clone())
            .collect();
        step.facts
            .iter_mut()
            .filter(|fact| fact.build_code_change && fact.content.is_none())
            .for_each(|fact| {
                let Some(file) = fact.file.clone().filter(|file| seen.insert(file.clone())) else {
                    return;
                };
                let text = |ws: &Workspace| ws.other_files.get(&file).or_else(|| ws.rust_files.get(&file)).cloned();
                let size = |ws: &Workspace| ws.files.get(&file).map(|entry| entry.size);
                let (old, new) = (text(trees.0), text(trees.1));
                fact.content = Some(semilla_syntax::datafiles::content_change(
                    old.as_deref(),
                    new.as_deref(),
                    size(trees.0),
                    size(trees.1),
                ));
            });
    }
}

struct Checked {
    report: Report,
    outcomes: Vec<StepOutcome>,
    started: std::time::Instant,
    cache: BTreeMap<String, std::sync::Arc<Workspace>>,
}

struct CheckRun<'a> {
    set: &'a ChangeSet,
    bodies: &'a Guard<'a>,
    memo: &'a mut StepMemo,
    normal: &'a Option<std::sync::Arc<NormalOracle>>,
    to_build: Vec<&'a Step>,
    trees: &'a BTreeSet<String>,
    require_groups: bool,
    head_formatting_only: bool,
}

impl CheckRun<'_> {
    fn run(self, app: &mut App) -> Result<Checked> {
        let Self {
            set,
            bodies,
            memo,
            normal,
            to_build,
            trees,
            require_groups,
            head_formatting_only,
        } = self;
        let exprs = semilla_verify::NoOracle;
        std::thread::scope(|scope| -> Result<_> {
            if let (Some(normal), false) = (normal, to_build.is_empty()) {
                scope.spawn(move || Self::start_steps(normal, to_build));
            }
            trees.iter().try_for_each(|tree| {
                let _span = semilla_core::tasks::span("the load of a syntax tree");
                app.shared_workspace(tree).map(|_| ())
            })?;
            let cache = app.workspaces.clone();
            // The check of a step makes its own copy of its two workspaces (it puts the
            // name records into the copy); each other reader reads the shared value.
            let mut load = |tree: &str| cache.get(tree).cloned().with_context(|| format!("no workspace for tree {tree}"));
            let started = std::time::Instant::now();
            let (report, outcomes) = semilla_verify::verify_changeset_shared(
                set,
                &mut load,
                &mut (bodies, &exprs, memo),
                Options {
                    require_groups,
                    derive_edits: true,
                    head_formatting_only,
                },
            );
            Ok(Checked {
                report,
                outcomes,
                started,
                cache,
            })
        })
    }
    fn start_steps(normal: &NormalOracle, steps: Vec<&Step>) {
        for step in steps {
            normal.start_step(step);
        }
    }
}
