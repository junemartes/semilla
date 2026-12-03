//! One command for each step (design 24.3):
//! `semilla step "<intent>" [--group T] [--claim '…']… [--reason 'ANCHOR=TEXT']…`.
//!
//! "Before" is the head tree of the last step (or `HEAD` for the first step). "After" is the
//! working tree. The command derives the facts, checks the explicit claims, and stores the step
//! only when the result is accepted.

use semilla_core::text::put_line;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, Result, bail};

use crate::app::{App, Session};

#[path = "onestep_accept.rs"]
mod accept;
#[path = "onestep_end.rs"]
mod end;
#[path = "onestep_fact.rs"]
mod fact;
#[path = "onestep_reject.rs"]
mod reject;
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
    /// Each claim as `OP ANCHOR key=value …`.
    pub claims: Vec<String>,
    /// Each reason as `ANCHOR=TEXT`.
    pub reasons: Vec<String>,
    /// Each `same` fact of the agent (design 54): `rename OLD NEW`, `move FROM TO`, or
    /// `rewrite FROM => TO`.
    pub same: Vec<String>,
    /// Each `change` fact of the agent (design 54): `ITEM[,ITEM]=TEXT`.
    pub change: Vec<String>,
    /// Each intent file of the agent (design 67): the path and the text.
    pub intent_files: Vec<semilla_core::IntentFile>,
    /// Each tag of the agent (design 55.3): `PLACE[,PLACE]=NAME`.
    pub tags: Vec<String>,
    pub tree: bool,
    /// Phase 1 only; phase 2 runs in the background (B1).
    pub fast: bool,
    /// [R85.3-1] The list of the build configurations of the step (design 85): the entries of
    /// the options. Empty: the default list.
    pub configurations: Vec<String>,
    /// [R106.30-1] Print the map of pass A on the error output before the compiled check of
    /// the step (a terminal, or `--early-map`). The final text does not change.
    pub early: bool,
}

/// One more place where a `--reason` text can split into a key and a reason (design 37.6).
struct ReasonSplit {
    /// The index of the text in the request.
    text: usize,
    key: String,
    reason: String,
}

/// The keys of a fact that a reason can have.
pub(crate) fn fact_keys(fact: &semilla_core::report::Fact) -> Vec<String> {
    let mut keys = vec![fact.reason_place(), fact.part.clone()];
    keys.extend(fact.at.as_ref().map(|at| at.item.clone()));
    keys.extend(fact.reason_key.clone());
    keys.extend(fact.reason_item.clone());
    keys
}

