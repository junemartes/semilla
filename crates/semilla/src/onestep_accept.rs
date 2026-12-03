//! The store writes and the text of an accepted step: the step, its group, the result of the
//! change set, and the phase 2 state of the earlier steps of `--fast`.

use semilla_core::GroupKind;
use semilla_core::text::put_line;

use anyhow::Result;

use super::end::StepEnd;
use super::run::StepRun;
use super::{StepRequest, fast_step_lines, remaining_end};
use crate::app::{App, Session};

/// The group of a stored step.
pub(super) struct StoredGroup {
    pub(super) id: String,
    pub(super) title: String,
    /// The base tree of the change set.
    pub(super) base_tree: String,
}

impl App {
    /// Puts the stored step `index` in its group: the group with the title of the step, or a
    /// new group.
    pub(super) fn store_group(&mut self, request: &StepRequest, index: usize, step_kind: GroupKind) -> Result<StoredGroup> {
        let title = request.group.clone().unwrap_or_else(|| request.intent.clone());
        let session = self.load_session()?;
        let found = session.changeset.groups.iter().find(|g| g.title == title).cloned();
        let (id, kind, why, mut steps) = match found {
            Some(group) => (
                group.id,
                semilla_verify::organize::merge_kinds(group.kind, step_kind),
                group.why,
                group.steps,
            ),
            None => (format!("G{}", session.changeset.groups.len() + 1), step_kind, String::new(), Vec::new()),
        };
        steps.push(index);
        self.group_set(&id, kind, &title, &why, steps)?;
        Ok(StoredGroup {
            id,
            title,
            base_tree: session.changeset.base_tree,
        })
    }

    /// B4: a commit between the steps makes `tag` fail. Puts a note with the fix in `text`.
    pub(super) fn put_head_note(&self, index: usize, text: &mut String, base_tree: &str) {
        if index > 0 {
            let head = self.repo.commit_tree("HEAD").unwrap_or_default();
            if head != base_tree {
                let route = match self.base_commit(base_tree) {
                    Some(base) => format!("; before `semilla tag`, run `git reset --soft {base}` and make one commit"),
                    None => String::new(),
                };
                put_line(
                    text,
                    &format!("note: HEAD moved since the change set began (do not commit between steps){route}"),
                );
            }
        }
    }
}

