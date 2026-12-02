//! [R130-1] The result of a statement of the agent that has a text and no form of the code: a
//! sentence on a place (`changed`, `--change`, `#[change(P, reason = …)]`), a fact of a manifest
//! (R130-3), and a new construct (R130-4).
//!
//! A line of a Rust file is stated only by a statement whose form Semilla checks on the syntax
//! trees. So a text on Rust code is a note: it shows next to the entries of its place, and it
//! covers no line. A text on a file that is not Rust code states the lines of that file.

use semilla_core::report::{AgentFact, MethodStatement};
use semilla_intent::methods::Call;

use crate::StepInput;
use crate::manifest::{self, Statement};

/// One statement with a text: the call of the intent file and the input of the step.
pub(crate) struct Text<'a> {
    pub input: &'a StepInput<'a, 'a>,
    pub call: &'a Call,
}

impl Text<'_> {
    /// [R130-1] True if the place of the call is Rust code: a path, an item or a module of the
    /// item tree, or a file that a tree names Rust code. A file that is not Rust code is a file
    /// of a tree that no tree names Rust code (its name, a target or a module of cargo, a file of
    /// Rust code that the loader does not parse).
    pub(crate) fn on_rust(&self) -> bool {
        let trees = [self.input.before, self.input.after];
        let other_file = |text: &str| {
            let file = text.split_once(": ").map_or(text, |(file, _)| file).trim().trim_start_matches("./");
            trees.iter().any(|tree| tree.files.contains_key(file)) && !trees.iter().any(|tree| tree.is_rust_file(file))
        };
        self.call.strings.is_empty() || !self.call.strings.iter().all(|text| other_file(text))
    }

    /// The result of the statement, with the text of the check of its place (`holds: …`).
    pub(crate) fn result(&self, agent: &mut AgentFact, entry: &mut MethodStatement, place: &str) {
        if Statement::kind(&self.call.method).is_some() {
            return self.manifest(agent, entry);
        }
        if let Some(kind) = crate::treeforms::Kind::of(&self.call.method) {
            return self.tree_form(kind, agent, entry);
        }
        if !self.call.construct.is_empty() {
            entry.result = "new construct".into();
            entry.check = format!(
                "the place has an edit ({place}); no form states its lines, and Semilla does not check them (R130-4); the construct: \"{}\"",
                self.call.construct
            );
            entry.judgment = "not decided: no form".into();
            return;
        }
        if self.on_rust() {
            Self::removed(entry);
            return;
        }
        entry.result = "stated".into();
        entry.check = format!("a text on a file that is not Rust code ({place})");
        entry.judgment = "not decided: a text has no form check".into();
    }

    /// [R130-1] A text on Rust code is not a statement of the language: the result `removed`,
    /// the message, no line, and no reject of the step.
    pub(crate) fn removed(entry: &mut MethodStatement) {
        entry.result = "removed".into();
        entry.check = String::new();
        entry.cause = semilla_core::explain::REMOVED_TEXT.into();
        entry.judgment = String::new();
    }

    /// [R132-1] [R132-3] True for a statement with a check of its own: a new construct, a fact of
    /// a manifest, or a form with a check on the syntax trees.
    pub(crate) fn has_check(call: &Call) -> bool {
        !call.construct.is_empty() || Statement::kind(&call.method).is_some() || crate::treeforms::Kind::of(&call.method).is_some()
    }

    /// The place of a form: the string of the agent, or the path with no version.
    fn place(&self) -> String {
        self.call.strings.first().cloned().unwrap_or_else(|| {
            let item = self.call.items.first().map_or("", String::as_str);
            item.strip_prefix("after::")
                .or_else(|| item.strip_prefix("before::"))
                .unwrap_or(item)
                .to_string()
        })
    }

    /// [R132-1] [R132-3] The check of a form on the two syntax trees: the form holds and states
    /// the lines of its code, or the statement is false with the cause.
    fn tree_form(&self, kind: crate::treeforms::Kind, agent: &mut AgentFact, entry: &mut MethodStatement) {
        let place = self.place();
        let form = crate::treeforms::TreeForm {
            kind,
            trees: [self.input.before, self.input.after],
            place: &place,
            code: &self.call.code,
        };
        match form.check() {
            Ok(stated) => {
                entry.result = "the form holds".into();
                entry.check = stated.check;
                entry.lines = stated.lines;
                entry.judgment = "not decided: a form on the syntax trees has no compare of the compiled code".into();
            }
            Err(crate::treeforms::Miss::False(cause)) => {
                agent.holds = false;
                agent.result = format!("false: {cause}");
                entry.result = "false".into();
                entry.cause = cause;
            }
            // [R132-11] A form that needs a record that a tree does not have yet waits: it is not
            // false, it states no line, and it does not reject the step.
            Err(crate::treeforms::Miss::Waits(cause)) => {
                agent.holds = false;
                agent.result = format!("{}: {cause}", semilla_core::doctests::WAITS);
                entry.result = semilla_core::doctests::WAITS.into();
                entry.cause = cause;
            }
        }
    }

    /// [R130-3] The check of a fact of a manifest on the two parsed manifests: the form holds
    /// and states the lines of the facts, or the statement is false with the cause.
    fn manifest(&self, agent: &mut AgentFact, entry: &mut MethodStatement) {
        let name = self.call.items.first().map_or("", |item| item.trim_matches('"'));
        let facts = manifest::facts([self.input.before, self.input.after]);
        match (Statement {
            method: &self.call.method,
            name,
        })
        .check(&facts)
        {
            Ok(found) => {
                entry.result = "the form holds".into();
                entry.check = found.iter().map(|fact| fact.text()).collect::<Vec<_>>().join("; ");
                entry.lines = semilla_core::report::Position::normal(found.iter().flat_map(|fact| fact.lines.iter().cloned()).collect());
                entry.judgment = "not decided: a fact of the manifests has no compiled code".into();
            }
            Err(cause) => {
                agent.holds = false;
                agent.result = format!("false: {cause}");
                entry.result = "false".into();
                entry.cause = cause;
            }
        }
    }
}