/// The split of each `--reason` text with two `=` or more (design 37.6). The rule: the key of
/// a text is the longest key `K` that is open in the step, where the text starts with `K=`. If
/// no such key is open, the key is the text before the first `=`.
///
/// A key is open if a fact with this key got the reason of the split, or if a claim has the key
/// as its anchor. The check ran with each possible key in the reason map.
///
/// Returns the split of each text whose key is not the text before the first `=`, and true if
/// the check must run again: a split that is not the split of its text gave a reason to a fact.
fn reason_splits(
    report: &semilla_core::report::StepReport,
    claim_anchors: &[String],
    first: &[(String, String, String)],
    others: &[ReasonSplit],
) -> (BTreeMap<usize, ReasonSplit>, bool) {
    let open = |key: &str, reason: &str| {
        claim_anchors.iter().any(|anchor| anchor == key)
            || report
                .facts
                .iter()
                .any(|fact| fact.reason.as_deref() == Some(reason) && fact_keys(fact).iter().any(|found| found == key))
    };
    let mut chosen: BTreeMap<usize, ReasonSplit> = BTreeMap::new();
    let mut again = false;
    for (index, (_, first_key, first_reason)) in first.iter().enumerate() {
        // The splits of this text, the longest key first.
        let mut splits: Vec<&ReasonSplit> = others.iter().filter(|split| split.text == index).collect();
        splits.sort_by_key(|split| std::cmp::Reverse(split.key.len()));
        let fits: Vec<&ReasonSplit> = splits.into_iter().filter(|split| open(&split.key, &split.reason)).collect();
        let Some(longest) = fits.first() else { continue };
        chosen.insert(
            index,
            ReasonSplit {
                text: index,
                key: longest.key.clone(),
                reason: longest.reason.clone(),
            },
        );
        // The first split and each shorter split are not the split of the text.
        again |= fits.len() > 1 || open(first_key, first_reason);
    }
    (chosen, again)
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

impl StepRequest {
    /// The command line that runs this request again, with extra reasons.
    pub(crate) fn command(&self, extra: &[String]) -> String {
        let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let mut parts = vec!["semilla step".to_string(), quote(&self.intent)];
        if let Some(group) = &self.group {
            parts.push(format!("--group {}", quote(group)));
        }
        parts.extend(
            semilla_core::AgentFacts {
                same: self.same.clone(),
                change: self.change.clone(),
                intent: self.intent_files.clone(),
                ..Default::default()
            }
            .options(),
        );
        for tag in &self.tags {
            parts.push(format!("--tag {}", quote(tag)));
        }
        for claim in &self.claims {
            parts.push(format!("--claim {}", quote(claim)));
        }
        for reason in self.reasons.iter().chain(extra) {
            parts.push(format!("--reason {}", quote(reason)));
        }
        if self.fast {
            parts.push("--fast".into());
        }
        // [R85.3-1] The command to run again keeps the list of the options.
        parts.extend(crate::configs::command_options(&self.configurations));
        parts.join(" ")
    }
}

/// The phase 2 state of each step of `--fast` that has no final result, one line for each
/// (brief 5h, C2). With the report of a rejected step, the exact commands follow.
fn fast_step_lines(session: &Session, route: Option<String>) -> String {
    let mut text = String::new();
    for (step, state) in &session.fast_steps {
        match state {
            Some(problems) => put_line(&mut text, &format!("step {step}: phase 2 rejected: {problems}")),
            None => put_line(&mut text, &format!("step {step}: phase 2 runs (the result: `semilla status --wait`)")),
        }
    }
    match route {
        Some(route) => {
            let _ = writeln!(text, "{route}");
        }
        None => {
            if let Some(first) = session.fast_steps.iter().find(|(_, state)| state.is_some()).map(|(step, _)| *step) {
                let count = session.changeset.steps.iter().filter(|step| step.index >= first).count();
                put_line(
                    &mut text,
                    &format!("to fix step {first}: run `semilla undo` {count} time(s) (the files stay), then store each removed step again"),
                );
            }
        }
    }
    text
}

/// The text of a `calls-only` claim with the complete list of `calls`, and the entries that the
/// list adds to the written claim.
fn with_complete_calls(written: &str, complete: &[String]) -> (String, Vec<String>) {
    let mut old: Vec<String> = Vec::new();
    let mut words = split_words(written);
    words.retain(|word| match word.strip_prefix("calls=") {
        Some(value) => {
            match serde_json::from_str::<Vec<String>>(value) {
                Ok(entries) => old.extend(entries),
                Err(_) => old.extend(value.split(',').map(|part| part.trim().to_string())),
            }
            false
        }
        None => true,
    });
    let old: Vec<&str> = old.iter().map(|entry| entry.strip_suffix("::").unwrap_or(entry)).collect();
    let added = complete.iter().filter(|entry| !old.contains(&entry.as_str())).cloned().collect();
    let list = serde_json::to_string(complete).unwrap_or_default();
    // A word with the target of a path has its own quotes (design 56.1).
    let words: Vec<String> = words
        .into_iter()
        .map(|word| {
            if word.contains(char::is_whitespace) && !word.contains('"') {
                format!("\"{word}\"")
            } else {
                word
            }
        })
        .collect();
    (format!("{} calls={list}", words.join(" ")), added)
}

/// Splits a claim text into words. A word in double quotes can hold spaces. Inside a JSON list
/// or object (`calls=["core::","std::"]`), the quotes stay, so that the value parses as JSON.
///
/// The anchor of an impl item has spaces between angle brackets (`a::<T as fmt::Display>::fmt`).
/// Semilla prints this anchor with no quotes, so a claim accepts it with no quotes (batch 5w,
/// D2): a space between `<` and its `>` does not end the word. The `<` must be at the start of
/// a word, or after `::`, `=`, or a different `<`. If a `<` has no `>`, this rule does not apply.
fn split_words(text: &str) -> Vec<String> {
    split_words_with(text, true).unwrap_or_else(|| split_words_with(text, false).unwrap_or_default())
}

/// `None` if `angles` is set and an angle bracket stays open at the end of the text.
fn split_words_with(text: &str, angles: bool) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut depth = 0usize;
    let mut angle = 0usize;
    let mut skip = 0usize;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        // The target of a path (design 56.1): ` (test "list")` after a name is a part of the
        // word, with its quotes.
        if c == ' '
            && !quoted
            && !current.is_empty()
            && let Some(end) = semilla_syntax::load::target_end(&text[at..])
        {
            current.push_str(&text[at..at + end]);
            skip = at + end;
            continue;
        }
        match c {
            '[' | '{' if !quoted => {
                depth += 1;
                current.push(c);
            }
            ']' | '}' if !quoted => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            '"' => {
                quoted = !quoted;
                if depth > 0 {
                    current.push(c);
                }
            }
            '<' if angles && !quoted && (angle > 0 || current.is_empty() || current.ends_with("::") || current.ends_with('=')) => {
                angle += 1;
                current.push(c);
            }
            '>' if angle > 0 && !quoted && !current.ends_with('-') => {
                angle -= 1;
                current.push(c);
            }
            c if c.is_whitespace() && !quoted && angle == 0 => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if angle > 0 {
        return None;
    }
    if !current.is_empty() {
        words.push(current);
    }
    Some(words)
}

/// A position `FILE.rs:LINE[:COLUMN]`, or `None`.
fn position(text: &str) -> Option<(String, usize, Option<usize>)> {
    let (head, last) = text.rsplit_once(':')?;
    let last: usize = last.parse().ok()?;
    if head.as_bytes().ends_with(b".rs") {
        return Some((head.to_string(), last, None));
    }
    let (file, line) = head.rsplit_once(':')?;
    let line: usize = line.parse().ok()?;
    file.as_bytes().ends_with(b".rs").then(|| (file.to_string(), line, Some(last)))
}

/// [R96.8-1] The build check of the new tree that runs at the start of a step. The end of the
/// value waits for the task: no build runs after the command.
struct EarlyTask(Option<std::thread::JoinHandle<crate::buildcheck::EarlyCheck>>);

impl EarlyTask {
    fn start(inputs: Option<(crate::git::Repo, String)>) -> EarlyTask {
        EarlyTask(inputs.map(|(repo, tree)| std::thread::spawn(move || crate::buildcheck::EarlyCheck::run(&repo, &tree))))
    }

    /// The result of the task, or `None` (no task).
    fn take(&mut self) -> Option<crate::buildcheck::EarlyCheck> {
        self.0.take().and_then(|handle| handle.join().ok())
    }
}

impl Drop for EarlyTask {
    fn drop(&mut self) {
        let _ = self.take();
    }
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
    /// Resolves an anchor: an item path, or a position `FILE:LINE[:COLUMN]` in the working tree.
    /// A position of a claim on existing code (a rename, a move) is in the "before" tree.
    fn resolve_anchor(&mut self, text: &str, before: bool) -> Result<String> {
        match position(text) {
            Some((file, line, column)) => self.anchor_up(&file, line, column, before, 0),
            None => Ok(text.to_string()),
        }
    }

    /// [R106.30-1] The map of pass A of the open step (no compiled code): the entries with their
    /// owners, the statements with their places, and the remaining diff, each compare result
    /// "pending". The text says that it is not final. The store does not keep it.
    fn early_map(&mut self, index: usize) -> Result<String> {
        let saved = self.no_bodies;
        self.no_bodies = true;
        let result = self.check(Some(index), false);
        self.no_bodies = saved;
        let report = result?.report.steps.first().cloned().unwrap_or_default();
        let body = semilla_verify::views::text_report_with(std::slice::from_ref(&report), false);
        let explained = semilla_core::explain::explain(&report);
        Ok(format!(
            "pass A: the map; the compiled check runs (this text is not final: the final text of the step follows)\n{}\n{}\npass A: end of the map\n",
            body.lines().skip(1).collect::<Vec<_>>().join("\n"),
            semilla_core::explain::remaining_line(&report, &explained)
        ))
    }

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
    use super::split_words;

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

    #[test]
    fn a_claim_accepts_each_anchor_that_semilla_prints() {
        // Batch 5w, D2: the anchor of an impl item has spaces between angle brackets.
        let words = split_words("tested-by humantime::duration::<FormattedDuration as fmt::Display>::fmt test=t_fmt");
        assert_eq!(
            words,
            ["tested-by", "humantime::duration::<FormattedDuration as fmt::Display>::fmt", "test=t_fmt"]
        );
        assert_eq!(
            split_words("no-panic <Unit as FromStr>::from_str/S0/arm[1].pat"),
            ["no-panic", "<Unit as FromStr>::from_str/S0/arm[1].pat"]
        );
        assert_eq!(
            split_words("calls-only a::<W<T> as From<Vec<T>>>::from calls=[\"core::\",\"std::\"]"),
            ["calls-only", "a::<W<T> as From<Vec<T>>>::from", "calls=[\"core::\",\"std::\"]"]
        );
        assert_eq!(
            split_words("tested-by a::f test=<T as Checks>::t_f"),
            ["tested-by", "a::f", "test=<T as Checks>::t_f"]
        );
        // The quotes work as before.
        assert_eq!(split_words("no-panic \"a::<T as B>::f\""), ["no-panic", "a::<T as B>::f"]);
        // The target of a path is a part of the word (design 56.1).
        assert_eq!(
            split_words("pure depot (test \"list\")::first note=x"),
            ["pure", "depot (test \"list\")::first", "note=x"]
        );
        assert_eq!(
            split_words("move-item a::f to=depot (bin \"depot\")::f"),
            ["move-item", "a::f", "to=depot (bin \"depot\")::f"]
        );
        // A text in parentheses that is not a target ends the word.
        assert_eq!(split_words("pure depot (test list)::first"), ["pure", "depot", "(test", "list)::first"]);
        assert_eq!(split_words("pure depot (lib \"x\")::f"), ["pure", "depot", "(lib", "x)::f"]);
        // A `<` with no `>` does not join the words.
        assert_eq!(split_words("pure a::<T as B key=1"), ["pure", "a::<T", "as", "B", "key=1"]);
        // A `<` in the middle of a word is not the start of an impl anchor.
        assert_eq!(split_words("pure a::f note=x<y z"), ["pure", "a::f", "note=x<y", "z"]);
    }
}

#[cfg(test)]
mod reason_tests {
    use super::*;
    use semilla_core::report::{Fact, StepReport};

    fn fact(part: &str, reason: Option<&str>) -> Fact {
        Fact {
            id: "f1".into(),
            part: part.into(),
            spotlight: true,
            reason: reason.map(str::to_string),
            ..Fact::default()
        }
    }

    #[test]
    fn the_longest_open_key_is_the_key_of_a_reason_text() {
        // Design 37.6. The text `a=b=c` can have the key `a` or the key `a=b`.
        let first = vec![("a=b=c".to_string(), "a".to_string(), "b=c".to_string())];
        let others = vec![ReasonSplit {
            text: 0,
            key: "a=b".into(),
            reason: "c".into(),
        }];
        // Only `a` is open: the first `=` splits the text, and no check runs again.
        let report = StepReport {
            facts: vec![fact("a", Some("b=c")), fact("z", None)],
            ..StepReport::default()
        };
        let (chosen, again) = reason_splits(&report, &[], &first, &others);
        assert!(chosen.is_empty() && !again);
        // Only `a=b` is open: it is the key, and the result is already the result of this key.
        let report = StepReport {
            facts: vec![fact("a=b", Some("c"))],
            ..StepReport::default()
        };
        let (chosen, again) = reason_splits(&report, &[], &first, &others);
        assert!(chosen[&0].key == "a=b" && chosen[&0].reason == "c" && !again);
        // The two keys are open: the longest key is the key. The fact `a` got a reason that is
        // not its reason, so the check runs again.
        let report = StepReport {
            facts: vec![fact("a", Some("b=c")), fact("a=b", Some("c"))],
            ..StepReport::default()
        };
        let (chosen, again) = reason_splits(&report, &[], &first, &others);
        assert!(chosen[&0].key == "a=b" && again);
        // No key is open: the first `=` splits the text.
        let report = StepReport {
            facts: vec![fact("z", None)],
            ..StepReport::default()
        };
        let (chosen, again) = reason_splits(&report, &[], &first, &others);
        assert!(chosen.is_empty() && !again);
        // A fact with the same reason text and a different key does not make a key open.
        let report = StepReport {
            facts: vec![fact("z", Some("c"))],
            ..StepReport::default()
        };
        let (chosen, again) = reason_splits(&report, &[], &first, &others);
        assert!(chosen.is_empty() && !again);
        // The anchor of a claim is a key too.
        let (chosen, _) = reason_splits(&report, &["a=b".to_string()], &first, &others);
        assert_eq!(chosen[&0].key, "a=b");
    }
}
