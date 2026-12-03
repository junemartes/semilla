//! [R138-2] [R138-5] [R139-1] The form of each stored step with a tree intent file in the result
//! of a check (design 138, 139). A reader checks such a step from what is stored: the two trees and
//! the text of the file. The check of the library runs again on them. Its result line, the frame of
//! its review view, and the judgment of each statement (the compiled level, given to the
//! statements by the pairs of the check at the places that the records of the driver give each
//! body) replace the typed result of the step: the step has no fact, no typed statement, no
//! proposal, and no map of Semilla.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use semilla_core::treeform::TreeForm;
use semilla_core::treejudge::{Judge, Lines, PairPlaces};
use semilla_core::{ChangeSet, IntentFile, Step, StepReport};

use super::App;

/// The key of a checked tree intent file: the old tree, the new tree, and the text of the file.
type FormKey = (String, String, String);

/// The form and the pairs that are not kept of a checked tree intent file.
type Checked = (TreeForm, Vec<PairPlaces>);

/// The checked tree intent files of this process, by their key.
#[derive(Default)]
pub(crate) struct TreeForms(BTreeMap<FormKey, Checked>);

impl App {
    /// Replaces the result of each step with a tree intent file by its form. A step whose stored
    /// file no longer gives `EQUAL` on its stored trees is an error of the store.
    pub(crate) fn put_tree_forms<'r>(&mut self, set: &ChangeSet, mut reports: impl Iterator<Item = &'r mut StepReport>) -> Result<()> {
        reports.try_for_each(|report| match set.steps.iter().find(|step| step.index == report.step) {
            Some(step) => self.put_tree_form(step, report).map(|_| ()),
            None => Ok(()),
        })
    }

    /// Replaces the result of one step by its form when the step has a tree intent file. True
    /// when it has one.
    pub(crate) fn put_tree_form(&mut self, step: &Step, report: &mut StepReport) -> Result<bool> {
        let Some(file) = &step.agent.tree_intent else {
            return Ok(false);
        };
        let (mut form, pairs) = self.tree_form(step, file)?;
        form.changed_lines = report.changed_lines;
        form.judgment = Judge { report, pairs: &pairs }.judgment();
        *report = TreeStep { report }.reduced(form);
        Ok(true)
    }

    /// The form and the pairs of one step, from the memo of this process or from a new check.
    fn tree_form(&mut self, step: &Step, file: &IntentFile) -> Result<Checked> {
        let key = (step.tree_before.clone(), step.tree_after.clone(), file.text.clone());
        if let Some(checked) = self.tree_forms.0.get(&key) {
            return Ok(checked.clone());
        }
        let load = |tree: &str| -> Result<semilla_transform::Files> {
            let folder = self.repo.materialize(tree)?;
            semilla_transform::Files::load(&folder).with_context(|| format!("cannot read the files of the tree {tree}"))
        };
        let (old, new) = (load(&step.tree_before)?, load(&step.tree_after)?);
        let verdict = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &file.text,
        }
        .check();
        let (true, Some(frame), Some(pairs)) = (verdict.accepted(), verdict.frame(), verdict.pairs()) else {
            bail!(
                "the store is not valid: step {} has the tree intent file `{}`, and its check on the stored trees no longer gives `EQUAL`: {}",
                step.index,
                file.path,
                verdict.result_line()
            );
        };
        let form = TreeForm {
            path: file.path.clone(),
            result: verdict.result_line().to_string(),
            frame,
            ..TreeForm::default()
        };
        let checked = (form, pairs.iter().filter_map(TreeStep::places).collect());
        self.tree_forms.0.insert(key, checked.clone());
        Ok(checked)
    }
}

/// The result of a check of one step with a tree intent file.
struct TreeStep<'r> {
    report: &'r StepReport,
}

impl TreeStep<'_> {
    /// The result with the form: the parts of the step that do not come from a map (the errors,
    /// the line diff) stay; each fact, statement, proposal, and line of a map goes.
    fn reduced(&self, form: TreeForm) -> StepReport {
        let report = self.report;
        StepReport {
            step: report.step,
            intent: report.intent.clone(),
            after_commit: report.after_commit,
            errors: report.errors.clone(),
            changed_lines: report.changed_lines,
            hunks: report.hunks.clone(),
            own_diff: report.own_diff,
            diff_trees: report.diff_trees.clone(),
            names_gap: report.names_gap.clone(),
            tree: Some(form),
            ..StepReport::default()
        }
    }

    /// The statements and the places of a pair that is not kept.
    fn places(pair: &semilla_transform::Pair) -> Option<PairPlaces> {
        let statements: Vec<usize> = pair
            .statements
            .iter()
            .map(|statement| statement.number)
            .filter(|number| *number > 0)
            .collect();
        let side = |old: bool, places: &[semilla_transform::Place]| -> Vec<Lines> {
            places
                .iter()
                .map(|place| Lines {
                    old,
                    file: place.file.clone(),
                    first: place.lines.0,
                    last: place.lines.1,
                })
                .collect()
        };
        (pair.kind != semilla_transform::PairKind::Kept && !statements.is_empty()).then(|| PairPlaces {
            statements,
            places: side(true, &pair.old).into_iter().chain(side(false, &pair.new)).collect(),
        })
    }
}
