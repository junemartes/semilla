//! The text and the session of a step that is not stored: each cause, and the command to run
//! again.

use semilla_core::text::put_line;
use std::fmt::Write as _;

use anyhow::Result;

use super::end::StepEnd;
use super::run::StepRun;
use super::{StepRequest, fast_step_lines, missing_reasons, with_complete_calls};
use crate::app::{App, Session};

/// The command to run again after a reject, and the causes that no command can fix.
struct Correction {
    /// The request of the command to run again.
    corrected: StepRequest,
    /// The missing reasons of the command to run again.
    missing: Vec<String>,
    /// The causes that only a code change can fix.
    blocked: Vec<String>,
    /// The `calls-only` claims that the command changes: the claim, and the new entries.
    widened: Vec<(String, Vec<String>)>,
}

impl StepRun<'_> {
    /// Saves the session with no new step, and gives the text of the reject: the reasons
    /// first, then the command to run again.
    pub(super) fn reject(&self, app: &mut App, end: &StepEnd) -> Result<(String, bool)> {
        let report = &end.report;
        // Nothing is stored. The reasons first, then the command to run again.
        let mut restore = self.restore();
        app.save_session(&restore)?;
        let mut text = end.text.clone();
        self.put_reject_head(&mut text, end);
        if self.closed.is_none() {
            self.update_fast_steps(&mut restore);
            app.save_session(&restore)?;
            text.push_str(&fast_step_lines(&restore, None));
        }
        end.put_unused_lines(&mut text);
        // The command to run again (M3): with the missing reasons, and without the false
        // claims. A cause that only a code change can fix omits it.
        let mut corrected = self.request.clone();
        corrected.reasons.retain(|reason| !end.unused.iter().any(|(text, _, _)| text == reason));
        let mut fix = Correction {
            corrected,
            missing: missing_reasons(report),
            blocked: Vec::new(),
            widened: Vec::new(),
        };
        self.put_claim_marks(&mut text, report, &mut fix);
        // Design 54: a fact of the agent that is false. The body below shows the cause. The
        // command to run again omits the fact: the gap list then names its items.
        let false_facts: Vec<&semilla_core::AgentFact> = report.agent_facts.iter().filter(|fact| fact.rejects()).collect();
        let intent_only = self.intent_only(report, &false_facts);
        put_fact_marks(&mut text, &false_facts, &mut fix.corrected);
        // [R130-1] A text on Rust code is no statement: the command to run again omits it.
        fix.corrected
            .change
            .retain(|option| !report.agent_facts.iter().any(|fact| fact.removed() && fact.options.contains(option)));
        self.put_other_marks(&mut text, report, &mut fix);
        // C3: the facts first, and the command to run again on the last line.
        text.push('\n');
        text.push_str(&end.body);
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let only_intent = intent_only
            && fix.blocked.iter().all(|cause| cause.starts_with("the intent claim "))
            && end.build_stop.is_none()
            && report.errors.is_empty()
            && report.uncovered.is_empty();
        let again = self.put_way_out(&mut text, end, &fix, only_intent, &false_facts);
        restore.rejected = Some(crate::app::RejectedStep {
            intent: self.request.intent.clone(),
            cause: reject_causes(end, &fix.blocked, false_facts.len()),
            command: again,
            step: end.checked.clone(),
        });
        app.save_session(&restore)?;
        Ok((text, false))
    }

    /// Puts the first line of the reject, the result of the build check, the base line, and the
    /// sandbox line in `text`.
    fn put_reject_head(&self, text: &mut String, end: &StepEnd) {
        let index = self.index;
        // Design 53: a check that cannot run is not a result of the code. The first line
        // does not say "rejected" if this is the only cause.
        if end.accepted && matches!(end.build_stop, Some((false, _))) {
            put_line(
                text,
                &format!(
                    "not stored: step {index} {}: the build check cannot run on this machine",
                    semilla_core::text::quoted(&self.request.intent)
                ),
            );
        } else {
            put_line(
                text,
                &format!(
                    "rejected: step {index} {} is not stored",
                    semilla_core::text::quoted(&self.request.intent)
                ),
            );
        }
        // The errors of the compiler come before the facts of the syntax phase. A check
        // with a good result has its line too: the build is not the cause of the reject.
        if let Some((_, stop)) = &end.build_stop {
            text.push_str(stop);
        }
        for line in &end.build_lines {
            put_line(text, line);
        }
        text.push_str(&end.base_line);
        text.push_str(&end.sandbox_line);
    }

    /// Sets the phase 2 state of each earlier step of `--fast` from the background result.
    fn update_fast_steps(&self, restore: &mut Session) {
        for earlier in restore.fast_steps.keys().copied().collect::<Vec<_>>() {
            match self
                .background
                .as_ref()
                .and_then(|stored| stored.report.steps.iter().find(|step| step.step == earlier))
            {
                Some(step) if !step.accepted() => {
                    restore.fast_steps.insert(earlier, Some(crate::app::step_problems(step).join("; ")));
                }
                Some(_) => {
                    restore.fast_steps.remove(&earlier);
                }
                None => {}
            }
        }
    }

    /// Puts a line for each claim that is not verified in `text`, and corrects the command to
    /// run again for it.
    fn put_claim_marks(&self, text: &mut String, report: &semilla_core::report::StepReport, fix: &mut Correction) {
        for claim in report.claims.iter().filter(|c| !c.status.is_verified()) {
            let written = self.claim_texts.iter().find(|(id, _)| *id == claim.claim).map(|(_, text)| text.clone());
            let label = written.as_ref().map_or_default(|w| format!(" (`{w}`)"));
            put_line(
                text,
                &format!(
                    "  ✗ claim {}{label} is {}{}",
                    claim.claim,
                    claim.status.text(),
                    claim.hint.as_ref().map_or_default(|h| format!("; {h}"))
                ),
            );
            match written {
                // A `calls-only` claim with missing entries: the command has the claim with
                // the complete list (design 26.3). This changes the claim, and the text says so.
                Some(written) if !claim.complete_calls.is_empty() => {
                    let (text, added) = with_complete_calls(&written, &claim.complete_calls);
                    for slot in fix.corrected.claims.iter_mut().filter(|c| **c == written) {
                        slot.clone_from(&text);
                    }
                    fix.widened.push((claim.claim.clone(), added));
                }
                Some(written) => fix.corrected.claims.retain(|c| *c != written),
                None => fix.blocked.push(format!("claim {}", claim.claim)),
            }
        }
    }

    /// [R102.9-3] True when each false fact is a fact of an intent file (its option is not in
    /// the command, D9), and the intent files have a false claim or a false fact.
    fn intent_only(&self, report: &semilla_core::report::StepReport, false_facts: &[&semilla_core::AgentFact]) -> bool {
        let request = self.request;
        let from_file = |fact: &&semilla_core::AgentFact| {
            !fact
                .options
                .iter()
                .any(|option| request.same.contains(option) || request.change.contains(option))
        };
        !request.intent_files.is_empty()
            && (report.intent_claims.iter().any(semilla_core::IntentClaim::blocks) || false_facts.iter().any(from_file))
            && false_facts.iter().all(from_file)
    }

    /// Puts the lines of the false intent claims, the bad tags, and the uncovered changes in
    /// `text`, and adds the causes that only a code change can fix.
    fn put_other_marks(&self, text: &mut String, report: &semilla_core::report::StepReport, fix: &mut Correction) {
        // Design 67: a false claim or an error of an intent file. The section "intent"
        // below shows the input or the error. The claim or the code must change.
        for claim in report.intent_claims.iter().filter(|claim| claim.blocks()) {
            put_line(text, &format!("  ✗ the intent claim {}", claim.line()));
            fix.blocked.push(format!(
                "the intent claim {} is {}: correct the claim or the code",
                claim.id,
                claim.result.word()
            ));
        }
        // Design 55.3: a tag with a position that has no edit. The body below shows the
        // cause. The command to run again omits the tag: a tag changes no fact.
        let bad_tags: Vec<&semilla_core::report::Tag> = report.tags.iter().filter(|tag| tag.error.is_some()).collect();
        for (tag, option) in report.tags.iter().zip(&self.request.tags).filter(|(tag, _)| tag.error.is_some()) {
            put_line(text, &format!("  ✗ tag `{}` has a position with no edit: `--tag '{option}'`", tag.name));
            fix.corrected.tags.retain(|other| other != option);
        }
        if !bad_tags.is_empty() {
            put_line(
                text,
                "correct the positions of the tag and run the step again. Or run the step without the tag (the command below): a tag changes no fact, no gap, and no result.",
            );
        }
        // The body below shows each error one time. The top summary does not repeat it.
        fix.blocked.extend(report.errors.iter().cloned());
        for uncovered in &report.uncovered {
            put_line(text, &format!("  ✗ internal: no fact for {}", uncovered.description));
            fix.blocked.push(uncovered.description.clone());
        }
    }

    /// Puts the last line in `text`: the way out of the reject. Gives the command to run again,
    /// if the text has one that the record keeps.
    fn put_way_out(
        &self,
        text: &mut String,
        end: &StepEnd,
        fix: &Correction,
        only_intent: bool,
        false_facts: &[&semilla_core::AgentFact],
    ) -> Option<String> {
        let request = self.request;
        if only_intent {
            // [R102.9-3] An error of the intent file only (D9): the last line names the file and
            // the command to run again with it.
            let files: Vec<String> = request.intent_files.iter().map(|file| format!("`{}`", file.path)).collect();
            let first = request.intent_files.first().map_or_default(|file| file.path.clone());
            let command = fix.corrected.command(&fix.missing);
            put_line(
                text,
                &format!(
                    "correct the intent file {} (each error and each false statement is above; `semilla intent check {first}` checks the references and the types), then run: {command}",
                    files.join(", ")
                ),
            );
            Some(command)
        } else if let (Some((fails, _)), true) = (&end.build_stop, fix.blocked.is_empty()) {
            // Design 53: the way out. The command has each missing reason, as the command to
            // run again. Design 83: no option turns the build check off.
            let first = if *fails {
                "the code after the step does not build: correct the code"
            } else {
                "correct the environment (the cause is above)"
            };
            put_line(text, &format!("{first}, then run: {}", fix.corrected.command(&fix.missing)));
            None
        } else if fix.blocked.is_empty() {
            Some(self.put_run_again(text, fix, false_facts))
        } else if fix.blocked.iter().any(|error| error.contains(semilla_normal::cargo::MISSING_DEPENDENCY)) {
            text.push_str("a code change is not necessary: run `cargo fetch` in the repository, then run the step again\n");
            None
        } else {
            text.push_str("no command can succeed without a code change: fix the cause, then run the step again\n");
            None
        }
    }

    /// Puts the line `run again…` with the corrected command in `text`, and gives the command.
    fn put_run_again(&self, text: &mut String, fix: &Correction, false_facts: &[&semilla_core::AgentFact]) -> String {
        let what = match (fix.corrected.claims.len() < self.request.claims.len(), !fix.widened.is_empty()) {
            (true, true) => " (without the claim that failed, and with the complete list of `calls`)",
            (true, false) => " (without the claim that failed)",
            (false, true) => " (with the complete list of `calls`)",
            (false, false) => "",
        };
        if !false_facts.is_empty() {
            put_line(
                text,
                "correct each false fact and run the step again. Or run the step with no false fact: Semilla then shows the edits of its items as facts, and the gap list names the items that can change the behavior.",
            );
        }
        let what = match (what, false_facts.is_empty()) {
            (what, true) => what.to_string(),
            ("", false) => " (without the false fact)".to_string(),
            (what, false) => format!("{}, and without the false fact)", what.trim_end_matches(')')),
        };
        for (claim, added) in &fix.widened {
            let entries: Vec<String> = added.iter().map(|entry| format!("`{entry}`")).collect();
            let _ = writeln!(
                text,
                "the command below changes the claim {claim}: it adds {} to `calls`. Use it only if the function must make these calls. If not, change the code.",
                entries.join(", ")
            );
        }
        put_line(text, &format!("run again{what}: {}", fix.corrected.command(&fix.missing)));
        fix.corrected.command(&fix.missing)
    }
}

