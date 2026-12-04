//! The MCP server: the tools of the agent protocol (design 24.3), over stdio (JSON-RPC 2.0, one
//! message per line). The tools of the old protocol are not served: the replay uses a plan.

use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::app::App;

/// The tools and their input schemas.
fn tools() -> Value {
    json!([
        {"name": "step", "description": "Check and store one step (design 24.3). \"Before\" is the end of the last step (or HEAD for the first step); \"after\" is the working tree. Semilla derives a fact for each change from the syntax tree, with one category. Each step builds the two trees and has their MIR: each fact gets one compare result of the compiled code (`code equal`, `code different`, `no compare`, `no code`). The build is also the build check: a step that does not build is rejected with the errors of the compiler. It gives no verdict for a change. A rejected step stores nothing; the text gives the cause and the call to make again. `same` and `change` are the facts of the agent (very simple, and optional): Semilla checks each fact against the edit, and a false fact rejects the step. A `rewrite` fact is a check of the form of the edit, not of the behavior. The result is one list of entries of the map of the diff (design 90), the real edits first and grouped by item: each entry has its kind (`same code`, `rename`, `move`, `extract`, `inline`, `reorder`, `replace`, `add`, `delete`, `type change`, `not mapped`; `syntax only` for a node with no MIR; `the order can matter` after the kind of a transformation whose parts depend on each other: a real edit, design 94; in a body with an other edit the check reads the region, and a call whose effect summary has no effect is no effect part, design 95), its source (Semilla, or the fact of the agent `aN`), its check, its category, and its compare result. Design 97: the real edits whose old and new MIR are equal after a rename of the locals are one entry `the same edit at N sites` (R97.7-1); such a group, a `not mapped` entry, and a tie of a statement get a line `template: `#[rewrite] fn NAME() { (|…| OLD, |…| NEW) }`` that passes `semilla intent check`, or `no template: CAUSE` (R97.8-1). The closure form of `#[rewrite]` in an intent file (`#[rewrite(SCOPE)] fn NAME() { (|c: &before::T| OLD, |c: &after::T| NEW) }`; the scope is optional) gives one entry with its sites; its fact line is `rewrite fn NAME in FILE`. Design 101: a closure can have branches (`match`, `if`), statements, and `let` lines, and a generic parameter of the function is a hole for a type; the fit reads the compiled code; the entry gives `the form of `fn NAME` holds at N site(s): …; K case(s): …` and one line `case N (KEY): LABEL (WHAT)` for each case (labels: `equal code`, `changed`, `undefined on the two sides`, `accepts more`, `accepts less`, `new`, `removed`); only `equal code` is a guarantee, and the table proves no behavior; a path names the item that rustc resolves (a re-export is one item), and the entry shows the types at each site. Design 103: the pair of types `#[relation] fn NAME<T>(old: OLD) -> after::NEW { after::NEW(old.0, old.1) }` (no path, one parameter) is a conversion: Semilla reads its field table (`maps`, `new`, `computed`, `dropped`) from the compiled code, and each element whose only change is the map follows the pair (one `type change` entry with `follows: …` and `equal code under the map: …`; a guarantee only when each line is `maps`, else a fact of the form); a use of a field that does not map keeps its own entry (`uses that do more`); its fact line is `relation fn NAME in FILE`; with no statement, Semilla derives a tuple that becomes a tuple struct, or gives a tie with a template for each candidate. The sections are `real edits`, `compiled code that changes with no edit` (an entry with no node and no changed line of its own: no real edit), `not mapped`, `transformations`, and `syntax only` (design 92). Each entry has a line below it with its state (design 106): `guaranteed by Semilla: …` (same code, a syntax-only edit with a compare), `proposed by Semilla, not confirmed by the agent: CAUSE; to confirm it: STATEMENT` (a guess of Semilla: copy the statement with a reason into the intent file to confirm it), `follows …`, `stated by aN: the form holds (…)`, `stated by aN, not checked (a sentence on a scope); …`, or `remaining: CAUSE` (only a tie and code that is not mapped); the step passes. A spotlight is a proposal: it never rejects a step. `s.reason_for(KEY, WHY)` or the reason `KEY=WHY` confirms a spotlight that is not on Rust code; on Rust code a reason is removed (R130-18: the step keeps no text), the form of the edit confirms the spotlight, and a spotlight with no changed line needs no answer. The output ends with the remaining diff (the changed lines that nothing explains, each hunk with its cause and a statement that explains it) and the line `remaining diff: H hunk(s), L of T changed line(s)`; the tool `remaining` gives it as JSON. The counts of the map follow the groups of the changed lines: `changed nodes: N in M entries, K real edits, J not mapped`; with the graph data it has the part `; control-flow changes: N in entries (I implicit), K in the section of R92.4-1` (design 98: each change of the control flow graph is in exactly one entry, the entry of the node that owns its MIR element; each entry of a body with graph data has the line `graph: …`; design 100: two equal calls in a new order are `moved` points (`graph: 2 moved calls, +3 arrows, −3 arrows`), a call that moves into a closure has the mark `moved in` (`+1 call moved in (`helper`)`), a drop of a value with drop glue is a `drop` point, and the step line of a body names the transformation entry that explains its changes (`explained by f1 (20 graph changes)`); for example `graph: +1 branch (`x > 0`), +1 bounds check (implicit), +2 arrows`, `graph: same graph (the edit keeps the control flow)`, or `graph: no change after the check: the check of the extract explains 12 graph change(s)`), then the request of each node that is not mapped. The coverage line starts with the groups of the changed lines (design 102): `changed lines: T; stated: S (form: F, sentence only: Q; N statements); for Semilla: R; guaranteed by Semilla: G (…); proposed by Semilla: P (K statements); no proposal: U (H hunks)`. A tie of two candidates of a rename or a move gives no pair (design 92). Each `same` and `change` text is a short form of an intent statement (`rename A B` is `#[rename(before::A, after::B)]`, `move A B` is `#[moved(…)]`, `rewrite FROM => TO` is `#[rewrite(\"FROM\", \"TO\")]`, `FILE=TEXT` is `#[change(FILE, reason = \"TEXT\")]` for a file that is not Rust code), and gives the same entries. `claims` are optional claims (`OP ANCHOR key=value …`); `reasons` maps an anchor to the reason for a fact in the spotlight that is not on Rust code (a reason on Rust code is removed, R130-18).", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "intent": {"type": "string"}, "group": {"type": "string"}, "claims": {"type": "array", "items": {"type": "string"}}, "same": {"type": "array", "items": {"type": "string"}, "description": "Each entry is an exact change that keeps the form: `rename OLD NEW`, `move FROM TO`, `rewrite FROM => TO` (a pattern of the syntax tree; `$name` is a variable for one expression), `extract BODY CALLEE` (a region of the old body `BODY` is the new callee `CALLEE`: the short form of `#[extract(before::BODY, into = after::CALLEE)]`), or `inline BODY CALLEE` (the new body `BODY` has the code of the old callee `CALLEE`: the short form of `#[inlined(after::BODY, from = before::CALLEE)]`). Design 104: each side of `extract` and `inline` can be a list with a comma and no space (`extract A B,C`: a split; `inline A B,C`: a merge; the map of code across functions: each member that only members call goes in at its calls, and each element that is equal on the two sides is moved code; each other element is a real edit inside the map). A pair of `move` can give a new name with the new place, and a new `cfg` gate is an entry inside the pair. Semilla checks the MIR of the callee put in at the call (design 94; design 95: also a generic callee with the arguments of the call, the impl method of a trait method call that rustc resolves, and a closure that the body defines and calls)."}, "change": {"type": "array", "items": {"type": "string"}, "description": "Each entry is `FILE=TEXT`: a file that is not Rust code, and one sentence. A text on Rust code is not a statement of the language (R130-1): it has the result `removed` and states no line; state each edit of Rust code with its form in an intent file (`intent_files`), or with `s.new_construct` when no form exists."}, "intent_files": {"type": "array", "items": {"type": "string"}, "description": "Each entry is the path of an intent file (design 67): a Rust file of statements outside the production code. A false statement rejects the step."}, "tags": {"type": "array", "items": {"type": "string"}, "description": "Each entry is `PLACE[,PLACE]=NAME`: a tag, a name for a part of the step. A place is `FILE:LINE` or `FILE:START-END` (lines of the new tree), `FILE:-START-END` (lines of the old tree, for a deleted text), or `FILE`. A tag has each fact whose edit is fully in its lines. A tag is not a fact: it changes no fact, no gap, and no result."}, "reasons": {"type": "object", "additionalProperties": {"type": "string"}}, "tree": {"type": "boolean"}, "fast": {"type": "boolean", "description": "Run phase 1 now and the compare of the compiled code (phase 2) in the background (for a large project)."}}, "required": ["intent"]}},
        {"name": "remaining", "description": "The remaining diff of a stored step (design 102): each changed line that nothing explains (no entry that Semilla derives, no statement whose form holds, no entry that it follows, no sentence on a scope), as hunks by file and by item, each with its cause, the nearest statement, and a statement that explains it. No build runs. With `intent` (paths of intent files), the stored step is checked again with them; nothing is stored. The result is JSON: the counts of the groups (each changed line is in exactly one), `after_intent` (design 106: the changed lines that no statement explains; Semilla reads the statements first, and a statement that holds owns its places), `proposed` and `proposals` (the lines and the count of the proposals of Semilla that the agent did not confirm; each entry of a proposal has the statement that confirms it), the sentences, the state of each entry, and the hunks.", "inputSchema": {"type": "object", "properties": {"step": {"type": "integer"}, "intent": {"type": "array", "items": {"type": "string"}}}}},
        {"name": "fact", "description": "Add facts of the agent to a stored step (the last stored step, or `step`). No build check runs again. A false fact stores nothing. The result has the check of each fact, the entries that each fact states (design 90), and the remaining diff (design 102: the hunks that nothing explains, each with its cause and a statement that explains it; the last line `remaining diff: H hunk(s), L of T changed line(s)`). Each `same` and `change` text is a short form of an intent statement; `intent` gives the paths of intent files (as `semilla fact --intent`). A `change` text on Rust code is removed, and a reason on Rust code is removed (R130-18: it stores nothing and rejects nothing): state each edit of Rust code with its form. With `commit`, the step is a step of the note of a tagged commit, and `reasons` maps the key of a fact in the spotlight to its reason (a reason that belongs to no fact stores nothing).", "inputSchema": {"type": "object", "properties": {"step": {"type": "integer"}, "commit": {"type": "string"}, "reasons": {"type": "object", "additionalProperties": {"type": "string"}}, "same": {"type": "array", "items": {"type": "string"}}, "change": {"type": "array", "items": {"type": "string"}}, "intent": {"type": "array", "items": {"type": "string"}}, "tags": {"type": "array", "items": {"type": "string"}, "description": "Each entry is `PLACE[,PLACE]=NAME`, as for the tool `step`."}}}},
        {"name": "undo", "description": "Remove the last stored step. The working tree keeps its changes.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "tag", "description": "After `git commit`: the final check, the result, and the git note on the commit (default HEAD). It stores nothing when the final check rejects the change set, and it gives each reason with its step. A commit with no change set of the agent gets a tag after the commit (design 62): one step from the first parent to the commit, with the facts of `step`; `commit` can be a range `A..B` (each commit of the first-parent chain). It changes no file and not the session; it writes only the git note. An open item (a spotlight with no reason, a build that fails) does not stop it: the tool `fact` with `commit` and `reasons` adds the reasons later. `again` makes the note of a tag after the commit again.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "commit": {"type": "string", "description": "A commit (default HEAD), or a range `A..B`."}, "again": {"type": "boolean"}}}},
        {"name": "results", "description": "The result of the session, or of a tagged commit: phase 1 runs again now; phase 2 comes only from a check on this machine (else it starts now). The text has one line for each step and the result line. `wait` waits at most this many seconds for phase 2. `verbose` adds the facts.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "commit": {"type": "string"}, "wait": {"type": "integer"}, "verbose": {"type": "boolean"}}}},
        {"name": "ops", "description": "List the optional claims with their arguments and an example.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "verify", "description": "Check the full change set (`final: true`: the final check of `tag`). It stores nothing.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "final": {"type": "boolean"}}}},
        {"name": "pair_refuse", "description": "Refuse a pair warning: say why a removed item and an added item are really two items. The reviewer sees the reason and can still accept the warning. Without `reason`, remove the refusal.", "inputSchema": {"type": "object", "properties": {"old": {"type": "string"}, "new": {"type": "string"}, "reason": {"type": "string"}}, "required": ["old", "new"]}},
        {"name": "replay_begin", "description": "Start a replay: semilla saves your finished work (or `commit`) as the target and puts the base tree in the working tree.", "inputSchema": {"type": "object", "properties": {"commit": {"type": "string"}}}},
        {"name": "replay_status", "description": "List the hunks that remain between the working tree and the replay target.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "replay_plan", "description": "Return a draft plan (JSON) of all replay steps: the intents, the takes, and the optional claims of each step. Check and edit it, then send it with replay_apply.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "replay_apply", "description": "Apply a whole replay plan: start again from the base, run each step, and check the change set. It reports all problems at once. `full: true` also runs phase 2 (the MIR checks).", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "plan": {"type": "object"}, "full": {"type": "boolean"}}, "required": ["plan"]}},
        {"name": "replay_end", "description": "End the replay. The working tree must be the target.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "replay_abort", "description": "Stop the replay, remove its steps, and restore the working tree.", "inputSchema": {"type": "object", "properties": {}}}
    ])
}

