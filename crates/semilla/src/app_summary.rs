//! The result line of a report: the verdict, the steps, the facts, and the claims.

use semilla_core::text::put_line;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use semilla_core::report::{BuildCodeNote, StepReport};
use semilla_core::{ClaimStatus, Report};

use super::hard_problem;

/// A report, with the steps that have a check.
struct Summary<'a> {
    report: &'a Report,
    /// The note of the changed build code, if the build code changes.
    note: Option<&'a BuildCodeNote>,
    /// The steps with no check (design 28).
    skipped: BTreeSet<usize>,
    checked: Vec<&'a StepReport>,
}

/// The result line (brief 5f, D1): the verdict, the steps, the facts that the reviewer must read,
/// and the claims by result. It has no score. Uncovered changes show only if they exist.
pub(crate) fn summary_line(report: &Report) -> String {
    // The steps with no check (design 28). The counts of the line are the counts of the other
    // steps: a step with no check gives no result.
    let note = report.build_code.as_ref().filter(|note| !note.changes.is_empty());
    let skipped: BTreeSet<usize> = note.map_or_default(BuildCodeNote::not_checked).into_iter().collect();
    let checked: Vec<&StepReport> = report.steps.iter().filter(|step| !skipped.contains(&step.step)).collect();
    let summary = Summary {
        report,
        note,
        skipped,
        checked,
    };
    let verdict = summary.verdict();
    let claims = summary.claims_text();
    let mut text = summary.result_line(&verdict, &claims);
    summary.put_notes(&mut text);
    text
}

