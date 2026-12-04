//! The start of one `semilla step` command: the state of the session and the two trees.

use anyhow::{Context, Result, bail};

use super::StepRequest;
use crate::app::{App, Session};

/// The session at the start of a step command, and the tree of the working files.
pub(super) struct StepTrees {
    /// The session for the step.
    pub(super) session: Session,
    /// The commit of the tagged change set that the step closes.
    pub(super) closed: Option<String>,
    /// The session before the command.
    pub(super) previous: Session,
    pub(super) tree: String,
}

impl App {
    /// The work of [`App::step_once`].
    pub(super) fn step_once_with(&mut self, request: &StepRequest) -> Result<(String, bool)> {
        // [R144-1] An option of a typed statement is removed: the step names it and stops.
        if let Some(option) = request.removed {
            bail!("`{option}`: the option is removed; state each edit in the tree intent file `.semilla/intent/step.intent`");
        }
        // [R137-2] A step with a tree intent file has its own path (design 137). [R144-1] A step
        // with no file is rejected.
        match self.tree_intent()? {
            Some(file) => self.tree_step(request, file),
            None => self.no_tree_intent(request),
        }
    }

    /// Checks the state of the session for a new step, writes the tree of the working files, and
    /// finds the tree before the step.
    pub(super) fn step_trees(&mut self, request: &StepRequest) -> Result<(StepTrees, String)> {
        if request.intent.trim().is_empty() {
            bail!("the intent has no text. The reviewer reads the intent: say what the step does, for example `semilla step \"rename the field\"`");
        }
        let mut trees = self.step_session()?;
        let session = &mut trees.session;
        let before = if session.changeset.steps.is_empty() {
            let head = self
                .repo
                .commit_tree("HEAD")
                .context("the repository has no commit; commit the base first")?;
            session.changeset.base_tree.clone_from(&head);
            head
        } else {
            session.changeset.head_tree.clone()
        };
        if before == trees.tree {
            bail!(
                "the working tree has no change since the last step (tree {}); edit the code first",
                trees.tree
            );
        }
        Ok((trees, before))
    }

    /// Loads the session and checks its state for a new step, and writes the tree of the working
    /// files.
    fn step_session(&mut self) -> Result<StepTrees> {
        let _start_span = semilla_core::tasks::span("the start of the step command");
        let mut session = self.load_session()?;
        // The record of a rejected step is for the last `semilla step` only.
        session.rejected = None;
        if session.open.is_some() {
            bail!(
                "a step of the old protocol is open (the hidden command `old-step`, for the replay); end it with `semilla old-step end`, or remove it with `semilla old-step drop`"
            );
        }
        if session.replay.is_some() {
            bail!(
                "a replay is in progress, and `semilla step` does not work in a replay; `semilla replay apply` runs the plan, and `semilla replay abort` stops the replay"
            );
        }
        let mut closed = None;
        let previous = session.clone();
        if session.tagged.is_some() {
            closed = session.tagged.take();
            session = Session::default();
        }
        // [R99.3-1] One write of the tree of the working files for the step (design 99): the
        // check, the stored step, and the build check read this tree.
        let tree = self.repo.write_tree()?;
        self.work_tree = Some(tree.clone());
        Ok(StepTrees {
            session,
            closed,
            previous,
            tree,
        })
    }
}
