//! The phases of one `semilla step` command: the input, the open step, pass A, the check, and
//! the order of the end phases.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use semilla_core::{Anchor, Claim};

use super::{CLAIMS, EarlyTask, ReasonSplit, StepRequest, reason_splits, retired_claim, split_words};
use crate::app::{App, CheckResult, OpenStep, Session};

/// The state of one `semilla step` command after its input is read and its step is open.
pub(super) struct StepRun<'r> {
    pub(super) request: &'r StepRequest,
    /// The result of the background check for the stored steps, if it is complete (D7).
    pub(super) background: Option<crate::background::StoredReport>,
    /// The commit of the tagged change set that this step closes.
    pub(super) closed: Option<String>,
    /// The session before the command.
    pub(super) previous: Session,
    /// The session to restore when the step is not stored: the counter of the stored claims.
    pub(super) saved: Session,
    /// The tree of the working files.
    pub(super) tree: String,
    /// The tree before the step.
    pub(super) before: String,
    /// The highest id of a stored claim of the change set.
    pub(super) highest: usize,
    pub(super) claim_count: usize,
    /// The id and the text of each claim of the request.
    pub(super) claim_texts: Vec<(String, String)>,
    pub(super) claim_anchors: Vec<String>,
    /// Each `--reason` text with its key and its reason.
    pub(super) reason_keys: Vec<(String, String, String)>,
    /// The other possible keys of each `--reason` text with two `=` or more.
    pub(super) other_splits: Vec<ReasonSplit>,
    /// The index of the new step.
    pub(super) index: usize,
    /// True when the step has the compiled check.
    pub(super) full: bool,
    /// The value of `App::no_bodies` before the command.
    pub(super) no_bodies: bool,
}

/// The session at the start of a step command, and the tree of the working files.
pub(super) struct StepTrees {
    /// The session for the step.
    pub(super) session: Session,
    background: Option<crate::background::StoredReport>,
    /// The commit of the tagged change set that the step closes.
    pub(super) closed: Option<String>,
    /// The session before the command.
    pub(super) previous: Session,
    pub(super) tree: String,
}

/// The claims, the reasons, and their keys of a step request.
struct StepInput {
    claims: Vec<Claim>,
    claim_texts: Vec<(String, String)>,
    reasons: BTreeMap<String, String>,
    reason_keys: Vec<(String, String, String)>,
    other_splits: Vec<ReasonSplit>,
}

impl App {
    /// The work of [`App::step_once`].
    pub(super) fn step_once_with(&mut self, request: &StepRequest) -> Result<(String, bool)> {
        // [R137-2] A step with a tree intent file has its own path (design 137).
        if let Some(file) = self.tree_intent(request)? {
            return self.tree_step(request, file);
        }
        let mut run = self.step_start(request)?;
        // [R96.8-1] A step with no compiled build always runs the build check with its own
        // `cargo check` (design 53), and the check of the step does not read it: it starts now.
        // The end of the value waits for the task, after the end of the span below.
        let mut early = EarlyTask::start((!run.full).then(|| (self.repo.clone(), run.tree.clone())));
        run.print_early_map(self);
        let result = run.first_check(self);
        // [R99.7-1] The end of the step command (the build check, the text, the stored step) is
        // on the time line (design 99).
        let _end_span = semilla_core::tasks::span("the end of the step command");
        let result = run.settle(self, result)?;
        let end = run.step_end(self, result, &mut early)?;
        if !end.accepted || end.build_stop.is_some() {
            return run.reject(self, &end);
        }
        run.accept(self, &end)
    }

