//! The parts of `semilla replay apply`: the start again from the base, the run of one plan
//! step, the groups of the plan, and the lines of each plan step.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::Result;
use semilla_core::GroupKind;
use semilla_core::report::StepReport;
use semilla_core::text::put_line;

use super::{Plan, PlanStep};
use crate::app::{App, Session};

/// The lines of one plan step. The line with the mark comes after the check of the change set
/// (design 54.13).
pub(super) struct StepLines {
    /// The problems of the step.
    pub(super) lines: Vec<String>,
    /// The text of the build check.
    pub(super) build_text: String,
    /// The notes of the build check.
    pub(super) notes: Vec<String>,
}

/// The trees of the replay for the claims of a plan step.
pub(super) struct ReplayTrees<'a> {
    pub(super) base: &'a str,
    pub(super) target: &'a str,
}

/// The counts of the steps that do not build, and of the steps with a build check that cannot
/// run.
#[derive(Clone, Copy, Default)]
pub(super) struct BuildStops {
    pub(super) fails: usize,
    pub(super) cannot_run: usize,
}

impl App {
    /// Starts again from the base: the plan is the whole replay. A file that the target does not
    /// have would be lost, so it stops the apply.
    pub(super) fn apply_from_base(&mut self, plan: &Plan, session: &mut Session, target: &str, base: &str) -> Result<()> {
        let current = self.repo.write_tree()?;
        let foreign = self
            .repo
            .git(&["diff", "--name-only", "--no-renames", "--diff-filter=A", target, &current])?;
        if !foreign.is_empty() {
            anyhow::bail!(
                "the working tree has files that the target does not have: {}; move them out of the repository or into `.semilla/` (for example `.semilla/plan.json`), because the apply starts again from the base",
                foreign.lines().collect::<Vec<_>>().join(", ")
            );
        }
        self.repo.switch_worktree(&current, base)?;
        session.open = None;
        session.changeset.steps.clear();
        session.changeset.groups.clear();
        session.changeset.subgroups.clear();
        base.clone_into(&mut session.changeset.head_tree);
        // The refusals of the plan, then the refusals from `pair refuse` (they stay across applies).
        let mut refusals = plan.refusals.clone();
        for refusal in &session.changeset.pair_refusals {
            if !refusals.iter().any(|r| r.old == refusal.old && r.new == refusal.new) {
                refusals.push(refusal.clone());
            }
        }
        session.changeset.pair_refusals = refusals;
        session.last_claim = 0;
        self.save_session(session)
    }

    /// Runs one plan step: its contents, its claims, its facts and tags, and its build check.
    pub(super) fn apply_plan_step(&mut self, step: &PlanStep, trees: &ReplayTrees, stops: &mut BuildStops) -> Result<StepLines> {
        let mut lines: Vec<String> = Vec::new();
        self.step_begin(&step.intent)?;
        let before = self.repo.write_tree()?;
        let (changed, step_problems) = self.step_contents(&before, trees.target, step)?;
        lines.extend(step_problems.into_iter().map(|p| format!("✗ {p}")));
        self.write_contents(changed)?;
        let after = self.repo.write_tree()?;
        self.apply_plan_claims(step, trees, (&before, &after), &mut lines);
        self.apply_agent_facts(step, &mut lines)?;
        let (build_text, notes) = self.plan_build_check(&before, &after, stops, &mut lines)?;
        self.step_end_with(false)?;
        Ok(StepLines { lines, build_text, notes })
    }

