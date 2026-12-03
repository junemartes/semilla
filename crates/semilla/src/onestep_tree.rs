//! [R137-2] A step with a tree intent file (design 137): the file `.semilla/intent/step.intent`
//! is a list of transformations of the old syntax tree. The step is accepted only when the
//! check of the file gives `EQUAL` and the build check passes. The compiled level (the compare
//! of the compiled code, the map of pass A) does not read the file.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use semilla_core::text::{put_line, quoted};
use semilla_core::{GroupKind, IntentFile};

use super::StepRequest;
use super::run::StepTrees;
use crate::app::{App, OpenStep, RejectedStep, Session};

/// The path of the tree intent file of a step, in the repository folder.
const TREE_INTENT: &str = ".semilla/intent/step.intent";

/// The path of the typed intent file that the agent guide names.
const TYPED_INTENT: &str = ".semilla/intent/step.rs";

/// The line that says what the step with a tree intent file does not check.
const NOT_CONNECTED: &str = "note: the compiled level (the compare of the compiled code and the map of pass A) is not connected to a tree intent file in this version: the step checks the mapping of the two syntax trees and the build";

/// The result of the check of a tree intent file.
struct TreeCheck {
    accepted: bool,
    /// The errors of the intent file: each `ERROR` line of the check.
    errors: Vec<String>,
    /// The result line, the measure, each answer that rejects the file, and the review view.
    text: String,
}

/// The result of the build check of the new tree.
struct TreeBuild {
    record: Option<semilla_core::BuildCheck>,
    /// The text of the result: the lines of a pass, or the text of a fail.
    text: String,
    /// True when the code does not build; false when it builds or the check cannot run.
    fails: bool,
}

/// A step with a tree intent file: the request, the file, the trees, and the results.
struct TreeStep<'r> {
    request: &'r StepRequest,
    file: IntentFile,
    trees: StepTrees,
    before: String,
    index: usize,
}

