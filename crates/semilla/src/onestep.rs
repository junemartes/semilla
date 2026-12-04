//! One command for each step (design 24.3): `semilla step "<intent>" [--group T]`.
//!
//! "Before" is the head tree of the last step (or `HEAD` for the first step). "After" is the
//! working tree. The step reads the tree intent file `.semilla/intent/step.intent` and stores
//! the step only when the check of the file and the build check accept it (design 137, 144).

use anyhow::{Context, Result, bail};

use crate::app::App;

#[path = "onestep_run.rs"]
mod run;
#[path = "onestep_tree.rs"]
mod tree;

/// The input of one `step` command.
#[derive(Clone, Debug, Default)]
pub(crate) struct StepRequest {
    pub intent: String,
    pub group: Option<String>,
    /// [R85.3-1] The list of the build configurations of the step (design 85): the entries of
    /// the options. Empty: the default list.
    pub configurations: Vec<String>,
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
            bail!("the session has an open step: an earlier `semilla step` did not end");
        }
        if session.tagged.is_some() {
            bail!("the change set is tagged; a tagged step cannot be removed");
        }
        let step = session.changeset.steps.pop().context("no step to remove")?;
        session.rejected = None;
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
