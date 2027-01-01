use super::summary_line;
use super::{App, BTreeSet, BuildCode, ChangeSet, CheckResult, Options, Report};
use anyhow::{Result, bail};
use semilla_level::{Ask, At, Checked, Level as _};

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
        let pairs = self.tree_pairs(set)?;
        let trees: BTreeSet<String> = set.steps.iter().flat_map(|s| [s.tree_before.clone(), s.tree_after.clone()]).collect();
        // The head tree differs from the tree of the last step only in its
        // formatting when the check of the library accepts the empty mapping, as for each tree of
        // a session.
        let head_formatting_only = set.steps.last().is_some_and(|last| {
            self.tree_difference(&last.tree_after, &set.head_tree)
                .is_ok_and(|difference| difference.is_none())
        });
        let repo = self.repo.clone();
        let ask = Ask {
            at: At {
                repo: &repo,
                mode: self.mode,
            },
            no_bodies: self.no_bodies,
            set,
            code,
            skip: &skip,
            pairs,
            tools: self.tools_key(),
            options: Options {
                require_groups,
                derive_edits: true,
                head_formatting_only,
            },
        };
        let Checked {
            mut report,
            facts,
            configs,
            started,
        } = self.with_level(|app, level| {
            level.check(ask, || {
                trees.iter().try_for_each(|tree| {
                    let _span = semilla_core::tasks::span("the load of a syntax tree");
                    app.shared_workspace(tree).map(|_| ())
                })?;
                Ok(app.workspaces.clone())
            })
        })?;
        // The end of the check of a change set is on the time line.
        let _end_span = semilla_core::tasks::span("the end of the check of a change set");
        report.build_code = note;
        report.configs = configs.map(|note| semilla_core::report::ConfigNote { option_list, ..note });
        Self::check_timings(started);
        // Each step with a tree intent file shows its form, and no map of Semilla.
        self.put_tree_forms(set, &mut report.steps, &facts)?;
        report.phase = if self.no_bodies { "syntax".into() } else { "full".into() };
        report.finish();
        // A build with a limit of the sandbox missing comes first: code of the change set could
        // change the result. A file of the records folder that is not a record comes next.
        for (index, warning) in crate::ActiveLevel::build_warnings().into_iter().enumerate() {
            report.warnings.insert(index, warning);
        }
        report.warnings.extend(self.tool_warnings());
        Ok(Self::check_output(report))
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

    fn check_timings(started: std::time::Instant) {
        semilla_repo::timing::timing("verify the change set (with the body checks)", started);
        crate::ActiveLevel::print_times();
        semilla_core::timing::print_all();
    }

    fn check_output(report: Report) -> CheckResult {
        let _text_span = semilla_core::tasks::span("the text and the change tree of a check");
        let text = format!("{}{}", semilla_report::views::text_report(&report.steps), summary_line(&report));
        // The change tree of a change set is the tree of the tree intent files of
        // its steps: no syntax diff of Semilla. Each stored step has a file.
        let forms: Vec<(usize, &semilla_core::treeform::TreeForm)> = report
            .steps
            .iter()
            .filter_map(|step| step.tree.as_ref().map(|form| (step.step, form)))
            .collect();
        let tree = semilla_core::treeform::FormTree { forms }.tree();
        CheckResult { report, text, tree }
    }
}