impl StepRun<'_> {
    /// Stores the step, its group, and the result of the change set, and gives the text of the
    /// accepted step.
    pub(super) fn accept(&self, app: &mut App, end: &StepEnd) -> Result<(String, bool)> {
        let index = self.index;
        let mut text = end.text.clone();
        self.store_step(app, end)?;
        let group = self.store_group(app, &end.report)?;
        self.store_result(app)?;
        app.put_head_note(self.index, &mut text, &group.base_tree);
        let fast_lines = self.fast_states(app)?;
        let result_line = if self.full {
            "accepted"
        } else {
            "accepted (phase 1; phase 2 runs in the background: `semilla status`)"
        };
        put_line(
            &mut text,
            &format!(
                "{result_line}: step {index} {} stored in group {} {}",
                semilla_core::text::quoted(&self.request.intent),
                group.id,
                semilla_core::text::quoted(&group.title)
            ),
        );
        for line in &end.build_lines {
            put_line(&mut text, line);
        }
        text.push_str(&end.base_line);
        text.push_str(&end.sandbox_line);
        text.push_str(&fast_lines);
        end.put_unused_lines(&mut text);
        text.push_str(&end.body);
        text.push('\n');
        if self.full {
            // B1: the final result has the pair warnings of the step, so that `tag` brings no
            // new information.
            for pair in &end.result.report.pairs {
                put_line(&mut text, &format!("  ! pair: {}", pair.text()));
            }
        }
        if self.request.tree {
            text.push_str(&end.result.tree.render());
        }
        // [R102.7-3] The last line: the size of the remaining diff (design 102).
        if let Some(line) = end.result.report.steps.iter().find(|step| step.step == index).and_then(remaining_end) {
            put_line(&mut text, &line);
        }
        Ok((text, true))
    }

    /// Stores the open step with the record of the build check. The stored step keeps the hash
    /// of each body that its claims read (design 67, part D).
    fn store_step(&self, app: &mut App, end: &StepEnd) -> Result<()> {
        // Accepted: store the step and its group. The record keeps the result of the build check.
        let mut session = app.load_session()?;
        if let Some(open) = session.open.as_mut() {
            open.build_check.clone_from(&end.build_record);
        }
        app.save_session(&session)?;
        app.step_end_with(false)?;
        if !end.report.intent_claims.is_empty() {
            let mut session = app.load_session()?;
            if let Some(step) = session.changeset.steps.get_mut(self.index) {
                step.agent.intent_reads = crate::app::intent_reads(&end.report);
                // R76.1-1: the key of the record of the printed text is the stored step.
                app.store_printed(step, &end.report, &end.outside);
            }
            app.save_session(&session)?;
        }
        Ok(())
    }

    /// Puts the stored step in its group, with the kind from the facts and the compare results.
    fn store_group(&self, app: &mut App, report: &semilla_core::report::StepReport) -> Result<StoredGroup> {
        let mut session = app.load_session()?;
        session.last_claim = self.highest + self.claim_count;
        app.save_session(&session)?;
        // The kind comes from the facts and the compare results (phase 2). In phase 1 a compare
        // result is pending, so the kind is `change`, and the review computes it again from the
        // full report.
        let step_kind = semilla_verify::organize::derived_kind(&[report]).unwrap_or(GroupKind::Change);
        app.store_group(self.request, self.index, step_kind)
    }

    /// Stores the result of the change set after the output, or queues the background check.
    fn store_result(&self, app: &mut App) -> Result<()> {
        // The background check gets the change set with the group of the step, so that the stored
        // result agrees with the session of the next command.
        let stored_set = app.load_session()?.changeset;
        // Design 37.21: a change set of one step has its full result in this process. The step
        // stores it, so the background check and `semilla review` do not check the step again.
        // A failure here is not a failure of the step: the background check does the work.
        // [R77.3-3] A full compiled step stores the result of its change set also with more
        // than one step: `semilla status --verbose` then shows the result of this check (the
        // budgets in solver steps give the same result in each check, R77.2-1), and no
        // background worker starts. Only a step that stores no result queues the check. A change
        // set with a step of `--fast` keeps the background check (the earlier rule): the state of
        // that step comes from the background result (D7).
        let fast_steps = app.load_session().map_or(true, |session| !session.fast_steps.is_empty());
        // [R96.9-1] The store write of the result comes after the output (design 96): the caller
        // runs `finish_deferred` after it prints the text. The text does not read the result.
        if self.full && !app.no_bodies && (stored_set.steps.len() == 1 || !fast_steps) {
            app.deferred = Some(stored_set);
        } else {
            app.queue_session(&stored_set)?;
        }
        Ok(())
    }

    /// D7 (brief 5h, C2): a step of `--fast` has no final result. Each later step prints the
    /// phase 2 state of each such step. A step that runs phase 2 computes the state now: the
    /// records of the trees are in the cache after the background check, so this costs little.
    /// Saves the states, and gives their lines.
    fn fast_states(&self, app: &mut App) -> Result<String> {
        let mut session = app.load_session()?;
        let mut first_rejected = None;
        let mut final_lines = String::new();
        for earlier in session.fast_steps.keys().copied().collect::<Vec<_>>() {
            self.fast_state(app, &mut session, earlier, &mut first_rejected, &mut final_lines);
        }
        let route = first_rejected.as_ref().map(|step| app.fix_route(&session.changeset, step, false));
        let fast_lines = final_lines + &fast_step_lines(&session, route);
        if !self.full {
            session.fast_steps.insert(self.index, None);
        }
        app.save_session(&session)?;
        Ok(fast_lines)
    }

    /// Sets the phase 2 state of the earlier step `earlier` of `--fast` in `session`.
    fn fast_state(
        &self,
        app: &mut App,
        session: &mut Session,
        earlier: usize,
        first_rejected: &mut Option<semilla_core::report::StepReport>,
        final_lines: &mut String,
    ) {
        let report = if self.full {
            match app.check(Some(earlier), false) {
                Ok(result) => result.report.steps.first().cloned(),
                Err(error) => {
                    session
                        .fast_steps
                        .insert(earlier, Some(format!("{error:#}").lines().next().unwrap_or_default().to_string()));
                    return;
                }
            }
        } else {
            // A step of `--fast` runs no phase 2. The background check has the result when
            // it is complete for the change set before this step.
            self.background
                .as_ref()
                .and_then(|stored| stored.report.steps.iter().find(|step| step.step == earlier).cloned())
        };
        match report {
            Some(step) if !step.accepted() => {
                session.fast_steps.insert(earlier, Some(crate::app::step_problems(&step).join("; ")));
                first_rejected.get_or_insert(step);
            }
            Some(_) => {
                // Phase 2 accepts the step: the result is final.
                session.fast_steps.remove(&earlier);
                put_line(final_lines, &format!("step {earlier}: phase 2 accepted"));
            }
            None => {}
        }
    }
}
