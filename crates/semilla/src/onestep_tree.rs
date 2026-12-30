//! [R137-2] A step with a tree intent file (design 137): the file `.semilla/intent/step.intent`
//! is a list of transformations of the old syntax tree. The step is accepted only when the
//! check of the file gives `EQUAL` and the build check passes. The step prints no compiled
//! level: each reader of the stored step gives each statement its judgment (design 138).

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

/// The line that says where the judgment of the compiled level of the step is.
const NOT_CONNECTED: &str = "note: the step checks the mapping of the two syntax trees and the build; the judgment of each statement by the compiled level is in `semilla status --wait --verbose` (design 138)";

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

/// The results of the checks of the new tree with the compilers.
struct Compiled {
    build: TreeBuild,
    types: crate::typecheck::TypeChecks,
}

impl Compiled {
    /// Why the step is not stored: one text for each check.
    fn causes(&self) -> impl Iterator<Item = &'static str> {
        let cannot_run = self.build.record.is_none() && !self.build.fails;
        [
            self.build
                .fails
                .then_some("the build check fails: the code after the step does not build"),
            cannot_run.then_some("the build check cannot run on this machine"),
            self.types.fails.then_some("the type check fails: the step makes an error"),
        ]
        .into_iter()
        .flatten()
    }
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
    /// The tree intent file of the step, or `None` when the repository has no file. A tree
    /// intent file next to a typed intent file is an error.
    pub(crate) fn tree_intent(&self) -> Result<Option<IntentFile>> {
        let path = self.repo.root.join(TREE_INTENT);
        if !path.is_file() {
            return Ok(None);
        }
        if self.repo.root.join(TYPED_INTENT).is_file() {
            bail!(
                "the step has a tree intent file (`{TREE_INTENT}`) and a typed intent file (`{TYPED_INTENT}`); a step has one form of the intent file: remove one of them"
            );
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read the intent file `{TREE_INTENT}`"))?;
        Ok(Some(IntentFile {
            path: TREE_INTENT.to_string(),
            text,
        }))
    }

    /// [R144-1] A step with a diff and no tree intent file is rejected, and nothing is stored.
    /// The text names each changed file and each changed node that no statement maps (the
    /// inventory of the library), and the guide of the file.
    pub(super) fn no_tree_intent(&mut self, request: &StepRequest) -> Result<(String, bool)> {
        let (trees, before) = self.step_trees(request)?;
        let mut text = String::new();
        put_line(
            &mut text,
            &format!(
                "rejected: step {} {} is not stored",
                trees.session.changeset.steps.len(),
                quoted(&request.intent)
            ),
        );
        text.push_str(&self.no_file_text(&before, &trees.tree)?);
        Ok((text, false))
    }

    /// The text of a step with no tree intent file, after the head line: the file that the step
    /// needs, each changed node that no statement maps, and the guide of the file.
    fn no_file_text(&self, before: &str, after: &str) -> Result<String> {
        let (old, new) = (self.tree_files(before)?, self.tree_files(after)?);
        let inventory = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: "",
        }
        .inventory("old");
        let mut text = String::new();
        put_line(
            &mut text,
            &format!("the step needs a tree intent file `{TREE_INTENT}`: a list of transformations of the old syntax tree"),
        );
        put_line(&mut text, "not mapped:");
        inventory.text.lines().for_each(|line| put_line(&mut text, &format!("  {line}")));
        put_line(&mut text, "the guide of the file: `semilla intent doc`");
        Ok(text)
    }

    /// The tree intent file of the next step of the working tree (`semilla expand` on the
    /// working tree). The file must be one that the check of `semilla step` accepts; else the
    /// error has the text of the reject of `semilla step`. The command runs no build check.
    pub(crate) fn next_step_intent(&self, index: usize, before: &str, after: &str) -> Result<IntentFile> {
        let head = format!("rejected: step {index} of the working tree is not a step that `semilla step` stores");
        let Some(file) = self.tree_intent()? else {
            bail!("{head}\n{}", self.no_file_text(before, after)?);
        };
        let check = self.check_tree_file(&file, before, after)?;
        if !check.errors.is_empty() {
            bail!("the intent file has errors:\n{}", check.errors.join("\n"));
        }
        if !check.accepted {
            bail!(
                "{head}\n{}\nnot stored: the check of the intent file does not give `EQUAL`; correct the intent file or the code",
                check.text
            );
        }
        Ok(file)
    }

    /// [R85.2-2] A feature of the list of the step that no tree of the step has is an error of
    /// the command.
    fn check_step_list(&self, before: &str, after: &str, configurations: &[String]) -> Result<()> {
        let step = semilla_core::Step {
            index: 0,
            intent: String::new(),
            claims: Vec::new(),
            tree_before: before.to_string(),
            tree_after: after.to_string(),
            reasons: BTreeMap::new(),
            syntax_only: false,
            build_check: None,
            type_checks: Vec::new(),
            agent: semilla_core::AgentFacts::default(),
            tags: Vec::new(),
            configurations: Some(configurations.to_vec()),
        };
        semilla_compiled::oracle::NormalOracle {
            repo: self.repo.clone(),
            code: semilla_repo::buildcode::BuildCode::default(),
            mode: self.mode,
            log: std::sync::Arc::default(),
            added: std::sync::Mutex::default(),
        }
        .check_list(&step)
    }

    /// The files of a tree, for the check of the library.
    pub(crate) fn tree_files(&self, tree: &str) -> Result<semilla_transform::Files> {
        let folder = self.repo.materialize(tree)?;
        semilla_transform::Files::load(&folder).with_context(|| format!("cannot read the files of the tree {tree}"))
    }

    /// Runs one step with a tree intent file. Returns the text and true if the step is stored.
    pub(super) fn tree_step(&mut self, request: &StepRequest, file: IntentFile) -> Result<(String, bool)> {
        let (trees, before) = self.step_trees(request)?;
        self.check_step_list(&before, &trees.tree, &request.configurations)?;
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
        let compiled = Compiled {
            build: step.build(self),
            types: self.type_checks(&step.before, &step.trees.tree)?,
        };
        let mut text = String::new();
        if let Some(commit) = &step.trees.closed {
            put_line(
                &mut text,
                &format!("the change set of {commit} is tagged and closed; a new change set starts at HEAD"),
            );
        }
        if check.accepted && compiled.causes().next().is_none() {
            step.accept(self, &check, compiled, text)
        } else {
            step.reject(self, &check, &compiled, text)
        }
    }
}

