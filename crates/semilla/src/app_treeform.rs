//! [R138-2] [R138-5] [R139-1] The form of each stored step with a tree intent file in the result
//! of a check (design 138, 139). A reader checks such a step from what is stored: the two trees and
//! the text of the file. The check of the library runs again on them. Its result line, the frame of
//! its review view, and the judgment of each statement (the compiled level, given to the
//! statements by the pairs of the check at the places that the records of the driver give each
//! body) replace the typed result of the step: the step has no fact, no typed statement, no
//! proposal, and no map of Semilla.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use semilla_core::treeform::TreeForm;
use semilla_core::treejudge::{Judge, Lines, PairPlaces};
use semilla_core::{ChangeSet, IntentFile, Step, StepReport};

use super::App;
use crate::oracle::NormalOracle;

/// The key of a checked tree intent file: the old tree, the new tree, and the text of the file.
type FormKey = (String, String, String);

/// A checked tree intent file: its form, the pairs that are not kept (the map of the judgment),
/// and each pair (the pairs of the bodies, R140-1).
type Checked = (TreeForm, Vec<PairPlaces>, Arc<Vec<PairPlaces>>);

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
        let (mut form, pairs, _) = self.tree_form(step, file)?;
        form.changed_lines = report.changed_lines;
        form.judgment = Judge {
            report,
            pairs: &pairs,
            statements: &form.statements,
        }
        .judgment();
        *report = TreeStep { report }.reduced(form);
        Ok(true)
    }

    /// [R140-1] Gives the oracle the pairs of each step with a tree intent file: they pair the
    /// bodies of the compare of the step.
    pub(crate) fn put_tree_pairs(&mut self, set: &ChangeSet, oracle: &NormalOracle) -> Result<()> {
        set.steps.iter().try_for_each(|step| {
            let Some(file) = &step.agent.tree_intent else {
                return Ok(());
            };
            let (_, _, all) = self.tree_form(step, file)?;
            oracle.put_tree_pairs((step.tree_before.clone(), step.tree_after.clone(), file.text.clone()), all);
            Ok(())
        })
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
            statements: TreeStep::numbers(&frame),
            frame,
            ..TreeForm::default()
        };
        let all = TreeStep::with_copies(pairs.iter().map(TreeStep::all_places).collect());
        let checked = (form, pairs.iter().filter_map(TreeStep::places).collect(), Arc::new(all));
        self.tree_forms.0.insert(key, checked.clone());
        Ok(checked)
    }
}

/// [R140-2] The kinds of the statements that write only comments and docs.
const NO_CODE: [&str; 3] = ["comment", "text", "doc"];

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

    /// [R140-2] The number of each statement of the file: the contents of the frame name each
    /// statement as `[N]` at the start of its line.
    fn numbers(frame: &str) -> Vec<usize> {
        let numbers: std::collections::BTreeSet<usize> = frame
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix('[')?.split_once("] ")?.0.parse().ok())
            .collect();
        numbers.into_iter().collect()
    }

    /// The statements and the places of a pair that is not kept, for the judgment. A statement
    /// that writes only comments and docs (`comment`, `text`, `doc`) has no code: its pairs are
    /// never the place of a compiled difference and never a cause.
    fn places(pair: &semilla_transform::Pair) -> Option<PairPlaces> {
        let code: Vec<usize> = pair
            .statements
            .iter()
            .filter(|statement| !NO_CODE.contains(&statement.kind.as_str()))
            .map(|statement| statement.number)
            .filter(|number| *number > 0)
            .collect();
        let all = PairPlaces {
            statements: code,
            ..TreeStep::all_places(pair)
        };
        (pair.kind != semilla_transform::PairKind::Kept && !all.statements.is_empty()).then_some(all)
    }

    /// [R141-5] Marks each pair inside the new places of a copied pair as a pair of the copy.
    fn with_copies(mut all: Vec<PairPlaces>) -> Vec<PairPlaces> {
        let copies: Vec<Lines> = all
            .iter()
            .filter(|pair| pair.copy)
            .flat_map(|pair| pair.places.iter().filter(|place| !place.old).cloned())
            .collect();
        for pair in &mut all {
            let mut new = pair.places.iter().filter(|place| !place.old).peekable();
            let inside = new.peek().is_some() && new.all(|place| copies.iter().any(|copy| place.inside(copy)));
            pair.copy |= inside;
        }
        all
    }

    /// The statements and the places of a pair.
    fn all_places(pair: &semilla_transform::Pair) -> PairPlaces {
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
        PairPlaces {
            statements,
            places: side(true, &pair.old).into_iter().chain(side(false, &pair.new)).collect(),
            copy: pair.kind == semilla_transform::PairKind::Copied,
        }
    }
}
