//! [R118-5] The text of `semilla expand --macros`: each macro call with a difference of
//! expanded code, the count of its differences by class, and one example of each class with
//! its old and new code and its data. Each name is a source path with its file and line.
//! [R147-2] Each call names the statements of the tree intent file that change it directly.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::{CallResult, Class, Difference, DirectKind, Outcome};

impl Outcome {
    /// The text of the outcome.
    #[must_use]
    pub fn text(&self) -> String {
        // One call of the source in two units (a library and its test unit) with equal data is
        // one call of the text.
        let mut seen = std::collections::BTreeSet::new();
        let calls: Vec<String> = self.calls.iter().map(Self::call).filter(|text| seen.insert(text.clone())).collect();
        let mut out = format!(
            "Macro calls with a difference of expanded code: {} (design 118: data only; no result of the step reads it)\n",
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
        let place = match &call.places {
            [Some(old), Some(new)] if old == new => new.clone(),
            [Some(old), Some(new)] => format!("{new} (old: {old})"),
            [None, Some(new)] => format!("{new} (added)"),
            [Some(old), None] => format!("{old} (removed)"),
            [None, None] => "no place in the source".to_string(),
        };
        let mut by_class: BTreeMap<Class, Vec<&Difference>> = BTreeMap::new();
        for difference in &call.differences {
            by_class.entry(difference.class).or_default().push(difference);
        }
        let counts: Vec<String> = by_class.iter().map(|(class, list)| format!("{} {}", list.len(), class.text())).collect();
        let examples: String = by_class.iter().map(|(class, list)| Self::example(*class, list.len(), list[0])).collect();
        format!(
            "\n`{}` at {place}\n  direct changes: {}\n  differences: {}\n{examples}",
            call.name,
            Self::direct(call),
            counts.join(", ")
        )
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

    fn example(class: Class, count: usize, difference: &Difference) -> String {
        let mut out = format!("  {} (1 of {count}):\n", class.text());
        let code = |text: &str| {
            if text.is_empty() {
                "(no node)".to_string()
            } else {
                text.replace('\n', "\n         ")
            }
        };
        let _ = writeln!(out, "    old: {}", code(&difference.texts[0]));
        let _ = writeln!(out, "    new: {}", code(&difference.texts[1]));
        let mut origins: Vec<String> = difference
            .origins
            .iter()
            .map(|origin| {
                let side = if origin.side == 0 { "old" } else { "new" };
                let what = match (origin.copy, origin.changed) {
                    (true, true) => "a copy of a changed range",
                    (true, false) => "a copy of an unchanged range",
                    (false, _) => "not a copy (other text at the place)",
                };
                format!("{side} {}: {what}", origin.place)
            })
            .collect();
        origins.sort();
        origins.dedup();
        let list = |items: &[String]| if items.is_empty() { "none".to_string() } else { items.join("; ") };
        let _ = writeln!(out, "    origins: {}", list(&origins));
        let _ = writeln!(out, "    chain: {}", list(&difference.chain));
        let _ = writeln!(out, "    changed definitions: {}", list(&difference.definitions));
        let _ = writeln!(out, "    changed inputs: {}", list(&difference.inputs));
        out
    }
}
