//! [R118-5] [R147-3] The text of `semilla expand --macros`: each pair of macro calls whose
//! expansion changes, with its direct changes (R147-2) and its result from the records of the
//! driver (R147-3): the items that it makes, the context of the call, and the changed
//! definitions of its chain. Each name is a source path with its file and line. The command
//! `semilla expand PLACE` prints the two texts.

use std::fmt::Write as _;

use super::{CallResult, DirectKind, Outcome};

impl Outcome {
    /// The text of the outcome.
    #[must_use]
    pub fn text(&self) -> String {
        // One call of the source in two units (a library and its test unit) with equal data is
        // one call of the text.
        let mut seen = std::collections::BTreeSet::new();
        let calls: Vec<String> = self.calls.iter().map(Self::call).filter(|text| seen.insert(text.clone())).collect();
        let mut out = format!(
            "Macro calls with a difference of expanded code: {} (design 147: one result for each pair of calls from the records of the driver; no node of an expansion is paired)\n",
            calls.len()
        );
        out.push_str(&calls.concat());
        if !self.definitions.is_empty() {
            out.push_str("\nChanged definitions:\n");
            self.definitions.iter().for_each(|line| {
                let _ = writeln!(out, "  {line}");
            });
        }
        out
    }

    fn call(call: &CallResult) -> String {
        let (place, expansion) = match &call.places {
            [Some(old), Some(new)] if old == new => (new.clone(), "changed"),
            [Some(old), Some(new)] => (format!("{new} (old: {old})"), "changed"),
            [None, Some(new)] => (format!("{new} (added)"), "added"),
            [Some(old), None] => (format!("{old} (removed)"), "removed"),
            [None, None] => ("no place in the source".to_string(), "changed"),
        };
        let form = match call.kind.as_str() {
            "bang" => format!("{}!", call.name),
            "derive" => format!("#[derive({})]", call.name),
            "attr" => format!("#[{}]", call.name),
            kind => format!("{kind} {}", call.name),
        };
        let mut out = format!(
            "\n`{}` at {place}\n  call: `{form}`\n  direct changes: {}\n  expansion: {expansion}\n  made items: {}\n",
            call.name,
            Self::direct(call),
            Self::items(call)
        );
        if let Some(context) = &call.context {
            let _ = writeln!(out, "  {context}");
        }
        if call.moves {
            out.push_str("  only the position changes (R128-16)\n");
        }
        let definitions = if call.definitions.is_empty() {
            "none".to_string()
        } else {
            call.definitions.join("; ")
        };
        let _ = writeln!(out, "  changed definitions: {definitions}");
        if let Some(place) = call.places[1].as_ref().or(call.places[0].as_ref()) {
            let _ = writeln!(out, "  texts: `semilla expand {place}`");
        }
        out
    }

    /// [R147-2] The direct changes of a call: each statement with its kind, or `none`.
    fn direct(call: &CallResult) -> String {
        let lines: Vec<String> = call
            .direct
            .iter()
            .map(|direct| {
                let what = match &direct.kind {
                    DirectKind::Definition(path) => format!("the definition of the macro `{path}` changes"),
                    DirectKind::ProcCrate(name) => format!("the code of the proc macro crate `{name}` changes"),
                    DirectKind::Input => "the input of the call changes".to_string(),
                };
                format!("[{}] {what}", direct.statement)
            })
            .collect();
        if lines.is_empty() { "none".to_string() } else { lines.join("; ") }
    }

    /// [R147-3] The items that a call makes: the count of the kept ones, and each new and each
    /// removed one.
    fn items(call: &CallResult) -> String {
        let items = &call.items;
        let mut parts = vec![format!("{} kept", items.kept)];
        let list = |word: &str, names: &[String]| {
            let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
            format!("{word} {}", names.join(", "))
        };
        if !items.new.is_empty() {
            parts.push(list("new", &items.new));
        }
        if !items.removed.is_empty() {
            parts.push(list("removed", &items.removed));
        }
        parts.join("; ")
    }
}
