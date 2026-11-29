//! One command for each step (design 24.3):
//! `semilla step "<intent>" [--group T] [--claim '…']… [--reason 'ANCHOR=TEXT']…`.
//!
//! "Before" is the head tree of the last step (or `HEAD` for the first step). "After" is the
//! working tree. The command derives the facts, checks the explicit claims, and stores the step
//! only when the result is accepted.

use semilla_core::text::put_line;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{Context, Result, bail};
use semilla_core::{Anchor, Claim, GroupKind};

use crate::app::{App, OpenStep, Session};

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
    let kind_of = |fact: &semilla_core::report::Fact| fact.kind().filter(|kind| *kind != semilla_core::report::BUILD_CODE_KIND);
    let open_kinds: Vec<&str> = report
        .facts
        .iter()
        .filter(|f| f.spotlight && f.reason.is_none())
        .filter_map(kind_of)
        .collect();
    for fact in report.facts.iter().filter(|f| f.spotlight && f.reason.is_none()) {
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

    /// The work of [`App::step_once`].
    fn step_once_with(&mut self, request: &StepRequest) -> Result<(String, bool)> {
        if request.intent.trim().is_empty() {
            bail!("the intent has no text. The reviewer reads the intent: say what the step does, for example `semilla step \"rename the field\"`");
        }
        let start_span = semilla_core::tasks::span("the start of the step command");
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
        drop(start_span);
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
        if before == tree {
            bail!("the working tree has no change since the last step (tree {tree}); edit the code first");
        }
        // The form of each fact of the agent (design 54). The check of the facts comes later.
        let agent = semilla_core::AgentFacts {
            same: request.same.clone(),
            change: request.change.clone(),
            intent: request.intent_files.clone(),
            ..Default::default()
        };
        if let Err(message) = semilla_verify::agent::check_form(&agent) {
            bail!("{message}");
        }
        // The form of each tag (design 55.3). The check of the positions comes with the facts.
        for tag in &request.tags {
            if let Err(message) = semilla_core::report::parse_tag(tag) {
                bail!("`--tag '{tag}'`: {message}");
            }
        }

        // The claims and the reasons.
        let mut claims = Vec::new();
        let mut claim_texts: Vec<(String, String)> = Vec::new();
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
        for (offset, text) in request.claims.iter().enumerate() {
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
            claim_texts.push((format!("c{}", highest + offset + 1), text.clone()));
            claims.push(Claim {
                id: format!("c{}", highest + offset + 1),
                op: op.clone(),
                at,
                args,
            });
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
        // A key can have a `=` (a manifest key with a `cfg(…)` condition), and a reason can
        // have one too. So a text with two `=` or more has more than one possible key (design
        // 37.6). The check runs with each possible key. Then the facts tell which key is open,
        // and the longest open key is the key of the text (`reason_splits`).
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
        for split in &other_splits {
            reasons.entry(split.key.clone()).or_insert_with(|| split.reason.clone());
        }

        // B1: phase 2 runs in the command, so the result is final: phase 2 can reject a step (an
        // indirect change with no known cause). With `--fast`, phase 2 runs now only when a
        // property claim needs it. [R106.19-3] A candidate pair of the matcher needs no phase 2:
        // the pairs of pass A come from the syntax, and pass B only labels them.
        let property = claims
            .iter()
            .find(|c| semilla_core::ops::op(&c.op).is_some_and(|i| i.kind == semilla_core::OpKind::Property))
            .map(|c| c.op.clone());
        // Design 83: each step builds the two trees and has their MIR (the compiled check: the
        // build, the MIR compare, a compare result on each fact).
        let full = !request.fast || property.is_some();
        let index = session.changeset.steps.len();
        let claim_count = claims.len();
        let claim_anchors: Vec<String> = claims
            .iter()
            .filter_map(|claim| claim.at.as_ref().map(std::string::ToString::to_string))
            .collect();
        session.open = Some(OpenStep {
            intent: request.intent.clone(),
            tree_before: before.clone(),
            claims,
            reasons,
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
        // [R96.8-1] A step with no compiled build always runs the build check with its own
        // `cargo check` (design 53), and the check of the step does not read it: it starts now.
        let mut early = EarlyTask::start((!full).then(|| (self.repo.clone(), tree.clone())));
        // [R106.30-1] Pass A first: its map goes to the error output before the build of the
        // compiled code. An error of pass A stops nothing: the check of the step gives it.
        if full
            && request.early
            && !no_bodies
            && let Ok(text) = self.early_map(index)
        {
            use std::io::Write as _;
            let mut out = std::io::stderr().lock();
            let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        }
        let check_span = semilla_core::tasks::span("the check of the step");
        let mut result = self.check(Some(index), false);
        drop(check_span);
        // [R99.7-1] The end of the step command (the build check, the text, the stored step) is
        // on the time line (design 99).
        let _end_span = semilla_core::tasks::span("the end of the step command");
        // The key of each `--reason` text with two `=` or more (design 37.6).
        if !other_splits.is_empty()
            && let Ok(found) = &result
        {
            let report = found.report.steps.first().cloned().unwrap_or_default();
            let (chosen, again) = reason_splits(&report, &claim_anchors, &reason_keys, &other_splits);
            let mut reasons = BTreeMap::new();
            for (index, (_, key, reason)) in reason_keys.iter_mut().enumerate() {
                if let Some(split) = chosen.get(&index) {
                    (*key, *reason) = (split.key.clone(), split.reason.clone());
                }
                reasons.insert(key.clone(), reason.clone());
            }
            // The stored step has only the key of each text.
            let mut session = self.load_session()?;
            if let Some(open) = session.open.as_mut() {
                open.reasons = reasons;
            }
            self.save_session(&session)?;
            if again {
                // A key that is not the key of its text gave a reason to a fact: the result
                // is not the result of the final keys. The check runs again.
                self.no_bodies = no_bodies || !full;
                result = self.check(Some(index), false);
            }
        }
        self.no_bodies = no_bodies;
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                // A step that stops with an error starts nothing too (batch 5n, A6): the tagged
                // change set stays as it was.
                let mut restore = if closed.is_some() { previous.clone() } else { saved.clone() };
                restore.open = None;
                self.save_session(&restore)?;
                return Err(error);
            }
        };
        let report = result.report.steps.first().cloned().unwrap_or_default();
        // R76.1-1: the step that the check used (the open step of the session), for the record
        // of the printed text and for the full-text commands after a rejected step.
        let checked = self
            .current_changeset()
            .ok()
            .and_then(|set| set.steps.last().cloned())
            .filter(|step| step.index == index);
        // Design 55.3: a line number of a tag after the last line of its file is an error of
        // the form of the command, as a tag with no name.
        if let Some(error) = report.tags.iter().filter(|tag| tag.form).find_map(|tag| tag.error.clone()) {
            let mut restore = if closed.is_some() { previous.clone() } else { saved.clone() };
            restore.open = None;
            self.save_session(&restore)?;
            bail!("{error}");
        }
        let accepted = report.accepted();
        // Design 53: the build check of the new tree, after the syntax phase. It runs also for a
        // step that the syntax phase does not accept, so that one result shows each cause. The
        // result of a tree that builds is in the cache: the next command does not build again.
        // Rule 9: a compiled check of this command that does not accept the step built the new
        // tree, or it has a different cause for the reject. No second build runs.
        let build = if !request.fast && !accepted {
            None
        } else {
            Some(self.build_check_with(&before, &tree, early.take()))
        };
        let (build_record, build_lines, build_stop) = match build {
            None => (None, Vec::new(), None),
            Some(crate::buildcheck::Outcome::Stored { record, lines }) => (Some(record), lines, None),
            Some(crate::buildcheck::Outcome::Fails { text, .. }) => (None, Vec::new(), Some((true, text))),
            Some(crate::buildcheck::Outcome::CannotRun { text }) => (None, Vec::new(), Some((false, text))),
        };
        // A rejected step prints the full text of each failed claim in its first lines. The claim
        // list then has only the status and a short cause (brief 5g, item 4).
        let body = semilla_verify::views::text_report_with(std::slice::from_ref(&report), !accepted);
        let body = body.lines().skip(1).collect::<Vec<_>>().join("\n");
        // Design 54.4: a rejected step is not stored, so `semilla fact` has no step for the
        // gaps. The line gives the options for the command of the step.
        let body = if accepted {
            body
        } else {
            body.lines()
                .map(|line| match line.trim_start().strip_prefix(semilla_core::report::GAP_COMMAND) {
                    Some(rest) => format!(
                        "  {} {}",
                        semilla_core::report::GAP_OPTIONS,
                        rest.split_once(' ').map_or_default(|(_, options)| options)
                    ),
                    None => line.to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut text = String::new();
        if let Some(commit) = &closed {
            put_line(
                &mut text,
                &format!("the change set of {commit} is tagged and closed; a new change set starts at HEAD"),
            );
        }
        // A reason that no fact and no claim uses (brief 5f, A4): a partial or wrong anchor. The
        // step tells it, and the command to run again omits it.
        let unused: Vec<&(String, String, String)> = reason_keys
            .iter()
            // Design 37.19: a kind reason is in use only if it covers a spotlight.
            .filter(|(_, key, reason)| {
                if key.starts_with(semilla_core::report::KIND_KEY) {
                    !report.facts.iter().any(|fact| fact.reason_key.as_ref() == Some(key))
                } else {
                    !report.facts.iter().any(|fact| fact.reason.as_ref() == Some(reason)) && !claim_anchors.contains(key)
                }
            })
            .collect();
        // The unused keys that are a module path or a crate name.
        let mut wide_keys: BTreeMap<String, &str> = BTreeMap::new();
        if !unused.is_empty()
            && let Ok(after_ws) = self.workspace(&tree)
        {
            for (_, key, _) in &unused {
                if after_ws.crates.iter().any(|found| found.name == *key) {
                    wide_keys.insert(key.clone(), "crate");
                } else if after_ws.items.get(key).is_some_and(|item| item.kind == semilla_syntax::ItemKind::Mod) {
                    wide_keys.insert(key.clone(), "module");
                }
            }
        }
        // A key that is the name of a body, not the anchor of its fact (batch 5l, B3): the
        // message gives the key of the fact.
        let unused_line = |key: &String| -> String {
            let keys: Vec<String> = report
                .facts
                .iter()
                .filter(|fact| fact.spotlight_why.is_some() && fact.affected.contains(key))
                .map(|fact| {
                    format!(
                        "`{}`",
                        fact.at.as_ref().map_or_else(|| fact.part.clone(), std::string::ToString::to_string)
                    )
                })
                .collect();
            // Batch 5y, B3: a key that is the file of a fact, or the text of a fact. A message
            // prints these texts, so the message gives the keys that the next call accepts.
            let file_keys: Vec<String> = report
                .facts
                .iter()
                .filter(|fact| fact.spotlight && fact.reason.is_none())
                .filter(|fact| {
                    fact.description == *key
                        || (fact.at.is_none()
                            && fact
                                .part
                                .strip_prefix(key.as_str())
                                .is_some_and(|rest| rest.starts_with(':') && rest.len() > 1))
                })
                .map(|fact| format!("`{}`", fact.reason_place()))
                .collect();
            let hint = if !keys.is_empty() {
                format!(
                    ". `{key}` is a body of a fact with a spotlight: the key of the reason is {}",
                    keys.join(", ")
                )
            } else if !file_keys.is_empty() {
                format!(
                    ". `{key}` is not the key of a reason. Each fact has its own key: {}",
                    file_keys.join(", ")
                )
            } else if let Some(kind) = key.strip_prefix(semilla_core::report::KIND_KEY) {
                // Design 37.19: a kind reason for a kind with no open spotlight in this step.
                if kind == semilla_core::report::BUILD_CODE_KIND {
                    ". A kind reason does not cover build code: each changed file of build code needs its own reason".to_string()
                } else if semilla_core::report::SPOTLIGHT_KINDS.iter().any(|(name, _)| *name == kind) {
                    format!(". No open spotlight of this step has the kind `{kind}`")
                } else {
                    format!(". `{kind}` is not the name of a kind. The kinds: {}", semilla_core::report::kind_names())
                }
            } else if let Some(kind) = wide_keys.get(key) {
                // Batch 5x, part D: a module path and a crate name are not a key of a reason.
                format!(
                    ". `{key}` is a {kind}, and a {kind} is not a valid key of a reason. A key is the path of an item (a function, a method, a constant, a static, a type, a trait), the exact key of a spotlight, or a file key (`path/to/file:`)"
                )
            } else {
                String::new()
            };
            format!("  ! the reason for `{key}` belongs to no fact of this step; Semilla does not use it{hint}")
        };
        // The first step of a change set states its base commit after the result line (design
        // 25.2). A change set with no step: its base commit is HEAD.
        let base_line = if index == 0 {
            self.base_notice(&semilla_core::ChangeSet::default(), None)
                .map_or_default(|notice| format!("{notice}\n"))
        } else {
            String::new()
        };
        // A build with a limit of the sandbox missing (design 27), and a file of the records
        // folder that is not a record (design 28.8): each result says so.
        let sandbox_line: String = crate::oracle::build_warnings().iter().fold(String::new(), |mut out, warning| {
            let _ = writeln!(out, "  ! {warning}");
            out
        });
        // The lines of the step outside its report, each with no cut (R76.1-1): the record of
        // the printed text keeps them for `semilla expand --step S`.
        let mut outside: Vec<String> = Vec::new();
        // Build code that the change set changes (design 28): the step that changes it has the
        // full line, and each later step has the short form.
        outside.extend(
            result
                .report
                .build_code
                .as_ref()
                .and_then(|note| note.step_line_with(index, semilla_normal::sandbox::missing().map(|missing| missing.state()).as_deref()))
                .map(|line| format!("  {line}")),
        );
        // A configuration of the default list with no check in this step (batch 5s, B1): one
        // line. A step with a check in each configuration has no line.
        // [R85.4-3] A step with a list that is not the full list (design 85) has the line of
        // the checked configurations too.
        outside.extend(
            result
                .report
                .configs
                .iter()
                .filter(|note| note.partial)
                .map(|note| format!("  {}", note.checked_line())),
        );
        outside.extend(
            result
                .report
                .configs
                .iter()
                .flat_map(|note| note.gap_lines(1).into_iter().chain(note.feature_line()))
                .map(|line| format!("  {line}")),
        );
        // A configuration that Semilla added for a joint state of this step (batch 5u, part C): one line.
        outside.extend(
            result
                .report
                .configs
                .iter()
                .filter_map(semilla_core::report::ConfigNote::added_line)
                .map(|line| format!("  {line}")),
        );
        // R76.1-1: a cut line names the command of the full text of the step.
        let step_command = semilla_core::budget::step_text_command(index);
        let sandbox_line = format!(
            "{sandbox_line}{}",
            outside.iter().fold(String::new(), |mut out, line| {
                let _ = writeln!(out, "{}", semilla_verify::views::fit_line(line, &step_command));
                out
            })
        );
        // R76.1-1: the record of the printed text of the step, stored or rejected.
        if let Some(step) = &checked {
            self.store_printed(step, &report, &outside);
        }
        if !accepted || build_stop.is_some() {
            // Nothing is stored. The reasons first, then the command to run again.
            let mut restore = saved;
            restore.open = None;
            if closed.is_some() {
                // The tagged change set stays as it was: a rejected step starts nothing.
                restore = previous;
                restore.open = None;
            }
            self.save_session(&restore)?;
            // Design 53: a check that cannot run is not a result of the code. The first line
            // does not say "rejected" if this is the only cause.
            if accepted && matches!(build_stop, Some((false, _))) {
                put_line(
                    &mut text,
                    &format!(
                        "not stored: step {index} {}: the build check cannot run on this machine",
                        semilla_core::text::quoted(&request.intent)
                    ),
                );
            } else {
                put_line(
                    &mut text,
                    &format!("rejected: step {index} {} is not stored", semilla_core::text::quoted(&request.intent)),
                );
            }
            // The errors of the compiler come before the facts of the syntax phase. A check
            // with a good result has its line too: the build is not the cause of the reject.
            if let Some((_, stop)) = &build_stop {
                text.push_str(stop);
            }
            for line in &build_lines {
                put_line(&mut text, line);
            }
            text.push_str(&base_line);
            text.push_str(&sandbox_line);
            if closed.is_none() {
                for earlier in restore.fast_steps.keys().copied().collect::<Vec<_>>() {
                    match background
                        .as_ref()
                        .and_then(|stored| stored.report.steps.iter().find(|step| step.step == earlier))
                    {
                        Some(step) if !step.accepted() => {
                            restore.fast_steps.insert(earlier, Some(crate::app::step_problems(step).join("; ")));
                        }
                        Some(_) => {
                            restore.fast_steps.remove(&earlier);
                        }
                        None => {}
                    }
                }
                self.save_session(&restore)?;
                text.push_str(&fast_step_lines(&restore, None));
            }
            for (_, key, _) in &unused {
                put_line(&mut text, &unused_line(key));
            }
            // The command to run again (M3): with the missing reasons, and without the false
            // claims. A cause that only a code change can fix omits it.
            let mut corrected = request.clone();
            corrected.reasons.retain(|reason| !unused.iter().any(|(text, _, _)| text == reason));
            let missing = missing_reasons(&report);
            let mut blocked = Vec::new();
            // The `calls-only` claims that the command changes: the claim, and the new entries.
            let mut widened: Vec<(String, Vec<String>)> = Vec::new();
            for claim in report.claims.iter().filter(|c| !c.status.is_verified()) {
                let written = claim_texts.iter().find(|(id, _)| *id == claim.claim).map(|(_, text)| text.clone());
                let label = written.as_ref().map_or_default(|w| format!(" (`{w}`)"));
                put_line(
                    &mut text,
                    &format!(
                        "  ✗ claim {}{label} is {}{}",
                        claim.claim,
                        claim.status.text(),
                        claim.hint.as_ref().map_or_default(|h| format!("; {h}"))
                    ),
                );
                match written {
                    // A `calls-only` claim with missing entries: the command has the claim with
                    // the complete list (design 26.3). This changes the claim, and the text says so.
                    Some(written) if !claim.complete_calls.is_empty() => {
                        let (text, added) = with_complete_calls(&written, &claim.complete_calls);
                        for slot in corrected.claims.iter_mut().filter(|c| **c == written) {
                            slot.clone_from(&text);
                        }
                        widened.push((claim.claim.clone(), added));
                    }
                    Some(written) => corrected.claims.retain(|c| *c != written),
                    None => blocked.push(format!("claim {}", claim.claim)),
                }
            }
            // Design 54: a fact of the agent that is false. The body below shows the cause. The
            // command to run again omits the fact: the gap list then names its items.
            let false_facts: Vec<&semilla_core::AgentFact> = report.agent_facts.iter().filter(|fact| !fact.holds).collect();
            // [R102.9-3] A false fact of an intent file: the option is not in the command (D9).
            let from_file = |fact: &&semilla_core::AgentFact| {
                !fact
                    .options
                    .iter()
                    .any(|option| request.same.contains(option) || request.change.contains(option))
            };
            let intent_only = !request.intent_files.is_empty()
                && (report.intent_claims.iter().any(semilla_core::IntentClaim::blocks) || false_facts.iter().any(from_file))
                && false_facts.iter().all(from_file);
            for fact in &false_facts {
                put_line(
                    &mut text,
                    &format!(
                        "  ✗ fact {} of the agent is false: `--{} '{}'`",
                        fact.id,
                        fact.kind,
                        fact.options.join("', '")
                    ),
                );
                corrected.same.retain(|option| fact.kind != "same" || !fact.options.contains(option));
                corrected.change.retain(|option| fact.kind != "change" || !fact.options.contains(option));
            }
            // Design 67: a false claim or an error of an intent file. The section "intent"
            // below shows the input or the error. The claim or the code must change.
            for claim in report.intent_claims.iter().filter(|claim| claim.blocks()) {
                put_line(&mut text, &format!("  ✗ the intent claim {}", claim.line()));
                blocked.push(format!(
                    "the intent claim {} is {}: correct the claim or the code",
                    claim.id,
                    claim.result.word()
                ));
            }
            // Design 55.3: a tag with a position that has no edit. The body below shows the
            // cause. The command to run again omits the tag: a tag changes no fact.
            let bad_tags: Vec<&semilla_core::report::Tag> = report.tags.iter().filter(|tag| tag.error.is_some()).collect();
            for (tag, option) in report.tags.iter().zip(&request.tags).filter(|(tag, _)| tag.error.is_some()) {
                put_line(
                    &mut text,
                    &format!("  ✗ tag `{}` has a position with no edit: `--tag '{option}'`", tag.name),
                );
                corrected.tags.retain(|other| other != option);
            }
            if !bad_tags.is_empty() {
                put_line(
                    &mut text,
                    "correct the positions of the tag and run the step again. Or run the step without the tag (the command below): a tag changes no fact, no gap, and no result.",
                );
            }
            for error in &report.errors {
                // The body below shows each error one time. The top summary does not repeat it
                // (Part B item 4 of batch 5j).
                blocked.push(error.clone());
            }
            for uncovered in &report.uncovered {
                put_line(&mut text, &format!("  ✗ internal: no fact for {}", uncovered.description));
                blocked.push(uncovered.description.clone());
            }
            // C3: the facts first, and the command to run again on the last line.
            text.push('\n');
            text.push_str(&body);
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let mut again = None;
            let only_intent = intent_only
                && blocked.iter().all(|cause| cause.starts_with("the intent claim "))
                && build_stop.is_none()
                && report.errors.is_empty()
                && report.uncovered.is_empty();
            if only_intent {
                // [R102.9-3] An error of the intent file only (D9): the last line names the file and
                // the command to run again with it.
                let files: Vec<String> = request.intent_files.iter().map(|file| format!("`{}`", file.path)).collect();
                let first = request.intent_files.first().map_or_default(|file| file.path.clone());
                let command = corrected.command(&missing);
                put_line(
                    &mut text,
                    &format!(
                        "correct the intent file {} (each error and each false statement is above; `semilla intent check {first}` checks the references and the types), then run: {command}",
                        files.join(", ")
                    ),
                );
                again = Some(command);
            } else if let (Some((fails, _)), true) = (&build_stop, blocked.is_empty()) {
                // Design 53: the way out. The command has each missing reason, as the command to
                // run again. Design 83: no option turns the build check off.
                let first = if *fails {
                    "the code after the step does not build: correct the code"
                } else {
                    "correct the environment (the cause is above)"
                };
                put_line(&mut text, &format!("{first}, then run: {}", corrected.command(&missing)));
            } else if blocked.is_empty() {
                let what = match (corrected.claims.len() < request.claims.len(), !widened.is_empty()) {
                    (true, true) => " (without the claim that failed, and with the complete list of `calls`)",
                    (true, false) => " (without the claim that failed)",
                    (false, true) => " (with the complete list of `calls`)",
                    (false, false) => "",
                };
                if !false_facts.is_empty() {
                    put_line(
                        &mut text,
                        "correct each false fact and run the step again. Or run the step with no false fact: Semilla then shows the edits of its items as facts, and the gap list names the items that can change the behavior.",
                    );
                }
                let what = match (what, false_facts.is_empty()) {
                    (what, true) => what.to_string(),
                    ("", false) => " (without the false fact)".to_string(),
                    (what, false) => format!("{}, and without the false fact)", what.trim_end_matches(')')),
                };
                for (claim, added) in &widened {
                    let entries: Vec<String> = added.iter().map(|entry| format!("`{entry}`")).collect();
                    let _ = writeln!(
                        text,
                        "the command below changes the claim {claim}: it adds {} to `calls`. Use it only if the function must make these calls. If not, change the code.",
                        entries.join(", ")
                    );
                }
                put_line(&mut text, &format!("run again{what}: {}", corrected.command(&missing)));
                again = Some(corrected.command(&missing));
            } else if blocked.iter().any(|error| error.contains(semilla_normal::cargo::MISSING_DEPENDENCY)) {
                text.push_str("a code change is not necessary: run `cargo fetch` in the repository, then run the step again\n");
            } else {
                text.push_str("no command can succeed without a code change: fix the cause, then run the step again\n");
            }
            // `tag` and `status` say this cause, and not "run `semilla step`" (batch 5x, part C).
            let failed = report.claims.iter().filter(|c| !c.status.is_verified()).count();
            // [R106.4-3] An open spotlight is a proposal, not a cause of the reject.
            let mut causes = Vec::new();
            if failed > 0 {
                causes.push(format!("{failed} claim{} not verified", if failed == 1 { "" } else { "s" }));
            }
            if !false_facts.is_empty() {
                causes.push(format!(
                    "{} false fact{} of the agent",
                    false_facts.len(),
                    if false_facts.len() == 1 { "" } else { "s" }
                ));
            }
            if let Some(error) = blocked.iter().find(|error| !error.starts_with("claim ")) {
                causes.push(error.lines().next().unwrap_or("").chars().take(200).collect());
            }
            match &build_stop {
                Some((true, _)) => causes.push("the build check fails: the code after the step does not build".to_string()),
                Some((false, _)) => causes.push("the build check cannot run on this machine".to_string()),
                None => {}
            }
            if causes.is_empty() {
                causes.push("the result of the step says the cause".to_string());
            }
            restore.rejected = Some(crate::app::RejectedStep {
                intent: request.intent.clone(),
                cause: causes.join("; "),
                command: again,
                step: checked.clone(),
            });
            self.save_session(&restore)?;
            return Ok((text, false));
        }
        // Accepted: store the step and its group. The record keeps the result of the build check.
        let mut session = self.load_session()?;
        if let Some(open) = session.open.as_mut() {
            open.build_check = build_record;
        }
        self.save_session(&session)?;
        let stored = self.step_end_with(false)?;
        // Design 67, part D: the stored step keeps the hash of each body that its claims read.
        if !report.intent_claims.is_empty() {
            let mut session = self.load_session()?;
            if let Some(step) = session.changeset.steps.get_mut(index) {
                step.agent.intent_reads = crate::app::intent_reads(&report);
                // R76.1-1: the key of the record of the printed text is the stored step.
                self.store_printed(step, &report, &outside);
            }
            self.save_session(&session)?;
        }
        let title = request.group.clone().unwrap_or_else(|| request.intent.clone());
        let mut session = self.load_session()?;
        // The kind comes from the facts and the compare results (phase 2). In phase 1 a compare
        // result is pending, so the kind is `change`, and the review computes it again from the
        // full report.
        let step_kind = semilla_verify::organize::derived_kind(&[&report]).unwrap_or(GroupKind::Change);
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
        session.last_claim = highest + claim_count;
        self.save_session(&session)?;
        self.group_set(&id, kind, &title, &why, steps)?;
        // The background check gets the change set with the group of the step, so that the stored
        // result agrees with the session of the next command.
        let stored_set = self.load_session()?.changeset;
        // Design 37.21: a change set of one step has its full result in this process. The step
        // stores it, so the background check and `semilla review` do not check the step again.
        // A failure here is not a failure of the step: the background check does the work.
        // [R77.3-3] A full compiled step stores the result of its change set also with more
        // than one step: `semilla status --verbose` then shows the result of this check (the
        // budgets in solver steps give the same result in each check, R77.2-1), and no
        // background worker starts. Only a step that stores no result queues the check. A change
        // set with a step of `--fast` keeps the background check (the earlier rule): the state of
        // that step comes from the background result (D7).
        let fast_steps = self.load_session().map_or(true, |session| !session.fast_steps.is_empty());
        // [R96.9-1] The store write of the result comes after the output (design 96): the caller
        // runs `finish_deferred` after it prints the text. The text does not read the result.
        if full && !self.no_bodies && (stored_set.steps.len() == 1 || !fast_steps) {
            self.deferred = Some(stored_set);
        } else {
            self.queue_session(&stored_set)?;
        }
        // B4: a commit between the steps makes `tag` fail. Say it now, with the fix.
        if index > 0 {
            let head = self.repo.commit_tree("HEAD").unwrap_or_default();
            if head != session.changeset.base_tree {
                let route = match self.base_commit(&session.changeset.base_tree) {
                    Some(base) => format!("; before `semilla tag`, run `git reset --soft {base}` and make one commit"),
                    None => String::new(),
                };
                put_line(
                    &mut text,
                    &format!("note: HEAD moved since the change set began (do not commit between steps){route}"),
                );
            }
        }
        // D7 (brief 5h, C2): a step of `--fast` has no final result. Each later step prints the
        // phase 2 state of each such step. A step that runs phase 2 computes the state now: the
        // records of the trees are in the cache after the background check, so this costs little.
        let mut session = self.load_session()?;
        let mut first_rejected = None;
        let mut final_lines = String::new();
        for earlier in session.fast_steps.keys().copied().collect::<Vec<_>>() {
            let report = if full {
                match self.check(Some(earlier), false) {
                    Ok(result) => result.report.steps.first().cloned(),
                    Err(error) => {
                        session
                            .fast_steps
                            .insert(earlier, Some(format!("{error:#}").lines().next().unwrap_or_default().to_string()));
                        continue;
                    }
                }
            } else {
                // A step of `--fast` runs no phase 2. The background check has the result when
                // it is complete for the change set before this step.
                background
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
                    put_line(&mut final_lines, &format!("step {earlier}: phase 2 accepted"));
                }
                None => {}
            }
        }
        let route = first_rejected.as_ref().map(|step| self.fix_route(&session.changeset, step, false));
        let fast_lines = final_lines + &fast_step_lines(&session, route);
        if !full {
            session.fast_steps.insert(index, None);
        }
        self.save_session(&session)?;
        let result_line = if full {
            "accepted"
        } else {
            "accepted (phase 1; phase 2 runs in the background: `semilla status`)"
        };
        put_line(
            &mut text,
            &format!(
                "{result_line}: step {index} {} stored in group {id} {}",
                semilla_core::text::quoted(&request.intent),
                semilla_core::text::quoted(&title)
            ),
        );
        for line in &build_lines {
            put_line(&mut text, line);
        }
        text.push_str(&base_line);
        text.push_str(&sandbox_line);
        text.push_str(&fast_lines);
        for (_, key, _) in &unused {
            put_line(&mut text, &unused_line(key));
        }
        text.push_str(&body);
        text.push('\n');
        if full {
            // B1: the final result has the pair warnings of the step, so that `tag` brings no
            // new information.
            for pair in &result.report.pairs {
                put_line(&mut text, &format!("  ! pair: {}", pair.text()));
            }
        }
        let _ = stored;
        if request.tree {
            text.push_str(&result.tree.render());
        }
        // [R102.7-3] The last line: the size of the remaining diff (design 102).
        if let Some(line) = result.report.steps.iter().find(|step| step.step == index).and_then(remaining_end) {
            put_line(&mut text, &line);
        }
        Ok((text, true))
    }

    /// Removes the last stored step (`semilla undo`), so that the agent can do it again.
    /// Adds facts of the agent to a stored step (design 54.4): `semilla fact`. The trees of
    /// the step do not change, so the stored result of the build check stays, and no build
    /// check runs. Only the check of the facts runs again. A false fact stores nothing.
    /// Returns the text, and true if the facts are stored.
    pub(crate) fn add_facts(&mut self, step: Option<usize>, facts: &FactOptions<'_>, again: bool) -> Result<(String, bool)> {
        let FactOptions {
            same,
            change,
            tags,
            reasons,
            intent,
        } = *facts;
        let previous = self.load_session()?;
        if previous.open.is_some() || previous.replay.is_some() {
            bail!("a step of the old protocol or a replay is open; `semilla fact` adds facts to a stored step of `semilla step`");
        }
        if previous.tagged.is_some() {
            bail!("the change set is tagged and closed; a fact cannot go to a tagged step");
        }
        let last = previous
            .changeset
            .steps
            .len()
            .checked_sub(1)
            .context("no stored step; give the facts to the step: `semilla step \"<intent>\" --same '…' --change '…'`")?;
        let index = step.unwrap_or(last);
        if index > last {
            bail!("no step {index}; the last stored step is step {last}");
        }
        let added = semilla_core::AgentFacts {
            same: same.to_vec(),
            change: change.to_vec(),
            intent: intent.to_vec(),
            ..Default::default()
        };
        if added.is_empty() && tags.is_empty() && reasons.is_empty() && !again {
            bail!(
                "give one fact or more: `semilla fact --same 'rewrite FROM => TO'` or `semilla fact --change 'ITEM=TEXT'`; or give a tag: `semilla fact --tag 'PLACE=NAME'`; or give a reason: `semilla fact --reason 'KEY=TEXT'`"
            );
        }
        // R68.11-1: a reason for a spotlight of a stored step, as `semilla step --reason`.
        let splits = crate::aftertag::reason_splits(reasons)?;
        if let Err(message) = semilla_verify::agent::check_form(&added) {
            bail!("{message}");
        }
        for tag in tags {
            if let Err(message) = semilla_core::report::parse_tag(tag) {
                bail!("`--tag '{tag}'`: {message}");
            }
        }
        let mut session = previous.clone();
        let stored = &mut session.changeset.steps[index];
        // A fact that the step has is not a new fact.
        let mut count = 0;
        for (list, texts) in [(&mut stored.agent.same, same), (&mut stored.agent.change, change)] {
            for text in texts {
                if !list.contains(text) {
                    list.push(text.clone());
                    count += 1;
                }
            }
        }
        // Design 67: an intent file with the path of a stored file replaces it.
        for file in intent {
            match stored.agent.intent.iter_mut().find(|known| known.path == file.path) {
                Some(known) if known.text == file.text => {}
                Some(known) => {
                    *known = file.clone();
                    count += 1;
                }
                None => {
                    stored.agent.intent.push(file.clone());
                    count += 1;
                }
            }
        }
        // Design 55.3: a tag is not a fact. It has its own list and its own count.
        let mut tag_count = 0;
        for tag in tags {
            if !stored.tags.contains(tag) {
                stored.tags.push(tag.clone());
                tag_count += 1;
            }
        }
        let base_reasons = stored.reasons.clone();
        // A new text for a key replaces the old text, as a new `semilla step --reason` does.
        for options in &splits {
            for (key, reason) in options {
                stored.reasons.insert(key.clone(), reason.clone());
            }
        }
        let intent = stored.intent.clone();
        self.save_session(&session)?;
        let mut result = match self.check(Some(index), false) {
            Ok(result) => result,
            Err(error) => {
                self.save_session(&previous)?;
                return Err(error);
            }
        };
        let mut reason_count = 0;
        if !reasons.is_empty() {
            let report = result.report.steps.first().cloned().unwrap_or_default();
            match crate::aftertag::chosen_reasons(&report, &base_reasons, reasons, &splits) {
                Ok((chosen, count)) => {
                    reason_count = count;
                    // The step keeps only the key of each text. The check runs again with them.
                    if chosen != session.changeset.steps[index].reasons {
                        session.changeset.steps[index].reasons = chosen;
                        self.save_session(&session)?;
                        result = match self.check(Some(index), false) {
                            Ok(result) => result,
                            Err(error) => {
                                self.save_session(&previous)?;
                                return Err(error);
                            }
                        };
                    }
                }
                Err(unused) => {
                    self.save_session(&previous)?;
                    let mut text = String::new();
                    put_line(
                        &mut text,
                        &format!("rejected: nothing is added to step {index} {}", semilla_core::text::quoted(&intent)),
                    );
                    for reason in &unused {
                        put_line(
                            &mut text,
                            &format!(
                                "  ✗ the reason `--reason '{reason}'` belongs to no fact of step {index}: its key is not the key of a spotlight"
                            ),
                        );
                    }
                    let open: Vec<String> = missing_reasons(&report);
                    if !open.is_empty() {
                        put_line(
                            &mut text,
                            &format!(
                                "the keys of the open spotlights: {}",
                                open.iter()
                                    .map(|entry| format!("`{}`", entry.trim_end_matches("=<why>")))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        );
                    }
                    return Ok((text, false));
                }
            }
        }
        let report = result.report.steps.first().cloned().unwrap_or_default();
        let mut text = String::new();
        let mut lines = semilla_verify::views::agent_lines(&report, Some(semilla_core::report::GAP_LIMIT), &|_| Vec::new());
        // [R92.5-1] The line "not stated" of each entry (design 92).
        lines.extend(semilla_verify::views::not_stated_lines(&report));
        // The head line, the notes, and the error of each tag. The facts of a tag show in
        // `semilla status --verbose`.
        lines.extend(semilla_verify::views::tag_lines(&report, &|_| Vec::new()));
        if let Some(error) = report.tags.iter().filter(|tag| tag.form).find_map(|tag| tag.error.clone()) {
            self.save_session(&previous)?;
            bail!("{error}");
        }
        if report.tags.iter().any(|tag| tag.error.is_some()) {
            self.save_session(&previous)?;
            put_line(
                &mut text,
                &format!(
                    "rejected: no fact and no tag is added to step {index} {}",
                    semilla_core::text::quoted(&intent)
                ),
            );
            for line in &lines {
                put_line(&mut text, line);
            }
            put_line(&mut text, "correct the positions of the tag, then run the command again.");
            return Ok((text, false));
        }
        // Design 67: a false claim or an error of an intent file stores nothing.
        if report.intent_claims.iter().any(semilla_core::IntentClaim::blocks) {
            self.save_session(&previous)?;
            put_line(
                &mut text,
                &format!("rejected: nothing is added to step {index} {}", semilla_core::text::quoted(&intent)),
            );
            for line in &lines {
                put_line(&mut text, line);
            }
            put_line(
                &mut text,
                "correct each false claim and each error of the intent file (or the code), then run the command again. `semilla intent check FILE` checks the references and the types.",
            );
            return Ok((text, false));
        }
        if report.agent_facts.iter().any(|fact| !fact.holds) {
            self.save_session(&previous)?;
            put_line(
                &mut text,
                &format!("rejected: no fact is added to step {index} {}", semilla_core::text::quoted(&intent)),
            );
            for fact in report.agent_facts.iter().filter(|fact| !fact.holds) {
                put_line(
                    &mut text,
                    &format!(
                        "  ✗ fact {} of the agent is false: `--{} '{}'`",
                        fact.id,
                        fact.kind,
                        fact.options.join("', '")
                    ),
                );
            }
            for line in &lines {
                put_line(&mut text, line);
            }
            put_line(
                &mut text,
                "correct each false fact, then run the command again. A missing fact is not a reject: the gap list names the items.",
            );
            return Ok((text, false));
        }
        // The stored result of a step is for the old record: this process stores the result of
        // the new record (R77.3-3), else the background check makes it.
        if self.no_bodies || self.store_session_result(&session.changeset).is_err() {
            self.queue_session(&session.changeset)?;
        }
        let new_tags = if tags.is_empty() {
            String::new()
        } else {
            format!(" and {tag_count} new tag(s)")
        };
        let new_reasons = if reasons.is_empty() {
            String::new()
        } else {
            format!(", {reason_count} new reason(s)")
        };
        let new_tags = if again {
            format!("{new_tags}; the claims of the intent files are checked again")
        } else {
            new_tags
        };
        put_line(
            &mut text,
            &format!(
                "stored: {count} new fact(s) of the agent{new_reasons}{new_tags} in step {index} {}; no build check runs again (the trees of the step are the same)",
                semilla_core::text::quoted(&intent)
            ),
        );
        for line in &lines {
            put_line(&mut text, line);
        }
        if !report.intent_claims.is_empty() {
            let mut session = self.load_session()?;
            if let Some(step) = session.changeset.steps.get_mut(index) {
                step.agent.intent_reads = crate::app::intent_reads(&report);
            }
            self.save_session(&session)?;
        }
        // R76.1-1: the record of the printed text of the step with its new facts, and the
        // command of the full text of the step.
        if let Some(step) = self.load_session()?.changeset.steps.get(index) {
            self.store_printed(step, &report, &[]);
        }
        put_line(
            &mut text,
            &format!("For each fact of the step, run `{}`.", semilla_core::budget::step_text_command(index)),
        );
        // [R102.7-3] The last line: the size of the remaining diff (design 102).
        if let Some(line) = remaining_end(&report) {
            put_line(&mut text, &line);
        }
        Ok((text, true))
    }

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