    /// Reads the input of the step, opens the step in the session, and saves the session.
    fn step_start<'r>(&mut self, request: &'r StepRequest) -> Result<StepRun<'r>> {
        let (
            StepTrees {
                mut session,
                background,
                closed,
                previous,
                tree,
            },
            before,
        ) = self.step_trees(request)?;
        let agent = request.agent_facts()?;
        // The claim ids count the stored claims of the change set (trial 4, D14): a rejected step
        // stores no claim, so its ids are free again. The first stored claim is `c1`.
        let highest = session
            .changeset
            .steps
            .iter()
            .flat_map(|s| &s.claims)
            .filter_map(|c| c.id.strip_prefix('c').and_then(|n| n.parse::<usize>().ok()))
            .max()
            .unwrap_or(0);
        let input = self.step_input(request, highest)?;
        // B1: phase 2 runs in the command, so the result is final: phase 2 can reject a step (an
        // indirect change with no known cause). With `--fast`, phase 2 runs now only when a
        // property claim needs it. [R106.19-3] A candidate pair of the matcher needs no phase 2:
        // the pairs of pass A come from the syntax, and pass B only labels them.
        let property = input
            .claims
            .iter()
            .find(|c| semilla_core::ops::op(&c.op).is_some_and(|i| i.kind == semilla_core::OpKind::Property))
            .map(|c| c.op.clone());
        // Design 83: each step builds the two trees and has their MIR (the compiled check: the
        // build, the MIR compare, a compare result on each fact).
        let full = !request.fast || property.is_some();
        let index = session.changeset.steps.len();
        let claim_count = input.claims.len();
        let claim_anchors: Vec<String> = input
            .claims
            .iter()
            .filter_map(|claim| claim.at.as_ref().map(std::string::ToString::to_string))
            .collect();
        session.open = Some(OpenStep {
            intent: request.intent.clone(),
            tree_before: before.clone(),
            claims: input.claims,
            reasons: input.reasons,
            build_check: None,
            agent,
            tags: request.tags.clone(),
            configurations: Some(request.configurations.clone()),
        });
        // The session to restore when the step is not stored: the counter of the stored claims.
        let mut saved = session.clone();
        saved.last_claim = highest;
        session.last_claim = highest + claim_count;
        self.save_session(&session)?;
        let no_bodies = self.no_bodies;
        self.no_bodies = no_bodies || !full;
        Ok(StepRun {
            request,
            background,
            closed,
            previous,
            saved,
            tree,
            before,
            highest,
            claim_count,
            claim_texts: input.claim_texts,
            claim_anchors,
            reason_keys: input.reason_keys,
            other_splits: input.other_splits,
            index,
            full,
            no_bodies,
        })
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
        // The result of the background check for the stored steps, if it is complete (D7).
        let background = crate::background::stored_for(self, "session", &crate::background::changeset_hash(&session.changeset));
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
            background,
            closed,
            previous,
            tree,
        })
    }

    /// Parses the claims and the reasons of the request.
    fn step_input(&mut self, request: &StepRequest, highest: usize) -> Result<StepInput> {
        let mut claims = Vec::new();
        let mut claim_texts: Vec<(String, String)> = Vec::new();
        for (offset, text) in request.claims.iter().enumerate() {
            let id = format!("c{}", highest + offset + 1);
            let claim = self.parse_claim(text, id.clone())?;
            claim_texts.push((id, text.clone()));
            claims.push(claim);
        }
        let mut reasons = BTreeMap::new();
        // Each `--reason` text with its key, to find a reason that no fact uses.
        let mut reason_keys: Vec<(String, String, String)> = Vec::new();
        for text in &request.reasons {
            let (anchor, reason) = text.split_once('=').with_context(|| format!("`--reason {text}` is not ANCHOR=TEXT"))?;
            let anchor = self.resolve_anchor(anchor.trim(), false)?;
            let key = anchor.parse::<Anchor>().map(|a| a.to_string()).unwrap_or(anchor);
            if reason.trim().is_empty() {
                bail!("`--reason {text}`: the reason has no text. The reviewer reads the reason: say why the change is correct");
            }
            reason_keys.push((text.clone(), key.clone(), reason.trim().to_string()));
            reasons.insert(key, reason.trim().to_string());
        }
        let other_splits = other_reason_splits(request, &reasons);
        for split in &other_splits {
            reasons.entry(split.key.clone()).or_insert_with(|| split.reason.clone());
        }
        Ok(StepInput {
            claims,
            claim_texts,
            reasons,
            reason_keys,
            other_splits,
        })
    }

    /// Parses the claim `text` of the command (`OP ANCHOR key=value …`) with the id `id`.
    fn parse_claim(&mut self, text: &str, id: String) -> Result<Claim> {
        let words = split_words(text);
        let Some(op) = words.first() else { bail!("an empty `--claim`") };
        if let Some(message) = retired_claim(op).or_else(|| semilla_core::ops::retired(op)) {
            bail!("{message}");
        }
        let info = semilla_core::ops::op(op).with_context(|| format!("unknown claim `{op}`; the claims are: {}", CLAIMS.join(", ")))?;
        let mut at = None;
        let mut args = serde_json::Map::new();
        for word in &words[1..] {
            match word.split_once('=') {
                Some((key, value)) if !key.contains("::") && !key.contains(':') => {
                    if let Some(message) = semilla_core::ops::retired_arg(key) {
                        bail!("{message}");
                    }
                    let value = serde_json::from_str(value).unwrap_or_else(|_| serde_json::Value::String(value.to_string()));
                    args.insert(key.to_string(), value);
                }
                _ if at.is_none() => {
                    let identity = matches!(op.as_str(), "rename" | "move-item");
                    let resolved = self.resolve_anchor(word, identity)?;
                    at = Some(resolved.parse::<Anchor>().map_err(|e| anyhow::anyhow!("{e}"))?);
                }
                _ => bail!("`--claim {text}`: a claim has one anchor and `key=value` arguments"),
            }
        }
        if let Some(missing) = info.args.iter().find(|arg| !args.contains_key(**arg)) {
            bail!("`{op}` needs the argument `{missing}`; `semilla ops {op}` shows an example");
        }
        Ok(Claim {
            id,
            op: op.clone(),
            at,
            args,
        })
    }
}