/// [R83.1-1] The error line of a removed argument of the mode (design 83), or `None`. No tool has
/// an argument with one of these names now (the tools `step`, `tag`, and `replay_apply` had them).
fn removed_argument(args: &Value) -> Option<String> {
    let given = |key: &str| args.get(key).is_some();
    if given("compiled") {
        Some(
            "the argument `compiled` is gone (design 83): Semilla has one mode, and each step builds the two trees and has their MIR. Remove it."
                .to_string(),
        )
    } else if given("no_check") {
        Some(
            "the argument `no_check` is gone (design 83): each step runs the build check, and a step that does not build is not stored. Remove it."
                .to_string(),
        )
    } else {
        None
    }
}

/// One tool call: the name of the tool and its arguments.
struct ToolCall<'a> {
    name: &'a str,
    args: &'a Value,
}

impl ToolCall<'_> {
    /// The text of the argument `key`, if it is a string.
    fn text(&self, key: &str) -> Option<&str> {
        self.args.get(key).and_then(Value::as_str)
    }

    /// The value of the flag `key`: `false` when it is missing or not a boolean.
    fn flag(&self, key: &str) -> bool {
        self.args.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// The strings of the array argument `key`: no entry when it is missing or not an array.
    fn strings(&self, key: &str) -> Vec<String> {
        self.args
            .get(key)
            .and_then(Value::as_array)
            .map_or_default(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>())
    }

    /// The words of the argument `key` of the build configurations: an array of strings or one string.
    fn words(&self, key: &str) -> Vec<String> {
        match self.args.get(key) {
            Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            Some(Value::String(text)) => vec![text.clone()],
            _ => Vec::new(),
        }
    }

    /// The argument `step` as an index; a value above `usize::MAX` becomes `usize::MAX`.
    fn step(&self) -> Option<usize> {
        self.args
            .get("step")
            .and_then(Value::as_u64)
            .map(|step| usize::try_from(step).unwrap_or(usize::MAX))
    }

    /// Runs the tool call.
    fn run(&self, app: &mut App) -> Result<String> {
        let guard = self.prepare(app)?;
        self.dispatch(app, &guard)
    }

    /// Sets the mode and the build configurations of the call on `app`, and gives the guard line of
    /// the sandbox (empty, or one line with its end of line).
    fn prepare(&self, app: &mut App) -> Result<String> {
        // [R83.1-1] A removed argument of the mode is one error line (design 83).
        if let Some(line) = removed_argument(self.args) {
            anyhow::bail!("{line}");
        }
        // Each tool runs the build code that the change set changes, in the sandbox (design 28).
        // Each proof that depends on it has the mark (I6). The result of a tagged commit and
        // `verify` are reviewer commands: with a limit of the sandbox missing, they do not run it.
        let (mode, guard) = match self.name {
            "verify" => crate::buildcode::reviewer_mode(crate::buildcode::Mode::Run, false),
            "results" if self.text("commit").is_some() => crate::buildcode::reviewer_mode(crate::buildcode::Mode::Run, false),
            _ => (crate::buildcode::Mode::Run, None),
        };
        app.mode = mode;
        // [R85.2-4] The list of the build configurations of the arguments (design 85), as for the
        // options of the command line.
        let list = crate::configs::Options {
            release: self.flag("release"),
            features: self.words("features"),
            all_features: self.flag("all_features"),
            no_default_features: self.flag("no_default_features"),
            configurations: self.words("configurations"),
        }
        .list()?;
        app.new_list = Vec::new();
        crate::configs::set_override(None);
        match (self.name, list) {
            (_, None) => {}
            ("step" | "tag" | "replay_apply", Some(list)) => app.new_list = list,
            ("results" | "verify", Some(list)) => crate::configs::set_override(Some(list)),
            (_, Some(_)) => anyhow::bail!(
                "{}",
                crate::configs::form_error(&format!("the tool `{}` takes no argument of the build configurations", self.name))
            ),
        }
        Ok(guard.map_or_default(|line| format!("{line}\n")))
    }

    /// Runs the tool of the call by its name.
    fn dispatch(&self, app: &mut App, guard: &str) -> Result<String> {
        match self.name {
            "ops" => {
                let ops: Vec<&semilla_core::ops::OpInfo> = semilla_core::ops::OPS
                    .iter()
                    .filter(|op| crate::onestep::CLAIMS.contains(&op.name))
                    .collect();
                Ok(serde_json::to_string_pretty(&ops)?)
            }
            "step" => self.step_tool(app),
            "fact" => self.fact_tool(app),
            "remaining" => self.remaining_tool(app),
            "undo" => app.undo(),
            "pair_refuse" => app.pair_refuse(
                self.text("old").context("`old` is required")?,
                self.text("new").context("`new` is required")?,
                self.text("reason"),
            ),
            "replay_begin" => app.replay_begin(self.text("commit")),
            "replay_status" => app.replay_status(),
            "replay_plan" => Ok(serde_json::to_string_pretty(&app.replay_plan()?)?),
            "replay_apply" => {
                let plan: crate::plan::Plan = serde_json::from_value(self.args.get("plan").cloned().context("`plan` is required")?)?;
                let applied = app.replay_apply(&plan, self.flag("full"))?;
                Ok(applied.text)
            }
            "replay_end" => app.replay_end(),
            "replay_abort" => app.replay_abort(),
            "results" => Ok(format!(
                "{guard}{}",
                app.status(self.text("commit"), self.args.get("wait").and_then(Value::as_u64), self.flag("verbose"))?
            )),
            "verify" => self.verify_tool(app, guard),
            "tag" => {
                let options = crate::aftertag::TagOptions { again: self.flag("again") };
                // An open item is not an error of the tool: the text names each one.
                Ok(app.tag_command(self.text("commit"), &options)?.0)
            }
            other => anyhow::bail!("unknown tool `{other}`"),
        }
    }

    /// The tool `step`: checks and stores one step.
    fn step_tool(&self, app: &mut App) -> Result<String> {
        // An empty list, an empty map, and `false` give no option.
        let given = |name: &str| {
            self.args.get(name).is_some_and(|value| match value {
                Value::Null | Value::Bool(false) => false,
                Value::Array(list) => !list.is_empty(),
                Value::Object(map) => !map.is_empty(),
                _ => true,
            })
        };
        let request = crate::onestep::StepRequest {
            intent: self.text("intent").context("`intent` is required")?.to_string(),
            group: self.text("group").map(str::to_string),
            configurations: app.new_list.clone(),
            removed: crate::onestep::StepRequest::first_given(&[
                ("intent_files", given("intent_files")),
                ("same", given("same")),
                ("change", given("change")),
                ("claims", given("claims")),
                ("reasons", given("reasons")),
                ("tags", given("tags")),
                ("tree", given("tree")),
                ("fast", given("fast")),
            ]),
        };
        let (text, stored) = app.step_once(&request)?;
        // [R96.9-1] The answer of the tool has the text: the store write comes first here.
        app.finish_deferred()?;
        if !stored {
            anyhow::bail!("{text}");
        }
        Ok(text)
    }

    /// The tool `fact`: adds facts of the agent to a stored step or to a step of a tagged commit.
    fn fact_tool(&self, app: &mut App) -> Result<String> {
        let step = self.step();
        let intent = app.read_intent_files(&self.strings("intent").iter().map(std::path::PathBuf::from).collect::<Vec<_>>())?;
        // Design 62: `reasons` maps a key to its text, as for the tool `step`.
        let reasons: Vec<String> = self.args.get("reasons").and_then(Value::as_object).map_or_default(|map| {
            map.iter()
                .map(|(key, value)| format!("{key}={}", value.as_str().unwrap_or_default()))
                .collect()
        });
        let (text, stored) = match self.text("commit") {
            Some(commit) => app.add_to_commit(
                commit,
                step,
                &self.strings("same"),
                &self.strings("change"),
                &self.strings("tags"),
                &reasons,
            )?,
            // R68.11-1: a reason for a stored step of the session too.
            None => app.add_facts(
                step,
                &crate::onestep::FactOptions {
                    same: &self.strings("same"),
                    change: &self.strings("change"),
                    tags: &self.strings("tags"),
                    reasons: &reasons,
                    intent: &intent,
                },
                false,
            )?,
        };
        if !stored {
            anyhow::bail!("{text}");
        }
        Ok(text)
    }

    /// The tool `remaining`: the remaining diff of a stored step.
    fn remaining_tool(&self, app: &mut App) -> Result<String> {
        let paths: Vec<std::path::PathBuf> = self
            .args
            .get("intent")
            .and_then(Value::as_array)
            .map_or_default(|list| list.iter().filter_map(Value::as_str).map(std::path::PathBuf::from).collect());
        let files = app.read_intent_files(&paths)?;
        app.remaining(self.step(), &files, false, true).map(|(text, _)| text)
    }

    /// The tool `verify`: checks the full change set.
    fn verify_tool(&self, app: &mut App, guard: &str) -> Result<String> {
        let (cover, result) = app.verify(self.flag("final"))?;
        // The line that says what the result covers, then the build code line of the result
        // (design 28.4), then the configurations.
        let head: String = crate::app::App::build_code_notice(&result.report)
            .into_iter()
            .chain(crate::app::config_lines(&result.report))
            .fold(String::new(), |mut out, line| {
                let _ = writeln!(out, "{line}");
                out
            });
        Ok(format!("{guard}{cover}\n{head}{}\n{}", result.text, result.tree.render()))
    }
}

