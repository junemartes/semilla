//! The equivalence check of the bodies with a line (`equiv::apply`): the queries, the results
//! of each body and of each fact alone, and the lines of the flow report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::FlowReport;

use super::{
    Answer, BUDGET_CAUSE, BodyCheck, MAX_VARIANTS, Query, SAFETY_CAUSE, Verdict, add_test, cause_text, code_fact, groups, in_item, joined,
    reach_lines, variant,
};

/// Asks the oracle for the checks of the bodies with a line, and adds the lines of the output.
pub(crate) fn apply(input: &crate::StepInput, oracle: &(impl crate::BodyOracle + ?Sized), outcome: &mut crate::StepOutcome, checks: &[BodyCheck]) {
    let Some(mut flow) = outcome.report.flow.take() else { return };
    let (before, after) = (input.before, input.after);
    let renames: BTreeMap<String, String> = outcome.renames.items.iter().map(|(old, new)| (old.clone(), new.clone())).collect();
    let mut run = EquivRun::new(input, outcome, checks);
    let (queries, owner) = run.queries(input, outcome);
    if queries.is_empty() {
        outcome.report.flow = Some(flow);
        reach_lines(input, oracle, outcome, checks, &run.facts_of);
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
    flow.equivalence = run.body_lines(outcome, &mut flow);
    run.nested_lines(&mut flow);
    run.stop_lines(input, oracle, outcome.report.step, &mut flow);
    run.add_tests(&mut flow);
    outcome.report.flow = Some(flow);
    reach_lines(input, oracle, outcome, checks, &run.facts_of);
}

/// The result of one configuration of a body: the configuration, the verdict, and the answer.
type BodyResult = (String, Verdict, Option<Answer>);

/// The state of the equivalence check of the bodies of one step.
struct EquivRun<'c> {
    checks: &'c [BodyCheck],
    /// The facts of each body.
    facts_of: Vec<Vec<usize>>,
    /// The edits of each body: groups of facts.
    groups_of: Vec<Vec<Vec<usize>>>,
    /// The cause of each fact of a body with no variant query.
    variant_cause: BTreeMap<(usize, usize), String>,
    /// The results of each body.
    body_results: Vec<Vec<BodyResult>>,
    /// The results of each fact alone, by the body and the fact.
    fact_results: BTreeMap<(usize, usize), Vec<(String, Verdict)>>,
}

impl<'c> EquivRun<'c> {
    /// The facts and the edits of each body.
    fn new(input: &crate::StepInput, outcome: &crate::StepOutcome, checks: &'c [BodyCheck]) -> EquivRun<'c> {
        let (before, after) = (input.before, input.after);
        // The facts of each body: a fact with a position in the lines of the item and an edit in
        // the item.
        let has_edit = |fact: usize, check: &BodyCheck| {
            outcome.edits.iter().enumerate().any(|(index, edit)| {
                outcome.fact_of.get(index).copied().flatten() == Some(fact)
                    && [(&edit.before, &check.old_item), (&edit.after, &check.item)]
                        .iter()
                        .any(|(anchor, item)| anchor.as_ref().zip(item.as_ref()).is_some_and(|(anchor, item)| &anchor.item == item))
            })
        };
        let facts_of: Vec<Vec<usize>> = checks
            .iter()
            .map(|check| {
                (0..outcome.report.facts.len())
                    .filter(|index| {
                        let fact = &outcome.report.facts[*index];
                        code_fact(fact)
                            && (check.item.as_ref().is_some_and(|item| in_item(fact, 1, after, item))
                                || check.old_item.as_ref().is_some_and(|item| in_item(fact, 0, before, item)))
                            && has_edit(*index, check)
                    })
                    .collect()
            })
            .collect();
        // The edits of each body: a fact, or a group of facts that only add or remove nodes with
        // one parent node (a deleted statement and an added statement at its place: one
        // replacement).
        let groups_of: Vec<Vec<Vec<usize>>> = checks.iter().zip(&facts_of).map(|(check, facts)| groups(outcome, check, facts)).collect();
        EquivRun {
            checks,
            facts_of,
            groups_of,
            variant_cause: BTreeMap::new(),
            body_results: vec![Vec::new(); checks.len()],
            fact_results: BTreeMap::new(),
        }
    }

    /// The queries: each pair of each body, then the variants of the facts of a body with more
    /// than one edit. The owner of each query: the body, and the fact of a variant.
    fn queries(&mut self, input: &crate::StepInput, outcome: &crate::StepOutcome) -> (Vec<Query>, Vec<(usize, Option<usize>)>) {
        let mut queries: Vec<Query> = Vec::new();
        let mut owner: Vec<(usize, Option<usize>)> = Vec::new();
        for (index, check) in self.checks.iter().enumerate() {
            for (config, old, new) in &check.pairs {
                queries.push(Query {
                    config: config.clone(),
                    old: old.clone(),
                    new: new.clone(),
                    variant: None,
                });
                owner.push((index, None));
            }
        }
        let mut variants = 0;
        for (index, check) in self.checks.iter().enumerate() {
            if self.groups_of[index].len() < 2 || check.equal {
                continue;
            }
            for group in &self.groups_of[index] {
                if group.len() > 1 {
                    for fact in group {
                        self.variant_cause.insert((index, *fact), "the edit adds or removes a node".into());
                    }
                    continue;
                }
                let fact = &group[0];
                match variant(input, outcome, *fact, check) {
                    Ok(files) if variants < MAX_VARIANTS => {
                        variants += 1;
                        // The variant in each configuration of the body.
                        let mut seen = BTreeSet::new();
                        for (config, old, _) in &check.pairs {
                            if !seen.insert(config.clone()) {
                                continue;
                            }
                            queries.push(Query {
                                config: config.clone(),
                                old: old.clone(),
                                new: old.clone(),
                                variant: Some(files.clone()),
                            });
                            owner.push((index, Some(*fact)));
                        }
                    }
                    Ok(_) => {
                        self.variant_cause
                            .insert((index, *fact), format!("the step has more than {MAX_VARIANTS} variants"));
                    }
                    Err(cause) => {
                        self.variant_cause.insert((index, *fact), cause);
                    }
                }
            }
        }
        (queries, owner)
    }

    /// The results of each body and of each fact alone.
    fn take_answers(&mut self, queries: &[Query], owner: &[(usize, Option<usize>)], answers: Vec<Option<Answer>>) {
        for ((query, (index, fact)), answer) in queries.iter().zip(owner).zip(answers) {
            let Some(answer) = answer else { continue };
            match fact {
                None => self.body_results[*index].push((query.config.clone(), answer.verdict.clone(), Some(answer))),
                Some(fact) => self
                    .fact_results
                    .entry((*index, *fact))
                    .or_default()
                    .push((query.config.clone(), answer.verdict.clone())),
            }
        }
    }

    /// Adds the result of each body to its line, its `status --verbose` lines, and the
    /// verdicts of the outcome. Gives the equivalence lines of each fact, by the fact id.
    fn body_lines(&self, outcome: &mut crate::StepOutcome, flow: &mut FlowReport) -> BTreeMap<String, Vec<String>> {
        let mut fact_lines: BTreeMap<String, Vec<String>> = BTreeMap::new();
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
            self.add_fact_lines(outcome, index, &plain, &mut fact_lines);
        }
        fact_lines
    }