    /// Writes the contents of the changed files to the working tree (`None` removes a file).
    fn write_contents(&self, changed: BTreeMap<String, Option<String>>) -> Result<()> {
        for (file, content) in changed {
            let path = self.repo.root.join(&file);
            match content {
                Some(text) => {
                    std::fs::create_dir_all(path.parent().unwrap())?;
                    std::fs::write(&path, text)?;
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        Ok(())
    }

    /// The claims of a plan step. A claim that fails is a line of the step.
    fn apply_plan_claims(&mut self, step: &PlanStep, trees: &ReplayTrees, (before, after): (&str, &str), lines: &mut Vec<String>) {
        for claim in &step.claims {
            let at = match self.plan_anchor(claim, trees.base, trees.target, before, after) {
                Ok(at) => at,
                Err(error) => {
                    lines.push(format!("✗ claim {}: {error:#}", claim.op));
                    continue;
                }
            };
            if let Err(error) = self.claim(&claim.op, at.as_deref(), claim.args.clone()) {
                lines.push(format!("✗ claim {} at {}: {error:#}", claim.op, at.unwrap_or_default()));
            }
        }
    }

    /// Design 54: the facts of the agent of the step. The check of the change set checks each
    /// fact; a fact with a wrong form is a problem of the plan. Design 55.3: the tags of the step.
    /// A tag with a wrong form is a problem of the plan.
    fn apply_agent_facts(&mut self, step: &PlanStep, lines: &mut Vec<String>) -> Result<()> {
        let agent = semilla_core::AgentFacts {
            same: step.same.clone(),
            change: step.change.clone(),
            ..Default::default()
        };
        let tag_form = step
            .tag
            .iter()
            .find_map(|tag| semilla_core::report::parse_tag(tag).err().map(|error| format!("tag `{tag}`: {error}")));
        match semilla_verify::agent::check_form(&agent).and(tag_form.map_or(Ok(()), Err)) {
            Ok(()) => {
                let mut session = self.load_session()?;
                if let Some(open) = session.open.as_mut() {
                    open.agent = agent;
                    open.tags.clone_from(&step.tag);
                }
                self.save_session(&session)?;
            }
            Err(error) => lines.push(format!("✗ {error}")),
        }
        Ok(())
    }

    /// Design 53: the build check of the new tree of the step. A step that does not build is a
    /// problem of the plan. A check that cannot run is a problem too, with its cause. Returns the
    /// text and the notes of the check.
    fn plan_build_check(&mut self, before: &str, after: &str, stops: &mut BuildStops, lines: &mut Vec<String>) -> Result<(String, Vec<String>)> {
        let mut notes: Vec<String> = Vec::new();
        let mut build_text = String::new();
        match self.build_check(before, after) {
            crate::buildcheck::Outcome::Stored { record, lines } => {
                let mut session = self.load_session()?;
                if let Some(open) = session.open.as_mut() {
                    open.build_check = Some(record);
                }
                self.save_session(&session)?;
                notes = lines;
            }
            crate::buildcheck::Outcome::Fails { text, .. } => {
                stops.fails += 1;
                lines.push("✗ the code after the step does not build".to_string());
                build_text = text;
            }
            crate::buildcheck::Outcome::CannotRun { text } => {
                stops.cannot_run += 1;
                lines.push("✗ the build check cannot run on this machine".to_string());
                build_text = text;
            }
        }
        Ok((build_text, notes))
    }

    /// Sets the groups of the plan. A group that fails is a line of the result and a problem.
    /// A step that no plan group names is its own group, with its intent as the title, as with
    /// `semilla step` (design 24.3). Returns the lines of the groups that fail.
    pub(super) fn apply_plan_groups(&mut self, plan: &Plan, problems: &mut usize) -> Result<String> {
        let mut group_lines = String::new();
        for group in &plan.groups {
            if let Err(error) = self.group_set(&group.id, group.kind, &group.title, &group.why, group.steps.clone()) {
                put_line(&mut group_lines, &format!("✗ group {}: {error:#}", group.id));
                *problems += 1;
            }
        }
        let mut number = plan.groups.len();
        for (index, step) in plan.steps.iter().enumerate() {
            if plan.groups.iter().any(|g| g.steps.contains(&index)) {
                continue;
            }
            number += 1;
            let mut id = format!("G{number}");
            while plan.groups.iter().any(|g| g.id == id) {
                number += 1;
                id = format!("G{number}");
            }
            self.group_set(&id, GroupKind::Change, &step.intent, "", vec![index])?;
        }
        Ok(group_lines)
    }
}

impl StepLines {
    /// Design 54.13: the mark of a plan step agrees with the result of the step. A step with a
    /// false fact of the agent, a claim that is not correct, or an error has the mark `✗` and
    /// one line for each problem. `report` is the report of the step if it has a hard problem.
    pub(super) fn add_problems_of(&mut self, report: Option<&StepReport>) {
        let Some(report) = report else {
            return;
        };
        let lines = &mut self.lines;
        let wrong = |status: &semilla_core::ClaimStatus| {
            !(status.is_verified() || status.is_pending() || matches!(status, semilla_core::ClaimStatus::NotChecked { .. }))
        };
        lines.extend(report.agent_facts.iter().filter(|fact| fact.rejects()).map(|fact| {
            format!(
                "✗ fact {} of the agent is false: `--{} '{}'`",
                fact.id,
                fact.kind,
                fact.options.join("', '")
            )
        }));
        lines.extend(
            report
                .claims
                .iter()
                .filter(|claim| wrong(&claim.status))
                .map(|claim| format!("✗ claim {} is {}", claim.claim, claim.status.text())),
        );
        lines.extend(report.tags.iter().filter_map(|tag| tag.error.as_ref()).map(|error| format!("✗ {error}")));
        if lines.is_empty() {
            lines.push("✗ the step is rejected: see the result below".to_string());
        }
    }

    /// Puts the line with the mark of plan step `index`, its problems, the result line of the
    /// build check and the errors of the compiler (a block), and the notes.
    pub(super) fn put(self, text: &mut String, index: usize, intent: &str) {
        let mark = if self.lines.is_empty() { "✓" } else { "✗" };
        put_line(text, &format!("{mark} plan step {index}: {}", semilla_core::text::quoted(intent)));
        for line in self.lines {
            put_line(text, &format!("    {line}"));
        }
        for line in self.build_text.lines() {
            put_line(text, &format!("    {line}"));
        }
        for note in self.notes {
            put_line(text, &format!("    {}", note.trim_start()));
        }
    }
}

impl BuildStops {
    /// The last line of the result of an apply.
    pub(super) fn put_end_line(self, text: &mut String, ok: bool, full: bool) {
        if ok {
            text.push_str(if full {
                "the plan is accepted; run `semilla replay end`\n"
            } else {
                "phase 1 passed; `semilla status` shows phase 2. Then run `semilla replay end`\n"
            });
        } else {
            let build = match (self.fails, self.cannot_run) {
                (0, 0) => "",
                (_, 0) => "; a step that does not build needs a change of the plan",
                _ => "; for a build check that cannot run, correct the environment",
            };
            let _ = writeln!(
                text,
                "fix the plan and run `semilla replay apply` again (it starts again from the base){build}"
            );
        }
    }
}