/// Puts a line for each false fact of the agent in `text`, and removes the fact from the command
/// to run again.
fn put_fact_marks(text: &mut String, false_facts: &[&semilla_core::AgentFact], corrected: &mut StepRequest) {
    for fact in false_facts {
        put_line(text, &format!("  ✗ {}", fact.false_line()));
        corrected.same.retain(|option| fact.kind != "same" || !fact.options.contains(option));
        corrected.change.retain(|option| fact.kind != "change" || !fact.options.contains(option));
    }
}

/// The cause of the reject for `tag` and `status`: they say this cause, and not "run
/// `semilla step`". [R106.4-3] An open spotlight is a proposal, not a cause of the reject.
fn reject_causes(end: &StepEnd, blocked: &[String], false_facts: usize) -> String {
    let failed = end.report.claims.iter().filter(|c| !c.status.is_verified()).count();
    let mut causes = Vec::new();
    if failed > 0 {
        causes.push(format!("{failed} claim{} not verified", if failed == 1 { "" } else { "s" }));
    }
    if false_facts > 0 {
        causes.push(format!(
            "{} false fact{} of the agent",
            false_facts,
            if false_facts == 1 { "" } else { "s" }
        ));
    }
    if let Some(error) = blocked.iter().find(|error| !error.starts_with("claim ")) {
        causes.push(error.lines().next().unwrap_or("").chars().take(200).collect());
    }
    match &end.build_stop {
        Some((true, _)) => causes.push("the build check fails: the code after the step does not build".to_string()),
        Some((false, _)) => causes.push("the build check cannot run on this machine".to_string()),
        None => {}
    }
    if causes.is_empty() {
        causes.push("the result of the step says the cause".to_string());
    }
    causes.join("; ")
}
