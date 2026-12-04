//! The command `semilla tag`: stores the change set on a commit.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use semilla_core::ChangeSet;

use super::{App, CheckResult, Rejected, Session, step_problems};

/// The change set of the session and the commit that `tag` stores it on.
struct TagRun {
    commit: String,
    /// The tree of the commit.
    tree: String,
    /// The tree of the parent of the commit, if the commit has a parent.
    parent_tree: Option<String>,
    set: ChangeSet,
    /// The commit of the closed change set of the session.
    tagged: Option<String>,
    /// After a rejected step, the fix is the step with its missing parts (batch 5x, part C).
    step_fix: String,
}

impl App {
    /// Stores the change set on a commit. The last step must end at the commit tree.
    pub(crate) fn tag(&mut self, commit: &str) -> Result<String> {
        let mut run = self.tag_run(commit)?;
        run.check_tagged(self)?;
        run.check_parent(self)?;
        run.check_head(self)?;
        let (verdict, line) = run.final_check(self)?;
        run.store(self, &verdict)?;
        Ok(run.tagged_text(self, &verdict, &line))
    }

    /// The change set of the session and the commit, if no step is open and the set has a step.
    fn tag_run(&mut self, commit: &str) -> Result<TagRun> {
        let session = self.load_session()?;
        if session.open.is_some() {
            bail!("a step is still open; end it first");
        }
        let step_fix = session.step_fix();
        let rejected = session.rejected.is_some();
        let Session { changeset: set, tagged, .. } = session;
        if set.steps.is_empty() {
            if rejected {
                bail!("the change set has no step. {step_fix}, then `git commit --amend --no-edit`, then `semilla tag`.");
            }
            bail!("the change set has no step; edit the code and run `semilla step \"<intent>\"` first");
        }
        let commit = self.repo.git(&["rev-parse", commit])?;
        let tree = self.repo.commit_tree(&commit)?;
        let parent_tree = self.repo.commit_tree(&format!("{commit}^")).ok();
        Ok(TagRun {
            commit,
            tree,
            parent_tree,
            set,
            tagged,
            step_fix,
        })
    }

    /// [R146-1] The first difference of the tree `other` to the tree `last` of the last step, as
    /// a sentence, or `None` when the two trees differ only in their formatting. The test is the
    /// check of the library on the empty mapping from `last` to `other`: the result `EQUAL` is
    /// "equal", as in each step. Spaces, line breaks, and an end `,` do not count; a comment, a
    /// token, the order of items, a file that is not Rust, and a file mode count. The sentence
    /// names the first line `file "P" DIFFERS: …` of the check; there "the result" is `last`.
    pub(crate) fn tree_difference(&self, last: &str, other: &str) -> Result<Option<String>> {
        if last == other {
            return Ok(None);
        }
        let (old, new) = (self.tree_files(last)?, self.tree_files(other)?);
        let verdict = semilla_transform::Mapping {
            old: &old,
            new: &new,
            text: "",
        }
        .check();
        Ok((!verdict.accepted()).then(|| {
            let answers = verdict.answers();
            let line = answers.first().and_then(|answer| answer.lines().next()).unwrap_or(verdict.result_line());
            format!("The first difference to the tree of the last step: {line}")
        }))
    }
}

impl TagRun {
    /// B1: the change set of the session is closed (a tag of X), and `commit` is a different
    /// commit that the closed set does not describe. The commit has no step. The advice keeps
    /// the tagged commit: it never resets to the base of the closed set.
    fn check_tagged(&self, app: &mut App) -> Result<()> {
        let (commit, set) = (&self.commit, &self.set);
        let Some(tagged) = self.tagged.as_ref().filter(|tagged| *tagged != commit) else {
            return Ok(());
        };
        let difference = if self.parent_tree.as_ref() == Some(&set.base_tree) {
            match app.tree_difference(&set.head_tree, &self.tree)? {
                None => return Ok(()),
                Some(difference) => format!(" {difference}"),
            }
        } else {
            String::new()
        };
        let on_tagged = app.repo.git(&["merge-base", "--is-ancestor", tagged, commit]).is_ok() || self.parent_tree.as_ref() == Some(&set.base_tree);
        let base = if on_tagged {
            tagged.clone()
        } else {
            app.repo
                .git(&["rev-parse", &format!("{commit}^")])
                .unwrap_or_else(|_| format!("{commit}^"))
        };
        bail!(
            "commit {commit} has no step. Run `git reset --soft {base}`, then `semilla step \"<intent>\"`, then `git commit`, then `semilla tag`.{difference}"
        );
    }