/// Serves MCP over stdin and stdout until stdin closes.
pub(crate) fn serve(dir: &Path) -> Result<()> {
    let mut app = App::open(dir)?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            write_message(
                &mut stdout,
                &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}),
            )?;
            continue;
        };
        if let Some(response) = handle(&mut app, &message) {
            write_message(&mut stdout, &response)?;
        }
    }
    Ok(())
}

/// Handles one JSON-RPC message. Notifications get no response.
pub(crate) fn handle(app: &mut App, message: &Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18");
            Ok(
                json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": {"name": "semilla", "version": env!("CARGO_PKG_VERSION")}}),
            )
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match (ToolCall { name, args: &args }).run(app) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                Err(error) => {
                    let text = match error.downcast_ref::<crate::app::Rejected>() {
                        Some(rejected) => rejected.to_string(),
                        None => format!("error: {error:#}"),
                    };
                    json!({"content": [{"type": "text", "text": text}], "isError": true})
                }
            })
        }
        _ if id.is_none() => return None,
        other => Err(json!({"code": -32601, "message": format!("unknown method `{other}`")})),
    };
    let id = id?;
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    })
}

fn write_message(out: &mut impl Write, message: &Value) -> Result<()> {
    writeln!(out, "{}", serde_json::to_string(message)?)?;
    out.flush()?;
    Ok(())
}