impl StepRequest {
    /// The facts of the agent of the request, after the check of their form (design 54) and of
    /// the form of each tag (design 55.3). The check of the facts and of the positions comes later.
    fn agent_facts(&self) -> Result<semilla_core::AgentFacts> {
        let agent = semilla_core::AgentFacts {
            same: self.same.clone(),
            change: self.change.clone(),
            intent: self.intent_files.clone(),
            ..Default::default()
        };
        if let Err(message) = semilla_verify::agent::check_form(&agent) {
            bail!("{message}");
        }
        for tag in &self.tags {
            if let Err(message) = semilla_core::report::parse_tag(tag) {
                bail!("`--tag '{tag}'`: {message}");
            }
        }
        Ok(agent)
    }
}

/// The other possible keys of each `--reason` text. A key can have a `=` (a manifest key with a
/// `cfg(…)` condition), and a reason can have one too. So a text with two `=` or more has more
/// than one possible key (design 37.6). The check runs with each possible key. Then the facts
/// tell which key is open, and the longest open key is the key of the text (`reason_splits`).
fn other_reason_splits(request: &StepRequest, reasons: &BTreeMap<String, String>) -> Vec<ReasonSplit> {
    let first_keys: BTreeSet<String> = reasons.keys().cloned().collect();
    let mut other_splits: Vec<ReasonSplit> = Vec::new();
    for (index, text) in request.reasons.iter().enumerate() {
        for (at, _) in text.match_indices('=').skip(1) {
            let (key, reason) = (text[..at].trim(), text[at + 1..].trim());
            if reason.is_empty() || first_keys.contains(key) {
                continue;
            }
            other_splits.push(ReasonSplit {
                text: index,
                key: key.to_string(),
                reason: reason.to_string(),
            });
        }
    }
    other_splits
}

impl StepRun<'_> {
    /// The session to save when the step is not stored: a step that closes a tagged change set
    /// keeps that change set as it was.
    pub(super) fn restore(&self) -> Session {
        let mut restore = if self.closed.is_some() {
            self.previous.clone()
        } else {
            self.saved.clone()
        };
        restore.open = None;
        restore
    }

    /// [R106.30-1] Pass A first: its map goes to the error output before the build of the
    /// compiled code. An error of pass A stops nothing: the check of the step gives it.
    fn print_early_map(&self, app: &mut App) {
        if self.full
            && self.request.early
            && !self.no_bodies
            && let Ok(text) = app.early_map(self.index)
        {
            use std::io::Write as _;
            let mut out = std::io::stderr().lock();
            let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        }
    }

    /// The check of the open step, on the time line.
    fn first_check(&self, app: &mut App) -> Result<CheckResult> {
        let _check_span = semilla_core::tasks::span("the check of the step");
        app.check(Some(self.index), false)
    }

    /// Chooses the key of each `--reason` text with two `=` or more (design 37.6), and checks
    /// the step again when a key changes the result. An error of the check restores the session.
    fn settle(&mut self, app: &mut App, mut result: Result<CheckResult>) -> Result<CheckResult> {
        if !self.other_splits.is_empty()
            && let Ok(found) = &result
            && self.choose_keys(app, found)?
        {
            // A key that is not the key of its text gave a reason to a fact: the result
            // is not the result of the final keys. The check runs again.
            app.no_bodies = self.no_bodies || !self.full;
            result = app.check(Some(self.index), false);
        }
        app.no_bodies = self.no_bodies;
        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                // A step that stops with an error starts nothing too (batch 5n, A6): the tagged
                // change set stays as it was.
                app.save_session(&self.restore())?;
                Err(error)
            }
        }
    }

    /// Stores the chosen key of each `--reason` text in the open step. Gives true when the
    /// check must run again.
    fn choose_keys(&mut self, app: &App, found: &CheckResult) -> Result<bool> {
        let report = found.report.steps.first().cloned().unwrap_or_default();
        let (chosen, again) = reason_splits(&report, &self.claim_anchors, &self.reason_keys, &self.other_splits);
        let mut reasons = BTreeMap::new();
        for (index, (_, key, reason)) in self.reason_keys.iter_mut().enumerate() {
            if let Some(split) = chosen.get(&index) {
                (*key, *reason) = (split.key.clone(), split.reason.clone());
            }
            reasons.insert(key.clone(), reason.clone());
        }
        // The stored step has only the key of each text.
        let mut session = app.load_session()?;
        if let Some(open) = session.open.as_mut() {
            open.reasons = reasons;
        }
        app.save_session(&session)?;
        Ok(again)
    }
}