impl TreeStep<'_> {
    /// The check of the intent file on the tree before the step and the working tree.
    fn check(&self, app: &App) -> Result<TreeCheck> {
        app.check_tree_file(&self.file, &self.before, &self.trees.tree)
    }

    /// The build check of the working tree, as for a typed step.
    fn build(&self, app: &mut App) -> TreeBuild {
        match app.build_check(&self.before, &self.trees.tree) {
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
    fn accept(self, app: &mut App, check: &TreeCheck, compiled: Compiled, mut text: String) -> Result<(String, bool)> {
        let mut session = self.trees.session.clone();
        session.open = Some(OpenStep {
            intent: self.request.intent.clone(),
            tree_before: self.before.clone(),
            claims: Vec::new(),
            reasons: BTreeMap::new(),
            build_check: compiled.build.record,
            type_checks: compiled.types.records,
            agent: semilla_core::AgentFacts {
                tree_intent: Some(self.file.clone()),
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
        text.push_str(&compiled.build.text);
        text.push_str(&compiled.types.text);
        text.push_str(&self.base_line(app));
        text.push_str(&check.text);
        Ok((text, true))
    }

    /// Saves the session with no new step, and gives the text of the reject.
    fn reject(self, app: &mut App, check: &TreeCheck, compiled: &Compiled, mut text: String) -> Result<(String, bool)> {
        let intent = quoted(&self.request.intent);
        let Compiled { build, types } = compiled;
        let head = if check.accepted && build.record.is_none() && !build.fails && !types.fails {
            format!("not stored: step {} {intent}: the build check cannot run on this machine", self.index)
        } else {
            format!("rejected: step {} {intent} is not stored", self.index)
        };
        put_line(&mut text, &head);
        text.push_str(&build.text);
        text.push_str(&types.text);
        text.push_str(&self.base_line(app));
        text.push_str(&check.text);
        let intent_cause = (!check.accepted).then_some("the check of the intent file does not give `EQUAL`");
        let causes: Vec<&str> = intent_cause.into_iter().chain(compiled.causes()).collect();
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

impl App {
    /// The check of a tree intent file on the tree before the step and the tree after it.
    fn check_tree_file(&self, file: &IntentFile, before: &str, after: &str) -> Result<TreeCheck> {
        let (old, new) = (self.tree_files(before)?, self.tree_files(after)?);
        let mapping = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: &file.text,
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
        let compiled = self.repo.has_manifest(after)?;
        let note = if compiled { NOT_CONNECTED } else { semilla_core::treeform::NO_PACKAGE };
        put_line(&mut text, &format!("  {note}"));
        if let Some(review) = (semilla_view::StoredReview { verdict: &verdict }).step_view() {
            let _ = write!(text, "\nreview view:\n{review}");
        }
        Ok(TreeCheck {
            accepted: verdict.accepted(),
            errors,
            text,
        })
    }
}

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
                semilla_report::organize::merge_kinds(group.kind, step_kind),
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
