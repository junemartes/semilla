//! The MCP server: the tools of the agent protocol (design 24.3), over stdio (JSON-RPC 2.0, one
//! message per line). The tools give the commands of the step with a tree intent file.

use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::app::App;

/// The tools and their input schemas.
fn tools() -> Value {
    json!([
        {"name": "step", "description": "Check and store one step (design 137, 144). \"Before\" is the end of the last step (or HEAD for the first step); \"after\" is the working tree. The step reads the tree intent file `.semilla/intent/step.intent`: a list of transformations of the old syntax tree that maps each changed node (`semilla intent doc` prints its guide). The step is stored only when the check of the file gives `EQUAL`, the build check passes, and the type check of TypeScript, Python, and Go (`tsc`, `ty`, `go`) finds no error that the step makes; a rejected step stores nothing, and the text gives the cause and the call to make again. A step with no tree intent file is rejected with the list of the changed nodes. The judgment of each statement by the compiled code is in the tool `results` with `verbose`.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "intent": {"type": "string"}, "group": {"type": "string"}}, "required": ["intent"]}},
        {"name": "undo", "description": "Remove the last stored step. The working tree keeps its changes.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "tag", "description": "After `git commit`: the final check of the change set of the session, the result, and the git note on the commit (default HEAD). It stores nothing when the final check rejects the change set. It records the tagged commit in the session, writes the git note and snapshot refs, and caches the result.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "commit": {"type": "string", "description": "A commit (default HEAD)."}}}},
        {"name": "results", "description": "The result of the session, or of a tagged commit: phase 1 runs again now; phase 2 comes only from a check on this machine (else it starts now). The text has one line for each step and the result line. `wait` waits at most this many seconds for phase 2. `verbose` adds the judgment of each statement.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "commit": {"type": "string"}, "wait": {"type": "integer"}, "verbose": {"type": "boolean"}}}},
        {"name": "verify", "description": "Check the full change set (`final: true`: the final check of `tag`). It stores nothing.", "inputSchema": {"type": "object", "properties": {"release": {"type": "boolean", "description": "Check the `release` profile (design 85). With no argument of the list, a step checks `dev` with the default features, or the list of the setting `configurations` of the manifest."}, "features": {"type": "array", "items": {"type": "string"}, "description": "Check these features, with the default features (as `--features`)."}, "all_features": {"type": "boolean"}, "no_default_features": {"type": "boolean"}, "configurations": {"type": "array", "items": {"type": "string"}, "description": "The printed names of the configurations to check (`dev`, `release, all features`), or `full` for the full list."}, "final": {"type": "boolean"}}}},
    ])
}

/// [R83.1-1] The error line of a removed argument of the mode (design 83), or `None`. No tool has
/// an argument with one of these names.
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

    /// The words of the argument `key` of the build configurations: an array of strings or one string.
    fn words(&self, key: &str) -> Vec<String> {
        match self.args.get(key) {
            Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            Some(Value::String(text)) => vec![text.clone()],
            _ => Vec::new(),
        }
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
            "verify" => semilla_repo::buildcode::reviewer_mode(semilla_repo::buildcode::Mode::Run, false),
            "results" if self.text("commit").is_some() => semilla_repo::buildcode::reviewer_mode(semilla_repo::buildcode::Mode::Run, false),
            _ => (semilla_repo::buildcode::Mode::Run, None),
        };
        app.mode = mode;
        // [R85.2-4] The list of the build configurations of the arguments (design 85), as for the
        // options of the command line.
        let list = semilla_repo::configs::Options {
            release: self.flag("release"),
            features: self.words("features"),
            all_features: self.flag("all_features"),
            no_default_features: self.flag("no_default_features"),
            configurations: self.words("configurations"),
        }
        .list()?;
        app.new_list = Vec::new();
        semilla_repo::configs::set_override(None);
        match (self.name, list) {
            (_, None) => {}
            ("step" | "tag", Some(list)) => app.new_list = list,
            ("results" | "verify", Some(list)) => semilla_repo::configs::set_override(Some(list)),
            (_, Some(_)) => anyhow::bail!(
                "{}",
                semilla_repo::configs::form_error(&format!("the tool `{}` takes no argument of the build configurations", self.name))
            ),
        }
        Ok(guard.map_or_default(|line| format!("{line}\n")))
    }

    /// Runs the tool of the call by its name.
    fn dispatch(&self, app: &mut App, guard: &str) -> Result<String> {
        match self.name {
            "step" => self.step_tool(app),
            "undo" => app.undo(),
            "results" => Ok(format!(
                "{guard}{}",
                app.status(self.text("commit"), self.args.get("wait").and_then(Value::as_u64), self.flag("verbose"))?
            )),
            "verify" => self.verify_tool(app, guard),
            "tag" => app.tag(self.text("commit").unwrap_or("HEAD")),
            other => anyhow::bail!("unknown tool `{other}`"),
        }
    }

    /// The tool `step`: checks and stores one step.
    fn step_tool(&self, app: &mut App) -> Result<String> {
        let request = crate::onestep::StepRequest {
            intent: self.text("intent").context("`intent` is required")?.to_string(),
            group: self.text("group").map(str::to_string),
            configurations: app.new_list.clone(),
        };
        let (text, stored) = app.step_once(&request)?;
        if !stored {
            anyhow::bail!("{text}");
        }
        Ok(text)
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
