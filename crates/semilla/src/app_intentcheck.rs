//! The command `semilla intent check`: rustc and Semilla check the intent files of a step.

use semilla_core::text::put_line;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use semilla_core::{ChangeSet, Step};

use super::App;
use crate::intentcrate::Check;
use crate::oracle::NormalOracle;

/// The result of the check of the intent files, with the files and the two trees.
struct IntentCheckView {
    files: Vec<semilla_core::IntentFile>,
    before: String,
    after: String,
    check: Check,
    rustc_errors: usize,
    semilla_errors: usize,
}

impl App {
    /// [R78.3-1] `semilla intent check [FILE]` (design 78, part C): rustc compiles the intent
    /// files against the two versions, then Semilla checks the meaning of each attribute. The
    /// result is true if no file has an error.
    pub(crate) fn intent_check(&mut self, paths: &[PathBuf], step: Option<usize>, json: bool) -> Result<(String, bool)> {
        let paths = self.intent_paths(paths)?;
        let files = self.read_intent_files(&paths)?;
        let step = self.intent_step(step)?;
        let (before, after) = (step.tree_before.clone(), step.tree_after.clone());
        let check = self.run_intent_check(&step, &files)?;
        let (rustc_errors, semilla_errors) = check.errors();
        let view = IntentCheckView {
            files,
            before,
            after,
            check,
            rustc_errors,
            semilla_errors,
        };
        if json {
            return view.json();
        }
        Ok(view.text())
    }

    /// The given paths, or else each `.rs` file of `.semilla/intent/` in the order of its path.
    fn intent_paths(&self, paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
        if !paths.is_empty() {
            return Ok(paths.to_vec());
        }
        let folder = self.repo.root.join(".semilla/intent");
        let mut found: Vec<PathBuf> = std::fs::read_dir(&folder).map_or_default(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
                .collect()
        });
        found.sort();
        if found.is_empty() {
            bail!("no intent file: give a file (`semilla intent check FILE`), or put the files in `.semilla/intent/`");
        }
        Ok(found)
    }

    /// [R107.1-1] The step of the check: a stored step keeps its list of configurations (an
    /// option of the list replaces it for this check only); the working tree against `HEAD`
    /// has the list of the options.
    fn intent_step(&self, step: Option<usize>) -> Result<Step> {
        if let Some(index) = step {
            let set = crate::configs::listed(&self.current_changeset()?);
            let step = set.steps.get(index).with_context(|| format!("the session has no step {index}"))?;
            return Ok(Step {
                build_check: None,
                ..step.clone()
            });
        }
        let (before, after) = (self.repo.commit_tree("HEAD")?, self.repo.write_tree()?);
        Ok(Step {
            index: 0,
            intent: "intent check".into(),
            claims: Vec::new(),
            tree_before: before,
            tree_after: after,
            reasons: BTreeMap::default(),
            syntax_only: false,
            build_check: None,
            agent: semilla_core::AgentFacts::default(),
            tags: Vec::new(),
            configurations: Some(self.request_list()),
        })
    }

    /// The check of the intent files against the two trees of the step.
    fn run_intent_check(&mut self, step: &Step, files: &[semilla_core::IntentFile]) -> Result<Check> {
        let sources: Vec<semilla_normal::intent::Source> = files
            .iter()
            .map(|file| semilla_normal::intent::Source {
                path: file.path.clone(),
                text: file.text.clone(),
            })
            .collect();
        // [R78.3-6] A warm check: the facades of the same two trees, no build code test.
        if let Some(check) = crate::intentcrate::check_fast(&self.repo.cache_dir(), &self.repo.root, step, &sources)? {
            return Ok(check);
        }
        let set = ChangeSet {
            base_tree: step.tree_before.clone(),
            head_tree: step.tree_after.clone(),
            steps: vec![step.clone()],
            ..Default::default()
        };
        let code = self.build_code(&set)?;
        let oracle = NormalOracle {
            repo: self.repo.clone(),
            code,
            mode: self.mode,
            log: self.config_log.clone(),
            added: std::sync::Mutex::default(),
            after_commit: false,
        };
        crate::intentcrate::check(&oracle, step, &sources)
    }
}

impl IntentCheckView {
    /// True when rustc and Semilla find no error.
    fn clean(&self) -> bool {
        self.rustc_errors == 0 && self.semilla_errors == 0
    }

    /// The JSON form of the result, and true when the files have no error.
    fn json(&self) -> Result<(String, bool)> {
        let check = &self.check;
        let clean = self.clean();
        let value = serde_json::json!({
            "ok": clean,
            "trees": {"before": self.before, "after": self.after},
            "files": self.files.iter().map(|file| &file.path).collect::<Vec<_>>(),
            "rustc": check.compiled.diagnostics,
            "semilla": check.findings,
            "claims": check.heads.iter().map(|(file, heads)| serde_json::json!({"file": file, "heads": heads})).collect::<Vec<_>>(),
            "cold": check.cold,
            "millis": {"build": crate::num::time_u64(check.build.as_millis()), "check": crate::num::time_u64(check.took.as_millis()), "second_build": check.second.map(|(time, _)| crate::num::time_u64(time.as_millis()))},
        });
        Ok((format!("{}\n", serde_json::to_string_pretty(&value)?), clean))
    }

    /// The text form of the result, and true when the files have no error.
    fn text(&self) -> (String, bool) {
        let check = &self.check;
        let mut text = String::new();
        // The text of rustc as it is (more than one line for each message).
        for diagnostic in &check.compiled.diagnostics {
            let _ = write!(text, "{}\n\n", diagnostic.rendered);
        }
        for finding in &check.findings {
            let source = self
                .files
                .iter()
                .find(|file| file.path == finding.file)
                .map_or("", |file| file.text.as_str());
            let _ = writeln!(text, "{}", crate::intentcrate::render_finding(finding, source));
        }
        put_line(&mut text, &self.summary_line());
        (text, self.clean())
    }

    /// The last line of the text: the counts, the trees, and the times of the check.
    fn summary_line(&self) -> String {
        let check = &self.check;
        let (before, after) = (&self.before, &self.after);
        let (rustc_errors, semilla_errors) = (self.rustc_errors, self.semilla_errors);
        let claims: usize = check.heads.iter().map(|(_, heads)| heads.len()).sum();
        let later = check.findings.iter().filter(|finding| !finding.error).count();
        let mark = if self.clean() { "✓" } else { "✗" };
        let cold = if check.cold { "; cold: the facades of the two trees" } else { "" };
        let build = if check.build.is_zero() {
            String::new()
        } else {
            format!("; the builds of the two trees {:.1} s", check.build.as_secs_f64())
        };
        let second = match check.second {
            Some((time, true)) => format!("; the second build of the old tree {:.1} s", time.as_secs_f64()),
            Some((time, false)) => format!("; the second build of the old tree from the cache {:.2} s", time.as_secs_f64()),
            None => String::new(),
        };
        let build = format!("{build}{second}");
        let not_yet = if later > 0 {
            format!("; {later} line(s) that the model cannot check yet")
        } else {
            String::new()
        };
        format!(
            "{mark} {claims} claim(s) in {} file(s) against the trees {} (before) and {} (after): {rustc_errors} error(s) of rustc, {semilla_errors} error(s) of Semilla{not_yet}. The check took {:.2} s{cold}{build}. The step gives the results: `semilla step \"<intent>\" --intent FILE`",
            self.files.len(),
            &before[..before.len().min(12)],
            &after[..after.len().min(12)],
            check.took.as_secs_f64()
        )
    }
}
