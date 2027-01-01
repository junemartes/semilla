//! The equivalence check of the bodies with a line (`equiv::apply`): the queries, the results
//! of each body, and the lines of the flow report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::FlowReport;

use super::{BodyCheck, Query, Verdict, joined};

/// Asks the oracle for the checks of the bodies with a line, and adds the lines of the output.
pub(crate) fn apply(input: &crate::StepInput, oracle: &(impl crate::BodyOracle + ?Sized), outcome: &mut crate::StepOutcome, checks: &[BodyCheck]) {
    let Some(mut flow) = outcome.report.flow.take() else { return };
    let renames: BTreeMap<String, String> = outcome.renames.items.iter().map(|(old, new)| (old.clone(), new.clone())).collect();
    let mut run = EquivRun::new(checks);
    let (queries, owner) = run.queries();
    if queries.is_empty() {
        outcome.report.flow = Some(flow);
        return;
    }
    let answers = oracle.equivalence(input.step, &renames, &queries);
    run.take_answers(&queries, &owner, answers);
    run.body_lines(outcome, &mut flow);
    run.nested_lines(&mut flow);
    outcome.report.flow = Some(flow);
}

/// The result of one configuration of a body: the configuration and the verdict.
type BodyResult = (String, Verdict);

/// The state of the equivalence check of the bodies of one step.
struct EquivRun<'c> {
    checks: &'c [BodyCheck],
    /// The results of each body.
    body_results: Vec<Vec<BodyResult>>,
}

impl<'c> EquivRun<'c> {
    fn new(checks: &'c [BodyCheck]) -> EquivRun<'c> {
        EquivRun {
            checks,
            body_results: vec![Vec::new(); checks.len()],
        }
    }

    /// The queries: each pair of each body. The owner of each query: the body.
    fn queries(&self) -> (Vec<Query>, Vec<usize>) {
        let mut queries: Vec<Query> = Vec::new();
        let mut owner: Vec<usize> = Vec::new();
        for (index, check) in self.checks.iter().enumerate() {
            for (config, old, new) in &check.pairs {
                queries.push(Query {
                    config: config.clone(),
                    old: old.clone(),
                    new: new.clone(),
                });
                owner.push(index);
            }
        }
        (queries, owner)
    }

    /// The results of each body.
    fn take_answers(&mut self, queries: &[Query], owner: &[usize], answers: Vec<Option<Verdict>>) {
        for ((query, index), answer) in queries.iter().zip(owner).zip(answers) {
            self.body_results[*index].extend(answer.map(|verdict| (query.config.clone(), verdict)));
        }
    }

    /// Adds the result of each body to its line, its `status --verbose` lines, and the
    /// verdicts of the outcome.
    fn body_lines(&self, outcome: &mut crate::StepOutcome, flow: &mut FlowReport) {
        for (index, check) in self.checks.iter().enumerate() {
            let results = &self.body_results[index];
            if results.is_empty() {
                continue;
            }
            // [R77.1-2] The results of the body.
            outcome
                .verdicts
                .entry(flow.bodies[check.index].name.clone())
                .or_default()
                .extend(results.iter().cloned());
            let body = &mut flow.bodies[check.index];
            let _ = write!(body.line, "; {}", joined(results));
            body.details.extend(answer_details(results));
        }
    }

    /// R71.2-1: the result of an item adds up over the bodies of the item. The line of a body of
    /// the item with no change names the nested bodies that change (a closure, a constant block):
    /// "with its nested bodies: MIR changes in `shop::f::{closure#0}`". Each body keeps its own
    /// result.
    fn nested_lines(&self, flow: &mut FlowReport) {
        let changes = |results: &[BodyResult]| results.iter().any(|(_, verdict)| verdict.changes());
        for (check, results) in self.checks.iter().zip(&self.body_results) {
            if results.is_empty() || changes(results) {
                continue;
            }
            let prefix = format!("{}::{{", check.name);
            let names: Vec<String> = self
                .checks
                .iter()
                .zip(&self.body_results)
                .filter(|(found, results)| found.item.is_some() && found.item == check.item && found.name.starts_with(&prefix) && changes(results))
                .map(|(found, _)| format!("`{}`", found.name))
                .collect();
            if !names.is_empty() {
                let _ = write!(
                    flow.bodies[check.index].line,
                    "; with its nested bodies: MIR changes in {}",
                    names.join(", ")
                );
            }
        }
    }
}

/// `status --verbose`: the result of a body, once for each configuration and text.
fn answer_details(results: &[BodyResult]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    results
        .iter()
        .map(|(config, verdict)| format!("equivalence (in {config}): {}{}", verdict.word(), verdict.rest(false)))
        .filter(|line| seen.insert(line.clone()))
        .collect()
}
