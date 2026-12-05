//! The equivalence check of the bodies with a line (`equiv::apply`): the queries, the results
//! of each body, and the lines of the flow report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::FlowReport;

use super::{Answer, BUDGET_CAUSE, BodyCheck, Query, SAFETY_CAUSE, Verdict, add_test, cause_text, joined, reach_lines};

/// Asks the oracle for the checks of the bodies with a line, and adds the lines of the output.
pub(crate) fn apply(input: &crate::StepInput, oracle: &(impl crate::BodyOracle + ?Sized), outcome: &mut crate::StepOutcome, checks: &[BodyCheck]) {
    let Some(mut flow) = outcome.report.flow.take() else { return };
    let (before, after) = (input.before, input.after);
    let renames: BTreeMap<String, String> = outcome.renames.items.iter().map(|(old, new)| (old.clone(), new.clone())).collect();
    let mut run = EquivRun::new(checks);
    let (queries, owner) = run.queries();
    if queries.is_empty() {
        outcome.report.flow = Some(flow);
        reach_lines(input, oracle, outcome);
        return;
    }
    let mut answers = oracle.equivalence(input.step, &renames, &queries);
    // The source text and the line of each cause (design 61.10, C2).
    for answer in answers.iter_mut().flatten() {
        if let Verdict::NotDecided(cause) = &answer.verdict {
            answer.verdict = Verdict::NotDecided(cause_text(cause, before, after).0);
        }
    }
    run.take_answers(&queries, &owner, answers);
    flow.equivalence = BTreeMap::new();
    run.body_lines(outcome, &mut flow);
    run.nested_lines(&mut flow);
    run.stop_lines(input, oracle, outcome.report.step, &mut flow);
    run.add_tests(&mut flow);
    outcome.report.flow = Some(flow);
    reach_lines(input, oracle, outcome);
}