    /// The change set must start at the parent commit, so that every change of the commit is
    /// inside a step.
    fn check_parent(&self, app: &App) -> Result<()> {
        if let Some(parent) = &self.parent_tree
            && *parent != self.set.base_tree
        {
            // B4: a commit between the steps. The fix is one commit on the base.
            return Err(anyhow::anyhow!(
                "the change set starts at tree {}, but the parent of {} has tree {parent}; the changes between them have no claim{}",
                self.set.base_tree,
                self.commit,
                app.squash_route(&self.set.base_tree)
            ));
        }
        Ok(())
    }

    /// The last step must end at the commit tree. A difference in formatting only is allowed
    /// (for example `cargo fmt` before the commit), and the set then ends at the commit tree. A
    /// changed comment is not formatting.
    fn check_head(&mut self, app: &mut App) -> Result<()> {
        let (commit, tree, set) = (&self.commit, &self.tree, &self.set);
        if let Some(difference) = app.tree_difference(&set.head_tree, tree)? {
            // 5y, B2 (trial 8): `git commit -am` does not add a new file. The working files
            // have the changes of the last step, and the commit does not.
            let work = app.repo.write_tree()?;
            if app.repo.commit_tree("HEAD").ok().as_deref() == Some(tree.as_str())
                && work != *tree
                && app.tree_difference(&set.head_tree, &work)?.is_none()
            {
                bail!("{}", app.missing_in_commit(tree, &set.head_tree));
            }
            // B1: the commands for an edit after the last step.
            bail!(
                "the last step ends at tree {}, but commit {commit} has tree {tree}: an edit after the last step has no step. {}, then `git commit --amend --no-edit`, then `semilla tag`. {difference}",
                set.head_tree,
                self.step_fix
            );
        }
        self.set.head_tree.clone_from(&self.tree);
        Ok(())
    }

    /// `tag` stores only a change set that `verify --final` accepts. Gives the result of the
    /// final check and its result line.
    fn final_check(&self, app: &mut App) -> Result<(CheckResult, String)> {
        let verdict = app.check(None, true)?;
        let mut line = verdict
            .text
            .lines()
            .find(|line| line.starts_with("result:"))
            .unwrap_or("result: rejected")
            .to_string();
        if verdict.report.accepted {
            return Ok((verdict, line));
        }
        // B1: a rejected final check has "result: rejected" as its first line.
        if !line.starts_with("result: rejected") {
            let rest = line.split_once(" · ").map_or_default(|(_, rest)| format!(" · {rest}"));
            line = format!("result: rejected{rest}");
        }
        // Each reason with its step (design 24.3), then the exact commands for the first
        // step with a problem (brief 5h, C3).
        let mut reasons = Vec::new();
        for step in &verdict.report.steps {
            reasons.extend(step_problems(step).into_iter().map(|problem| format!("step {}: {problem}", step.step)));
        }
        reasons.extend(verdict.report.organization.iter().cloned());
        let route = verdict
            .report
            .steps
            .iter()
            .find(|step| !step.accepted())
            .map_or_default(|step| format!("\n{}", app.fix_route(&self.set, step, true)));
        let list = reasons.iter().fold(String::new(), |mut out, r| {
            let _ = write!(out, "\n  ✗ {r}");
            out
        });
        Err(anyhow::Error::new(Rejected(format!(
            "{line}\n`tag` stores nothing: the final check rejects the change set{list}{route}"
        ))))
    }