impl Summary<'_> {
    /// The verdict word of the result.
    fn verdict(&self) -> String {
        let report = self.report;
        let phase1_ok = report.phase == "syntax" && report.organization.is_empty() && !report.steps.iter().any(hard_problem);
        // A result that is not complete, with no other problem. A real problem gives `rejected`.
        let not_complete = report.not_complete()
            && report.organization.is_empty()
            && !report.steps.iter().any(|step| {
                if self.skipped.contains(&step.step) || report.phase == "syntax" {
                    hard_problem(step)
                } else {
                    !step.accepted()
                }
            });
        // Design 62: in a tag after the commit, an open item is not a reject. Only a false fact
        // of the agent, a claim, a tag, or a problem of the change set rejects.
        let open_only = report.after_commit.as_ref().is_some_and(|open| !open.is_empty())
            && report.organization.is_empty()
            && report.steps.iter().all(|step| {
                step.agent_facts.iter().all(|fact| !fact.rejects())
                    && step.tags.iter().all(|tag| tag.error.is_none())
                    && step.claims.iter().all(|claim| {
                        claim.status.is_verified() || claim.status.is_pending() || matches!(claim.status, ClaimStatus::NotChecked { .. })
                    })
            });
        if not_complete || open_only {
            "not complete".to_string()
        } else if report.accepted && report.phase == "syntax" {
            // Phase 2 (the MIR checks) did not run: phase 1 is not the final result.
            "phase 1 ok; phase 2 (the MIR checks) is necessary: run `semilla status --wait`".to_string()
        } else if report.accepted {
            "accepted".to_string()
        } else if phase1_ok && report.pending > 0 && !report.not_complete() {
            format!("phase 1 ok, {} check(s) pending", report.pending)
        } else if phase1_ok && !report.not_complete() {
            "phase 1 ok".to_string()
        } else {
            "rejected".to_string()
        }
    }

    /// The claims of the checked steps by result. A property claim that Semilla proves only in
    /// part is "partial".
    fn claims_text(&self) -> String {
        let mut counts = ResultCounts(Vec::new());
        // I6: the count of the proofs says how many used changed build code.
        let mut marked: BTreeMap<&str, (usize, Vec<usize>)> = BTreeMap::new();
        for claim in self.checked.iter().flat_map(|s| &s.claims) {
            let name = match &claim.status {
                ClaimStatus::Verified { proof } if proof == "partial" => "partial",
                ClaimStatus::Verified { .. } => "verified",
                ClaimStatus::Refuted { .. } => "refuted",
                ClaimStatus::Empty => "empty",
                ClaimStatus::Malformed { .. } => "malformed",
                ClaimStatus::Pending { .. } => "pending",
                ClaimStatus::NotChecked { .. } => "not checked",
            };
            counts.add(name);
            if let Some(step) = claim.build_code.filter(|_| claim.status.is_verified()) {
                let entry = marked.entry(name).or_default();
                entry.0 += 1;
                if !entry.1.contains(&step) {
                    entry.1.push(step);
                }
            }
        }
        // [R77.3-1] The claims of the intent files count too, by their result words (an `intent!`
        // text is not a claim).
        for claim in self
            .checked
            .iter()
            .flat_map(|s| &s.intent_claims)
            .filter(|claim| claim.kind != "intent" && !semilla_verify::intent::is_hint(&claim.kind))
        {
            counts.add(claim.result.word());
        }
        let mut results = counts.0;
        let order = [
            "verified",
            "proved",
            "partial",
            "pending",
            "refuted",
            "false",
            "empty",
            "malformed",
            "error",
            "claimed",
            "not checked",
        ];
        results.sort_by_key(|(name, _)| order.iter().position(|known| known == name));
        let total: usize = results.iter().map(|(_, count)| count).sum();
        match total {
            0 => "0 claims".to_string(),
            _ => format!(
                "{total} claim{}: {}",
                if total == 1 { "" } else { "s" },
                results
                    .iter()
                    .map(|(name, count)| format!(
                        "{count} {name}{}",
                        marked
                            .get(name)
                            .map_or_default(|(count, steps)| semilla_core::report::count_mark(*count, steps))
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// The first line of the result, with its end of line.
    fn result_line(&self, verdict: &str, claims: &str) -> String {
        let report = self.report;
        // Design 35.6: the count of each compare result. A step with no check has the result
        // `not checked` for each fact.
        let facts = report.facts_text();
        let steps = report.steps.len();
        // [R140-2] A change set whose steps each have a tree intent file counts statements.
        let tree: Option<usize> = (!report.steps.is_empty())
            .then(|| report.steps.iter().map(|step| step.tree.as_ref().map(|form| form.statements.len())).sum())
            .flatten();
        let counts = tree.map_or_else(
            || format!("{facts} · {claims}"),
            |count| format!("{count} statement{}", if count == 1 { "" } else { "s" }),
        );
        let mut text = match self.note {
            // A4.3: the result of the checked steps, then the steps with no check and the cause.
            Some(note) if !note.ran => {
                let numbers: Vec<usize> = self.checked.iter().map(|step| step.step).collect();
                // The counts of the checked steps only. The line names the other steps.
                let facts = semilla_core::report::FactCounts::of(self.checked.iter().flat_map(|step| &step.facts)).text("");
                let done = if numbers.is_empty() {
                    String::new()
                } else {
                    format!(" · {}: {facts} · {claims}", semilla_core::report::step_ranges(&numbers))
                };
                format!("result: {verdict}{done} · {}", note.not_checked_text())
            }
            // A4.2: the result ran the changed build code.
            Some(note) => format!(
                "result: {verdict} · {steps} step{} · {counts} · {}",
                if steps == 1 { "" } else { "s" },
                note.tag_text()
            ),
            None => format!("result: {verdict} · {steps} step{} · {counts}", if steps == 1 { "" } else { "s" }),
        };
        if let Some(open) = report.after_commit.as_ref() {
            text = text.replacen(
                &format!("result: {verdict} · "),
                &format!("result: {verdict} · {} · ", semilla_core::report::AFTER_COMMIT),
                1,
            );
            for item in open {
                let _ = write!(text, " · {item}");
            }
        }
        let uncovered: usize = report.steps.iter().map(|s| s.uncovered.len()).sum();
        if uncovered > 0 {
            let _ = write!(text, " · {uncovered} uncovered (an internal error: a change with no fact)");
        }
        text.push('\n');
        text
    }

    /// The lines after the result line: the problems of the change set, the warnings, the
    /// pairs, and the line counts.
    fn put_notes(&self, text: &mut String) {
        let report = self.report;
        for error in &report.organization {
            put_line(text, &format!("  ✗ {error}"));
        }
        for warning in &report.warnings {
            put_line(text, &format!("  ! {warning}"));
        }
        for pair in &report.pairs {
            put_line(text, &format!("  ! pair: {}", pair.text()));
            if pair.refusal.is_none() && pair.reviewer.is_none() {
                put_line(
                    text,
                    &format!(
                        "      if the two items are really different, run `semilla pair refuse '{}' '{}' --reason \"…\"` (in a replay plan: add it to `refusals`)",
                        pair.old, pair.new
                    ),
                );
            }
        }
        if let Some(lines) = report.lines_text() {
            put_line(text, &format!("  {lines}"));
        }
    }
}

/// The count of the claims of each result, in the order of the first claim of each result.
struct ResultCounts<'a>(Vec<(&'a str, usize)>);

impl<'a> ResultCounts<'a> {
    /// Adds one claim with the result `name`.
    fn add(&mut self, name: &'a str) {
        match self.0.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count += 1,
            None => self.0.push((name, 1)),
        }
    }
}
