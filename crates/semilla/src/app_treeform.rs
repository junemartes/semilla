//! [R138-2] [R138-5] The form of each stored step with a tree intent file in the result of a
//! check (design 138). A reader checks such a step from what is stored: the two trees and the
//! text of the file. The check of the library runs again on them. Its result line, the frame of
//! its review view, and the judgment of each statement (the compiled level, given to the
//! statements by the pairs of the check) replace the typed result of the step: the step has no
//! fact, no typed statement, no proposal, and no map of Semilla.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use semilla_core::treeform::TreeForm;
use semilla_core::treejudge::{Judge, Lines, PairPlaces};
use semilla_core::{ChangeSet, IntentFile, Step, StepReport};
use semilla_syntax::Workspace;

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
        let bodies = self.body_lines(step, report)?;
        form.changed_lines = report.changed_lines;
        form.judgment = Judge {
            report,
            pairs: &pairs,
            bodies: &bodies,
        }
        .judgment();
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

    /// The lines of the body of each compiled difference of a step, by its place.
    fn body_lines(&mut self, step: &Step, report: &StepReport) -> Result<BTreeMap<String, Lines>> {
        let Some(compiled) = &report.compiled else {
            return Ok(BTreeMap::new());
        };
        let sides = [self.shared_workspace(&step.tree_after)?, self.shared_workspace(&step.tree_before)?];
        Ok(compiled
            .differences
            .iter()
            .filter_map(|difference| Some((difference.place.clone(), TreeStep::body(&sides, &difference.body, &difference.place)?)))
            .collect())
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

    /// The name of a body with no generic arguments: `a::B::<'a, K>::f` gives `a::B::f`.
    fn plain_name(name: &str) -> String {
        let (mut out, mut depth) = (String::new(), 0usize);
        name.split_inclusive(['<', '>']).for_each(|part| {
            let opens = part.ends_with('<') && part.ends_with("::<");
            let text = part.strip_suffix("::<").unwrap_or(part);
            if depth == 0 {
                out.push_str(text);
            }
            depth = match (opens || (depth > 0 && part.ends_with('<')), part.ends_with('>')) {
                (true, _) => depth + 1,
                (false, true) if depth > 0 => depth - 1,
                _ => depth,
            };
        });
        out
    }

    /// The lines of a body by its name and its place (`FILE:LINE` on the new side, else on
    /// the old side): the smallest item of the file whose lines hold the line and whose path is
    /// the name of the body or a part of it; with no such item, the smallest item of the new
    /// side whose lines hold the line.
    fn body(sides: &[std::sync::Arc<Workspace>; 2], name: &str, place: &str) -> Option<Lines> {
        let plain = TreeStep::plain_name(name);
        let name = plain.as_str();
        let (file, line) = place.rsplit_once(':')?;
        let line: usize = line.parse().ok()?;
        let pick = |side: &Workspace, old: bool, named: bool| {
            side.items
                .values()
                .filter(|item| item.file == file && item.line_start <= line && line <= item.line_end)
                .filter(|item| !named || name == item.path || name.starts_with(&format!("{}::", item.path)))
                .min_by_key(|item| item.line_end - item.line_start)
                .map(|item| Lines {
                    old,
                    file: file.to_string(),
                    first: item.line_start,
                    last: item.line_end,
                })
        };
        pick(&sides[0], false, true)
            .or_else(|| pick(&sides[1], true, true))
            .or_else(|| pick(&sides[0], false, false))
    }
}

#[cfg(test)]
mod tests {
    use super::TreeStep;

    #[test]
    fn the_plain_name_of_a_body_has_no_generic_arguments() {
        assert_eq!(
            TreeStep::plain_name("indexmap::map::core::RefMut::<'a, K, V>::swap_indices"),
            "indexmap::map::core::RefMut::swap_indices"
        );
        assert_eq!(TreeStep::plain_name("a::B::<Vec<u8>, C>::f::{closure#0}"), "a::B::f::{closure#0}");
        // Negative: a name with no generic arguments stays.
        assert_eq!(TreeStep::plain_name("shop::total"), "shop::total");
    }
}