impl App {
    /// The tree intent file of the step, or `None` for a typed step. A tree intent file with a
    /// typed intent file or with an option of a typed statement is an error.
    pub(super) fn tree_intent(&self, request: &StepRequest) -> Result<Option<IntentFile>> {
        if let Some(file) = request.intent_files.iter().find(|file| file.path.ends_with(".intent")) {
            bail!(
                "`--intent {}`: the option takes a typed intent file (a Rust file); Semilla reads a tree intent file only from `{TREE_INTENT}`, with no option",
                file.path
            );
        }
        let path = self.repo.root.join(TREE_INTENT);
        if !path.is_file() {
            return Ok(None);
        }
        if self.repo.root.join(TYPED_INTENT).is_file() || !request.intent_files.is_empty() {
            bail!(
                "the step has a tree intent file (`{TREE_INTENT}`) and a typed intent file (`{TYPED_INTENT}` or `--intent`); a step has one form of the intent file: remove one of them"
            );
        }
        let typed = [
            ("--same", request.same.len()),
            ("--change", request.change.len()),
            ("--claim", request.claims.len()),
            ("--reason", request.reasons.len()),
            ("--tag", request.tags.len()),
        ];
        if let Some((option, _)) = typed.iter().find(|(_, count)| *count > 0) {
            bail!("the step has a tree intent file (`{TREE_INTENT}`), and a step with it takes no `{option}`: state each edit in the file");
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read the intent file `{TREE_INTENT}`"))?;
        Ok(Some(IntentFile {
            path: TREE_INTENT.to_string(),
            text,
        }))
    }

    /// Runs one step with a tree intent file. Returns the text and true if the step is stored.
    pub(super) fn tree_step(&mut self, request: &StepRequest, file: IntentFile) -> Result<(String, bool)> {
        let (trees, before) = self.step_trees(request)?;
        let step = TreeStep {
            request,
            index: trees.session.changeset.steps.len(),
            file,
            trees,
            before,
        };
        let check = step.check(self)?;
        if !check.errors.is_empty() {
            bail!("the intent file has errors:\n{}", check.errors.join("\n"));
        }
        let build = step.build(self);
        let mut text = String::new();
        if let Some(commit) = &step.trees.closed {
            put_line(
                &mut text,
                &format!("the change set of {commit} is tagged and closed; a new change set starts at HEAD"),
            );
        }
        if check.accepted && !build.fails && build.record.is_some() {
            step.accept(self, &check, build, text)
        } else {
            step.reject(self, &check, &build, text)
        }
    }
}

impl TreeStep<'_> {
    /// The check of the intent file on the tree before the step and the working tree.
    fn check(&self, app: &App) -> Result<TreeCheck> {
        let load = |tree: &str| -> Result<semilla_transform::Files> {
            let folder = app.repo.materialize(tree)?;
            semilla_transform::Files::load(&folder).with_context(|| format!("cannot read the files of the tree {tree}"))
        };
        let (old, new) = (load(&self.before)?, load(&self.trees.tree)?);
        let mapping = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &self.file.text,
        };
        let verdict = mapping.check();
        let answers = verdict.answers();
        let errors: Vec<String> = answers
            .iter()
            .filter_map(|answer| answer.strip_prefix("ERROR "))
            .map(|error| format!("  {TREE_INTENT}: {error}"))
            .collect();
        let mut text = format!("  intent file `{TREE_INTENT}` (a list of transformations of the old syntax tree):\n");
        put_line(&mut text, &format!("  {}", verdict.result_line()));
        let measure = verdict.measure().unwrap_or_default();
        measure.lines().for_each(|line| put_line(&mut text, &format!("  {line}")));
        answers
            .iter()
            .flat_map(|answer| answer.lines())
            .for_each(|line| put_line(&mut text, &format!("  {line}")));
        put_line(&mut text, &format!("  {NOT_CONNECTED}"));
        if let Some(review) = verdict.review() {
            let _ = write!(text, "\nreview view:\n{review}");
        }
        Ok(TreeCheck {
            accepted: verdict.accepted(),
            errors,
            text,
        })
    }

    /// The build check of the working tree, as for a typed step.
    fn build(&self, app: &mut App) -> TreeBuild {
        match app.build_check_with(&self.before, &self.trees.tree, None) {
            crate::buildcheck::Outcome::Stored { record, lines } => TreeBuild {
                record: Some(record),
                text: lines.iter().fold(String::new(), |mut out, line| {
                    let _ = writeln!(out, "{line}");
                    out
                }),
                fails: false,
            },
            crate::buildcheck::Outcome::Fails { text, .. } => TreeBuild {
                record: None,
                text,
                fails: true,
            },
            crate::buildcheck::Outcome::CannotRun { text } => TreeBuild {
                record: None,
                text,
                fails: false,
            },
        }
    }

    /// The base line of the first step of a change set.
    fn base_line(&self, app: &mut App) -> String {
        if self.index > 0 {
            return String::new();
        }
        app.base_notice(&semilla_core::ChangeSet::default(), None)
            .map_or_default(|notice| format!("{notice}\n"))
    }

    /// Stores the step with the text of the intent file, and puts it in its group.
    fn accept(self, app: &mut App, check: &TreeCheck, build: TreeBuild, mut text: String) -> Result<(String, bool)> {
        let mut session = self.trees.session.clone();
        session.open = Some(OpenStep {
            intent: self.request.intent.clone(),
            tree_before: self.before.clone(),
            claims: Vec::new(),
            reasons: BTreeMap::new(),
            build_check: build.record,
            agent: semilla_core::AgentFacts {
                tree_intent: Some(self.file.clone()),
                ..Default::default()
            },
            tags: Vec::new(),
            configurations: Some(self.request.configurations.clone()),
        });
        app.save_session(&session)?;
        app.step_end_with(false)?;
        let group = app.store_group(self.request, self.index, GroupKind::Change)?;
        app.put_head_note(self.index, &mut text, &group.base_tree);
        put_line(
            &mut text,
            &format!(
                "accepted: step {} {} stored in group {} {}",
                self.index,
                quoted(&self.request.intent),
                group.id,
                quoted(&group.title)
            ),
        );
        text.push_str(&build.text);
        text.push_str(&self.base_line(app));
        text.push_str(&check.text);
        Ok((text, true))
    }

    /// Saves the session with no new step, and gives the text of the reject.
    fn reject(self, app: &mut App, check: &TreeCheck, build: &TreeBuild, mut text: String) -> Result<(String, bool)> {
        let intent = quoted(&self.request.intent);
        let head = if check.accepted && build.record.is_none() && !build.fails {
            format!("not stored: step {} {intent}: the build check cannot run on this machine", self.index)
        } else {
            format!("rejected: step {} {intent} is not stored", self.index)
        };
        put_line(&mut text, &head);
        text.push_str(&build.text);
        text.push_str(&self.base_line(app));
        text.push_str(&check.text);
        let causes: Vec<&str> = [
            (!check.accepted).then_some("the check of the intent file does not give `EQUAL`"),
            build.fails.then_some("the build check fails: the code after the step does not build"),
            (build.record.is_none() && !build.fails).then_some("the build check cannot run on this machine"),
        ]
        .into_iter()
        .flatten()
        .collect();
        text.push('\n');
        put_line(
            &mut text,
            &format!(
                "not stored: {}; correct the intent file or the code, then run the same command again: semilla step {intent}",
                causes.join("; ")
            ),
        );
        let mut restore: Session = if self.trees.closed.is_some() {
            self.trees.previous
        } else {
            self.trees.session
        };
        restore.open = None;
        restore.rejected = Some(RejectedStep {
            intent: self.request.intent.clone(),
            cause: causes.join("; "),
            command: None,
            step: None,
        });
        app.save_session(&restore)?;
        Ok((text, false))
    }
}
