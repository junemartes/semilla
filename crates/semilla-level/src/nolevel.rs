//! [R160-9] The implementation of the boundary with no compiled level.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, bail};
use semilla_core::view::WorkspaceGraph;
use semilla_core::{Report, Step, StepReport};
use semilla_repo::buildcode::BuildCode;
use semilla_report::TargetHidden;
use semilla_report::linediff::StepLines;
use semilla_syntax::Workspace;

use crate::{Ask, At, Checked, ExpandView, Level, MacroSides, Used, Workspaces};

/// The answer to a question about expanded code: only a build gives the expansion records.
const NO_EXPANSION: &str = "this program has no compiled level, so it has no expansion records: `semilla expand` needs a build of the two trees";

/// [R160-9] A program with no compiled level: no build, no record, and no judgment of a
/// statement. The check of a change set gives the parts of a result that need no compiled code:
/// the line diff of each step and the organization checks. The questions about the store, the
/// records, the code that a target hides, and the list of build configurations have an empty
/// answer. A question about expanded code has an error.
#[derive(Default)]
pub struct NoLevel;

impl NoLevel {
    /// The result of one step: its line diff, or the error of a tree with no workspace.
    fn step(step: &Step, workspaces: &Workspaces) -> StepReport {
        let mut report = StepReport {
            step: step.index,
            intent: step.intent.clone(),
            ..Default::default()
        };
        let load = |tree: &str| workspaces.get(tree).ok_or_else(|| format!("no workspace for tree {tree}"));
        match load(&step.tree_before).and_then(|before| Ok((before, load(&step.tree_after)?))) {
            Ok((before, after)) => {
                let lines = StepLines::of(before, after);
                if !lines.files.is_empty() {
                    lines.report(step, &mut report);
                    report.changed_lines = lines.changed_lines();
                }
            }
            Err(error) => report.errors.push(error),
        }
        report
    }
}

impl Level for NoLevel {
    fn async_writes() {}

    fn join_writes() {}

    fn live_on() {}

    fn progress_lines(_cache: &Path, _trees: &[(usize, String)]) -> Vec<String> {
        Vec::new()
    }

    fn clean_store(_cache: &Path, _used: Used) -> Result<usize> {
        Ok(0)
    }

    fn build_warnings() -> Vec<String> {
        Vec::new()
    }

    fn print_times() {}

    fn target_hidden(_sides: [&Workspace; 2], _cfg: &str) -> Vec<TargetHidden> {
        Vec::new()
    }

    fn check<F: FnOnce() -> Result<Workspaces>>(&mut self, ask: Ask<'_>, load: F) -> Result<Checked> {
        let workspaces = load()?;
        let started = std::time::Instant::now();
        let mut report = Report {
            steps: ask.set.steps.iter().map(|step| Self::step(step, &workspaces)).collect(),
            ..Default::default()
        };
        semilla_report::organize::chain(ask.set, &mut report, ask.options);
        semilla_report::organize::check(ask.set, &report.steps.clone(), &mut report, ask.options);
        report.finish();
        Ok(Checked {
            report,
            configs: None,
            workspaces,
            started,
        })
    }

    fn built(&self, _before: &str, _after: &str, _name: &str) -> bool {
        false
    }

    fn check_list(_at: At<'_>, _code: &BuildCode, _step: &Step) -> Result<()> {
        Ok(())
    }

    fn expand<F: FnOnce() -> Result<[Workspace; 2]>>(
        &self,
        _at: At<'_>,
        _code: BuildCode,
        _step: &Step,
        _view: ExpandView<'_>,
        _trees: F,
    ) -> Result<String> {
        bail!(NO_EXPANSION)
    }

    fn expand_macros<F: FnOnce() -> Result<MacroSides>>(&self, _at: At<'_>, _code: BuildCode, _step: &Step, _sides: F) -> Result<String> {
        bail!(NO_EXPANSION)
    }

    fn body_hashes(_at: At<'_>, _code: BuildCode, _tree: &str) -> Result<BTreeMap<String, String>> {
        Ok(BTreeMap::new())
    }

    fn external_calls(_at: At<'_>, _code: &BuildCode, _tree: &str, _workspace: &Workspace, _graph: &mut WorkspaceGraph) {}
}
