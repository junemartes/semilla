//! The block "what it proves" of a step: one entry for each statement of the intent files.

use crate::explain::{Explained, Group, Line};
use crate::report::{MethodStatement, StepReport};

/// The entry of one statement: the statement and the changed lines that only it explains.
pub(super) struct StatementEntry<'a> {
    report: &'a StepReport,
    statement: &'a MethodStatement,
    lines: Vec<&'a Line>,
}

impl<'a> StatementEntry<'a> {
    pub(super) fn new(report: &'a StepReport, explained: &'a Explained, statement: &'a MethodStatement) -> Self {
        let lines = explained
            .lines
            .iter()
            // [R123-11] A line that a second entry or statement explains too is not its alone.
            // [R130-8] A manifest form explains only the lines of its own facts, also when a
            // second form on the same manifest is the same fact of the agent.
            .filter(|line| {
                !statement.id.is_empty()
                    && line.by == statement.id
                    && !line.shared
                    && matches!(line.group, Group::Form | Group::Sentence | Group::Construct)
                    && (statement.lines.is_empty()
                        || statement
                            .lines
                            .iter()
                            .any(|own| own.file == line.file && own.old == line.old && own.start <= line.line && line.line <= own.end))
            })
            .collect();
        Self { report, statement, lines }
    }

    /// Pushes the first line, at most three lines below it, and the line of the causes.
    pub(super) fn push_to(&self, out: &mut Vec<String>) {
        out.push(self.head());
        let mut below = self.below();
        below.truncate(3);
        out.extend(below);
        // [R106.22-2] What the statement causes: after the three lines, so it never hides one.
        if !self.statement.causes.is_empty() {
            out.push(format!("    causes: {}", self.statement.causes));
        }
    }

    /// The first six places of the lines, and a count of the rest.
    fn places(&self) -> Vec<String> {
        let mut places: Vec<String> = self
            .lines
            .iter()
            .take(6)
            .map(|line| format!("{}:{}{}", line.file, if line.old { "-" } else { "" }, line.line))
            .collect();
        if self.lines.len() > 6 {
            places.push(format!("and {} more", self.lines.len() - 6));
        }
        places
    }

    /// The group and the id of the statement in parentheses, or an empty text for none.
    fn names(&self) -> String {
        let statement = self.statement;
        let names: Vec<String> = [
            (!statement.group.is_empty()).then(|| format!("group `{}`", statement.group)),
            (!statement.id.is_empty()).then(|| statement.id.clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        if names.is_empty() {
            String::new()
        } else {
            format!(" ({})", names.join(", "))
        }
    }

    /// The text after the result: the lines that only the statement explains.
    fn only(&self) -> String {
        let places = self.places();
        if self.statement.result == "shown" {
            String::new()
        } else if self.lines.first().is_some_and(|line| line.group == Group::Construct) {
            // [R130-4] The lines of a new construct are not explained: no form states them.
            format!("; no form states its {} changed line(s): {}", self.lines.len(), places.join(", "))
        } else if places.is_empty() {
            "; only it explains 0 changed line(s)".to_string()
        } else {
            format!("; only it explains {} changed line(s): {}", self.lines.len(), places.join(", "))
        }
    }

    fn head(&self) -> String {
        let statement = self.statement;
        let names = self.names();
        let only = self.only();
        format!(
            "  {} at {}:{}{names}: {}{only}",
            statement.method, statement.file, statement.line, statement.result
        )
    }

    /// The lines below the first line, before the limit of three.
    fn below(&self) -> Vec<String> {
        let statement = self.statement;
        let mut below: Vec<String> = Vec::new();
        if !statement.check.is_empty() {
            below.push(format!("    check: {}", self.check()));
        }
        if !statement.cause.is_empty() {
            below.push(format!("    cause: {}", statement.cause));
        }
        if !statement.judgment.is_empty() {
            below.push(format!("    judgment: {}", statement.judgment));
        }
        below.extend(statement.notes.iter().map(|note| format!("    {note}")));
        below
    }

    /// The check text, with the binding of the holes at the first site from the entry of the
    /// statement. Only a pair of code has holes; a binding is on one line.
    fn check(&self) -> String {
        let statement = self.statement;
        let binding = self
            .report
            .facts
            .iter()
            .filter(|fact| statement.check.contains("closure pair fits") && fact.source.contains(&statement.id))
            .find_map(|fact| {
                fact.check
                    .split_once("at the first site ")
                    .map(|(_, rest)| rest.split("; ").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))
            });
        match binding {
            Some(binding) if !statement.check.contains("at the first site") && !binding.is_empty() => {
                match statement.check.split_once("; case table: ") {
                    Some((head, table)) => format!("{head}; at the first site {binding}; case table: {table}"),
                    None => format!("{}; at the first site {binding}", statement.check),
                }
            }
            _ => statement.check.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }
}
