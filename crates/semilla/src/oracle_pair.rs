//! The parts of the check of two body records: the answers with no solver query, the forms
//! of the inlined bodies, and the verdict of the solver with the calls of its suggested test.

use std::collections::BTreeMap;

use semilla_verify::equiv::{Answer, Verdict};

use super::{EquivSide, std_forms};

/// The answer of a verdict that needs no solver query.
pub(super) fn answer(verdict: Verdict) -> Answer {
    Answer {
        verdict,
        inlined: Vec::new(),
        queries: 0,
        millis: 0,
        local: None,
    }
}

/// [R66.10-5] The cause that stops a check before its solver part: the safety time limit is past,
/// or the budget has 0 solver steps (R77.2-2).
pub(super) fn budget_stop(budget: &semilla_smt::budget::Budget) -> Option<&'static str> {
    if budget.safety.is_some_and(|safety| std::time::Instant::now() >= safety) {
        Some(semilla_smt::budget::SAFETY_CAUSE)
    } else {
        (budget.steps == 0).then_some(semilla_verify::equiv::BUDGET_CAUSE)
    }
}

/// The forms of the standard library and of the instances: of the body and of each changed body
/// that the check can inline (each changed callee, to the inline depth).
pub(super) fn with_changed(side: &EquivSide<'_>, record: &semilla_normal::BodyRecord) -> BTreeMap<String, std::sync::Arc<semilla_smt::mir::Ir>> {
    let mut list = vec![record];
    let mut at = 0;
    while at < list.len() && list.len() < 32 {
        let current = list[at];
        at += 1;
        // The callees of the body, changed or not: the second try of the check inlines
        // each callee with a form, and the callees of the standard library of an
        // inlined body need their forms too (design 64).
        for callee in &current.callees {
            if let Some(found) = side.find(callee, &record.target, &record.unit)
                && !list.iter().any(|known| std::ptr::eq(*known, found))
            {
                list.push(found);
            }
        }
    }
    std_forms(&list)
}

/// A body check over 1 s (design 66, part D): one line with `SEMILLA_TIMING`.
pub(super) fn note_slow_check(name: &str, solve_started: std::time::Instant, checked: &semilla_smt::mir::Checked) {
    if std::env::var_os("SEMILLA_TIMING").is_some() && (solve_started.elapsed() > std::time::Duration::from_secs(1) || checked.steps > 10_000_000) {
        eprintln!(
            "[timing] the body check of {}: {:.2} s ({} solver queries, {} solver steps)",
            name,
            solve_started.elapsed().as_secs_f64(),
            checked.queries,
            checked.steps
        );
    }
}

/// The verdict of the solver as a verdict of the check: the calls of a suggested test get the
/// record names, the targets, and the places of the two bodies.
pub(super) fn verdict_of(verdict: semilla_smt::mir::Verdict, a: &semilla_normal::BodyRecord, b: &semilla_normal::BodyRecord) -> Verdict {
    match verdict {
        semilla_smt::mir::Verdict::Equivalent { method } => Verdict::Equivalent(method),
        // [R75.1-1] The calls of the suggested test get the record names, the targets, and
        // the places of the two bodies (design 75).
        semilla_smt::mir::Verdict::Different { input, before, after, run } => {
            let test = match run {
                Some(mut case) => {
                    for call in &mut case.calls {
                        let record = if call.side == semilla_core::run::RunSide::Before { a } else { b };
                        call.name.clone_from(&record.name);
                        call.target.clone_from(&record.target);
                        call.value = record.value;
                        if let Some(span) = &record.span {
                            call.file.clone_from(&span.file);
                            call.line = span.line_start;
                        }
                    }
                    semilla_verify::equiv::TestNote::Open(case)
                }
                None => semilla_verify::equiv::TestNote::None,
            };
            Verdict::Different { input, before, after, test }
        }
        // A check that its budget stops (R66.9-2, R77.2-2): not checked, as a check that the
        // budget of the step does not start. The safety time limit has its own cause.
        semilla_smt::mir::Verdict::NotDecided { cause } if semilla_smt::budget::is_stop(&cause) => Verdict::NotChecked(cause),
        semilla_smt::mir::Verdict::NotDecided { cause } => Verdict::NotDecided(cause),
    }
}
