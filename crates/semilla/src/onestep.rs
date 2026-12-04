//! One command for each step (design 24.3): `semilla step "<intent>" [--group T]`.
//!
//! "Before" is the head tree of the last step (or `HEAD` for the first step). "After" is the
//! working tree. The step reads the tree intent file `.semilla/intent/step.intent` and stores
//! the step only when the check of the file and the build check accept it (design 137, 144).

use anyhow::{Context, Result, bail};

use crate::app::App;

#[path = "onestep_fact.rs"]
mod fact;
#[path = "onestep_run.rs"]
mod run;
#[path = "onestep_tree.rs"]
mod tree;

/// The claims that stay (design 24.2, rule 5, and design 35.3). Each other op is retired as a
/// claim.
pub(crate) const CLAIMS: &[&str] = &["no-panic", "no-unsafe", "no-io", "calls-only", "tested-by"];

/// The claims that only a stored record can have (design 54.3): a session or a plan from
/// before the facts of the agent. They keep their check. A new step cannot give them.
pub(crate) const STORED_CLAIMS: &[&str] = &["rewrite-pattern"];

/// The message for an op that is retired as a claim, or `None`.
/// [R102.7-3] The last line of `semilla step` and `semilla fact` (design 102): `remaining diff: H
/// hunk(s), L of T changed line(s)`, with the command of the full remaining diff. `None`: a record
/// of an earlier version.
pub(crate) fn remaining_end(step: &semilla_core::StepReport) -> Option<String> {
    if !step.has_states() {
        return None;
    }
    let explained = semilla_core::explain::explain(step);
    let line = semilla_core::explain::remaining_line(step, &explained);
    Some(if step.remaining.is_empty() {
        line
    } else {
        format!("{line} (`{}` prints it)", semilla_verify::views::remaining_command(step.step))
    })
}

pub(crate) fn retired_claim(op: &str) -> Option<String> {
    // Design 35.3: Semilla derives each rename and each move. A claim cannot add to the fact.
    if matches!(op, "rename" | "move-item") {
        return Some(format!(
            "the claim `{op}` is gone: Semilla derives each rename and each move as a fact; remove the claim, or state the fact with `--same 'rename OLD NEW'` or `--same 'move FROM TO'` (the claims that stay: {})",
            CLAIMS.join(", ")
        ));
    }
    // Design 54.3: a pattern is a `same` fact of the agent.
    if STORED_CLAIMS.contains(&op) {
        return Some(format!(
            "the claim `{op}` is gone: state the pattern as a fact of the step, `--same 'rewrite FROM => TO'` (the claims that stay: {})",
            CLAIMS.join(", ")
        ));
    }
    (!CLAIMS.contains(&op) && semilla_core::ops::op(op).is_some()).then(|| {
        format!(
            "the claim `{op}` is retired: Semilla derives this change as a fact; remove the claim (the claims that stay: {})",
            CLAIMS.join(", ")
        )
    })
}

/// The input of one `step` command.
#[derive(Clone, Debug, Default)]
pub(crate) struct StepRequest {
    pub intent: String,
    pub group: Option<String>,
    /// [R85.3-1] The list of the build configurations of the step (design 85): the entries of
    /// the options. Empty: the default list.
    pub configurations: Vec<String>,
    /// [R144-1] The first removed option that the command gives (an option of a typed
    /// statement), or `None`.
    pub removed: Option<&'static str>,
}