    /// Adds the equivalence line of each fact of one body: the result of the body, and the
    /// result of the fact alone for a body with more than one edit.
    fn add_fact_lines(
        &self,
        outcome: &crate::StepOutcome,
        index: usize,
        plain: &[(String, Verdict)],
        fact_lines: &mut BTreeMap<String, Vec<String>>,
    ) {
        let check = &self.checks[index];
        let edits = self.groups_of[index].len();
        for fact in &self.facts_of[index] {
            let id = outcome.report.facts[*fact].id.clone();
            let text = if edits <= 1 {
                joined(plain, false, false)
            } else {
                let alone = match self.fact_results.get(&(index, *fact)) {
                    Some(found) => joined(found, false, true),
                    // [R84.2-3] No variant: the fact has no result alone. The words "not decided"
                    // are for a result of the solver, and no solver runs here.
                    None => format!(
                        "no result alone (the body has {edits} edits{})",
                        self.variant_cause.get(&(index, *fact)).map_or_default(|cause| format!("; {cause}"))
                    ),
                };
                format!("{alone}; the body: {}", joined(plain, false, false))
            };
            let lines = fact_lines.entry(id).or_default();
            let line = if self
                .checks
                .iter()
                .enumerate()
                .filter(|(other, _)| self.facts_of[*other].contains(fact) && !self.body_results[*other].is_empty())
                .count()
                > 1
            {
                format!("`{}`: {text}", check.shown)
            } else {
                text
            };
            if !lines.contains(&line) {
                lines.push(line);
            }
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
        let (body_results, fact_results) = (&self.body_results, &self.fact_results);
        let safety = |verdict: &Verdict| matches!(verdict, Verdict::NotChecked(cause) if cause == SAFETY_CAUSE);
        let by_safety = body_results
            .iter()
            .filter(|results| results.iter().any(|(_, verdict, _)| safety(verdict)))
            .count()
            + fact_results
                .values()
                .filter(|results| results.iter().any(|(_, verdict)| safety(verdict)))
                .count();
        let stopped = |verdict: &Verdict| matches!(verdict, Verdict::NotChecked(cause) if cause == BUDGET_CAUSE);
        let bodies = body_results
            .iter()
            .filter(|results| results.iter().any(|(_, verdict, _)| stopped(verdict)))
            .count();
        let alone = fact_results
            .values()
            .filter(|results| results.iter().any(|(_, verdict)| stopped(verdict)))
            .count();
        if bodies + alone > 0 {
            let seconds = oracle
                .equivalence_budget(input.step)
                .map_or_default(|parts| format!(" at its budget ({parts})"));
            let mut parts = Vec::new();
            if bodies > 0 {
                parts.push(format!("{bodies} bod{} not checked", if bodies == 1 { "y" } else { "ies" }));
            }
            if alone > 0 {
                parts.push(format!("{alone} fact{} not checked alone", if alone == 1 { "" } else { "s" }));
            }
            flow.equivalence_stop = Some(format!(
                "the equivalence check stopped{seconds}: {}; {}",
                parts.join(", "),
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

    /// [R75.1-1] The suggested test of each result of a body and of a fact, in the order of the
    /// bodies (one test for each name).
    fn add_tests(&self, flow: &mut FlowReport) {
        for (index, _) in self.checks.iter().enumerate() {
            for (_, verdict, _) in &self.body_results[index] {
                add_test(&mut flow.tests, verdict);
            }
            for ((owner, _), results) in &self.fact_results {
                if *owner == index {
                    for (_, verdict) in results {
                        add_test(&mut flow.tests, verdict);
                    }
                }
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