    /// Stores the note, the session, the refs of the trees, and the report of the commit (or
    /// its job).
    fn store(&self, app: &mut App, verdict: &CheckResult) -> Result<()> {
        let (commit, set) = (&self.commit, &self.set);
        app.repo.write_note(commit, &serde_json::to_string_pretty(set)?)?;
        // B1 of batch 5j: the session jobs are done. Their result moves to the tagged commit.
        crate::background::remove_jobs(app, "session");
        let mut session = app.load_session()?;
        session.tagged = Some(commit.clone());
        app.save_session(&session)?;
        // The step refs of an older tag of the same commit do not stay.
        for old in app
            .repo
            .git(&["for-each-ref", "--format=%(refname)", &format!("refs/semilla/{commit}/")])
            .unwrap_or_default()
            .lines()
        {
            let _ = app.repo.git(&["update-ref", "-d", old]);
        }
        app.repo
            .keep_tree(&format!("refs/semilla/{commit}/base"), &set.base_tree, "semilla base")?;
        for step in &set.steps {
            app.repo.keep_tree(
                &format!("refs/semilla/{commit}/step-{}", step.index),
                &step.tree_after,
                &format!("semilla step {}", step.index),
            )?;
        }
        // The final check above ran phase 2 already (design 24.3): store it as the report of the
        // commit, so that `status` and `review` need no new run on this machine.
        let hash = crate::background::changeset_hash(set);
        if verdict.report.phase == "full" {
            let stored = crate::background::StoredReport {
                key: commit.clone(),
                tree: self.tree.clone(),
                hash,
                tools: app.tools_key(),
                report: verdict.report.clone(),
                text: verdict.text.clone(),
            };
            crate::background::store(app, &stored)?;
        } else {
            let job = crate::background::Job {
                key: commit.clone(),
                hash,
                changeset: None,
                mode: app.mode,
            };
            crate::background::enqueue(app, &job)?;
            crate::background::spawn_worker(app)?;
        }
        Ok(())
    }

    /// The text of a stored tag: the result line, the base notices, the marked lines of the
    /// build check, and the facts of the agent.
    fn tagged_text(&self, app: &mut App, verdict: &CheckResult, line: &str) -> String {
        let (commit, set) = (&self.commit, &self.set);
        let notice: String = app
            .base_notice(set, Some(commit))
            .into_iter()
            .chain(app.base_build_code_notice(set, Some(commit)))
            .fold(String::new(), |mut out, notice| {
                let _ = write!(out, "\n{notice}");
                out
            });
        // Design 53: `tag` shows each marked line of the build check that `status` shows (a step
        // with no check, a step with a target that does not build). It does not refuse the tag.
        let marks: String = semilla_core::claim::build_check_lines(&set.steps)
            .iter()
            .filter(|line| line.starts_with("! "))
            .fold(String::new(), |mut out, line| {
                let _ = write!(out, "\n{}", semilla_core::text::inline(line));
                out
            });
        format!(
            "{line}\ntagged {commit} with {} steps; the change set is closed{notice}{marks}{}",
            set.steps.len(),
            verdict.agent_lines()
        )
    }
}

impl CheckResult {
    /// Design 54.5: the count of the facts of the agent, and of the items that are not stated.
    fn agent_lines(&self) -> String {
        let verdict = self;
        let agent: usize = verdict.report.steps.iter().map(|step| step.agent_facts.len()).sum();
        let mut gaps = format!("\n{agent} fact(s) of the agent, each one checked");
        for step in verdict.report.steps.iter().filter(|step| !step.agent_facts.is_empty()) {
            let _ = write!(gaps, "\nstep {}  {}", step.step, semilla_core::text::quoted(&step.intent));
            for fact in &step.agent_facts {
                let _ = write!(gaps, "\n  {} {}", fact.mark(), fact.line());
            }
        }
        if let Some(line) = verdict.report.gap_line() {
            let _ = write!(gaps, "\n{line}");
        }
        // Design 58.8: the count of the comments of the changed items that have no edit.
        if let Some(line) = verdict.report.comment_count_line() {
            let _ = write!(gaps, "\n{line}");
        }
        gaps
    }
}