/// The result of one configuration of a body: the configuration, the verdict, and the answer.
type BodyResult = (String, Verdict, Option<Answer>);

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
                    variant: None,
                });
                owner.push(index);
            }
        }
        (queries, owner)
    }
    /// The results of each body.
    fn take_answers(&mut self, queries: &[Query], owner: &[usize], answers: Vec<Option<Answer>>) {
        for ((query, index), answer) in queries.iter().zip(owner).zip(answers) {
            let Some(answer) = answer else { continue };
            self.body_results[*index].push((query.config.clone(), answer.verdict.clone(), Some(answer)));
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
            let plain: Vec<(String, Verdict)> = results.iter().map(|(config, verdict, _)| (config.clone(), verdict.clone())).collect();
            // [R77.1-2] The results of the body for the coverage of the claims.
            outcome
                .verdicts
                .entry(flow.bodies[check.index].name.clone())
                .or_default()
                .extend(plain.iter().cloned());
            let body = &mut flow.bodies[check.index];
            let _ = write!(body.line, "; {}", joined(&plain, true, false));
            body.details.extend(answer_details(results));
        }
    }

    /// R71.2-1: the result of an item adds up over the bodies of the item. The line of the body
    /// of the item names a worse result of a nested body (a closure, a constant block): "with its
    /// nested bodies: different in `shop::f::{closure#0}`". Each body keeps its own result.
    fn nested_lines(&self, flow: &mut FlowReport) {
        let checks = self.checks;
        let body_results = &self.body_results;
        let worst = |results: &[BodyResult]| results.iter().map(|(_, verdict, _)| verdict.rank()).min();
        for (index, check) in checks.iter().enumerate() {
            let Some(own) = worst(&body_results[index]) else { continue };
            let prefix = format!("{}::{{", check.name);
            let nested: Vec<(u8, &str, &'static str)> = checks
                .iter()
                .enumerate()
                .filter(|(other, found)| *other != index && found.item.is_some() && found.item == check.item && found.name.starts_with(&prefix))
                .filter_map(|(other, found)| {
                    let rank = worst(&body_results[other])?;
                    let word = body_results[other]
                        .iter()
                        .find(|(_, verdict, _)| verdict.rank() == rank)
                        .map(|(_, verdict, _)| verdict.word())?;
                    Some((rank, found.name.as_str(), word))
                })
                .collect();
            let Some(best) = nested.iter().map(|(rank, _, _)| *rank).min().filter(|rank| *rank < own) else {
                continue;
            };
            let names: Vec<String> = nested
                .iter()
                .filter(|(rank, _, _)| *rank == best)
                .map(|(_, name, _)| format!("`{name}`"))
                .collect();
            let word = nested.iter().find(|(rank, _, _)| *rank == best).map_or_default(|(_, _, word)| *word);
            let _ = write!(flow.bodies[check.index].line, "; with its nested bodies: {word} in {}", names.join(", "));
        }
    }

    /// One line for the step when the budget stopped a check (R61.14-6). [R77.2-3] The safety
    /// time limit has its own line.
    fn stop_lines(&self, input: &crate::StepInput, oracle: &(impl crate::BodyOracle + ?Sized), step: usize, flow: &mut FlowReport) {
        let body_results = &self.body_results;
        let safety = |verdict: &Verdict| matches!(verdict, Verdict::NotChecked(cause) if cause == SAFETY_CAUSE);
        let by_safety = body_results
            .iter()
            .filter(|results| results.iter().any(|(_, verdict, _)| safety(verdict)))
            .count();
        let stopped = |verdict: &Verdict| matches!(verdict, Verdict::NotChecked(cause) if cause == BUDGET_CAUSE);
        let bodies = body_results
            .iter()
            .filter(|results| results.iter().any(|(_, verdict, _)| stopped(verdict)))
            .count();
        if bodies > 0 {
            let seconds = oracle
                .equivalence_budget(input.step)
                .map_or_default(|parts| format!(" at its budget ({parts})"));
            flow.equivalence_stop = Some(format!(
                "the equivalence check stopped{seconds}: {bodies} bod{} not checked; {}",
                if bodies == 1 { "y" } else { "ies" },
                semilla_core::budget::step_text_command(step)
            ));
        }
        if by_safety > 0 {
            let line = format!(
                "the safety time limit stopped the equivalence check: {by_safety} result(s) not checked (the safety time limit); semilla status --verbose"
            );
            flow.equivalence_stop = Some(match flow.equivalence_stop.take() {
                Some(found) => format!("{found}; {line}"),
                None => line,
            });
        }
    }

    /// [R75.1-1] The suggested test of each result of a body, in the order of the bodies (one
    /// test for each name).
    fn add_tests(&self, flow: &mut FlowReport) {
        for results in &self.body_results {
            for (_, verdict, _) in results {
                add_test(&mut flow.tests, verdict);
            }
        }
    }
}

/// `status --verbose`: the method, the inlined callees, the time, and the query count of each
/// answer of a body, once for each configuration and text.
fn answer_details(results: &[BodyResult]) -> Vec<String> {
    let mut details = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for (config, verdict, answer) in results {
        let Some(answer) = answer else { continue };
        let text = format!("{}{}", verdict.word(), verdict.rest(false));
        if !seen.insert((config.clone(), text.clone())) {
            continue;
        }
        let inlined = if answer.inlined.is_empty() {
            "no callee inlined".to_string()
        } else {
            format!(
                "inlined: {}",
                answer.inlined.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
            )
        };
        // The body-local result (design 61.10, defect 1): only here.
        let local = answer.local.as_ref().map_or_default(|local| format!("; body-local: {local}"));
        details.push(format!(
            "equivalence (in {config}): {text}{local}; {inlined}; {} solver quer{}; {} ms",
            answer.queries,
            if answer.queries == 1 { "y" } else { "ies" },
            answer.millis
        ));
    }
    details
}