impl StepRequest {
    /// The first option of `options` that the command gives.
    pub(crate) fn first_given(options: &[(&'static str, bool)]) -> Option<&'static str> {
        options.iter().find_map(|(name, given)| given.then_some(*name))
    }
}

/// The keys of a fact that a reason can have.
pub(crate) fn fact_keys(fact: &semilla_core::report::Fact) -> Vec<String> {
    let mut keys = vec![fact.reason_place(), fact.part.clone()];
    keys.extend(fact.at.as_ref().map(|at| at.item.clone()));
    keys.extend(fact.reason_key.clone());
    keys.extend(fact.reason_item.clone());
    keys
}

/// The reason entries (`KEY=<why>`) that the open spotlights of a step need, in the order of
/// the facts: the key of each fact, one time for each key. Design 37.19: a kind with four open
/// spotlights or more gets one kind reason. A kind with fewer gets the keys of its facts. Build
/// code keeps one key for each file. `semilla step` and a tag after the commit (design 62)
/// print these entries in their commands.
pub(crate) fn missing_reasons(report: &semilla_core::report::StepReport) -> Vec<String> {
    let mut missing = Vec::new();
    // [R130-18] A spotlight of Rust code needs no reason: the form of its edit confirms it.
    let open = |fact: &&semilla_core::report::Fact| fact.spotlight && fact.reason.is_none() && !fact.rust_code;
    let kind_of = |fact: &semilla_core::report::Fact| fact.kind().filter(|kind| *kind != semilla_core::report::BUILD_CODE_KIND);
    let open_kinds: Vec<&str> = report.facts.iter().filter(open).filter_map(kind_of).collect();
    for fact in report.facts.iter().filter(open) {
        if let Some(kind) =
            kind_of(fact).filter(|kind| open_kinds.iter().filter(|open| *open == kind).count() >= semilla_core::report::KIND_REASON_MIN)
        {
            let entry = format!("{}{kind}=<why>", semilla_core::report::KIND_KEY);
            if !missing.contains(&entry) {
                missing.push(entry);
            }
            continue;
        }
        let place = fact.at.as_ref().map_or_else(|| fact.part.clone(), std::string::ToString::to_string);
        // Part B of batch 5j: the body below shows the fact with "it needs a reason" and
        // the exact anchor. The top summary does not repeat the reason line of the fact.
        // Batch 5y, B3: two facts of one item have one key. The command gives it one time.
        // Batch 7b, part 5.5: the path of the item is the key. A reason with this key
        // covers each spotlight in the item, so the command gives it one time.
        let place = fact.reason_item.clone().unwrap_or(place);
        let entry = format!("{place}=<why>");
        if !missing.contains(&entry) {
            missing.push(entry);
        }
    }
    missing
}

/// The facts of the agent that `semilla fact` adds to a stored step.
#[derive(Clone, Copy)]
pub(crate) struct FactOptions<'a> {
    pub same: &'a [String],
    pub change: &'a [String],
    pub tags: &'a [String],
    pub reasons: &'a [String],
    pub intent: &'a [semilla_core::IntentFile],
}

impl App {
    /// Runs one `step` command. Returns the text and true if the step is stored.
    pub(crate) fn step_once(&mut self, request: &StepRequest) -> Result<(String, bool)> {
        // [R99.3-1] The tree of the working files of this command is for this command only: a
        // next command (a tool call of the MCP server) writes its own tree.
        let result = self.step_once_with(request);
        self.work_tree = None;
        result
    }

    /// Removes the last stored step (`semilla undo`), so that the agent can do it again.
    pub(crate) fn undo(&mut self) -> Result<String> {
        let mut session = self.load_session()?;
        if session.open.is_some() {
            bail!("a step of the old protocol is open; remove it with `semilla old-step drop`");
        }
        if session.tagged.is_some() {
            bail!("the change set is tagged; a tagged step cannot be removed");
        }
        let step = session.changeset.steps.pop().context("no step to remove")?;
        session.rejected = None;
        session.fast_steps.retain(|index, _| *index < step.index);
        session.changeset.head_tree.clone_from(&step.tree_before);
        if session.changeset.steps.is_empty() {
            session.changeset.head_tree.clear();
        }
        for group in &mut session.changeset.groups {
            group.steps.retain(|i| *i != step.index);
        }
        session.changeset.groups.retain(|g| !g.steps.is_empty());
        self.save_session(&session)?;
        // C9: the exact command that also restores the files, and the trap of `git checkout .`.
        Ok(format!(
            "step {} {} is removed; the working tree keeps its changes\nto also restore the files of the step before: `git restore --source={} --worktree -- .` (a file that the step added stays: remove it by hand)\ndo not use `git checkout .`: it goes back to HEAD, not to the last step",
            step.index,
            semilla_core::text::quoted(&step.intent),
            step.tree_before
        ))
    }
}

#[cfg(test)]
mod tests {
    // [R99.3-1] The tree of a step command is for that command only: each return of
    // `step_once` (here an early error) clears it, so a later command of one process (a replay
    // of the MCP server, a check of an open step) writes its own tree.
    // rule- R99.3-1
    #[test]
    fn a_step_command_leaves_no_tree_for_a_later_command() {
        let dir = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("git")
            .current_dir(dir.path())
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(status.success());
        let mut app = crate::app::App::open(dir.path()).unwrap();
        app.work_tree = Some("a tree of an earlier command".into());
        let request = super::StepRequest {
            intent: " ".into(),
            ..Default::default()
        };
        assert!(app.step_once(&request).is_err());
        assert!(app.work_tree.is_none());
    }
}
