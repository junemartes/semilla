//! Admission rules for intents in the upstream corpus.

use crate::intent::{Entry, Op, Parser};
use crate::set::SetList;

impl SetList {
    /// Parse each registered intent and check how it explains changes to existing files.
    ///
    /// # Errors
    /// Returns the intent path and the first rule violation, parse error or read error.
    pub fn check_file_explanations(&self) -> Result<(), String> {
        self.rows.iter().try_for_each(|row| {
            let path = self.dir.join(&row.intent);
            std::fs::read_to_string(&path)
                .map_err(|error| error.to_string())
                .and_then(|text| Admission::check(&Parser::parse(&text), false))
                .map_err(|error| format!("{}: {error}", path.display()))
        })
    }
}

struct Admission;

impl Admission {
    fn check(entries: &[Entry], explained: bool) -> Result<(), String> {
        entries.iter().try_for_each(|entry| match entry {
            Entry::Step { text, body, .. } => Self::check(body, !text.trim().is_empty()),
            Entry::In { body, .. } | Entry::Files { body, .. } | Entry::Bind { body, .. } => Self::check(body, explained),
            Entry::Error { line, message } => Err(format!("intent line {line}: {message}")),
            Entry::Stmt(stmt) => match &stmt.op {
                Op::ChangeFile(path)
                | Op::MoveFile {
                    from: path, changed: true, ..
                } => Err(format!(
                    "intent line {}: explain the changes inside {path:?} with a checked operation",
                    stmt.line
                )),
                Op::FileHunks { path, .. } if !explained => Err(format!(
                    "intent line {}: place the changed hunks of {path:?} under a step that explains them",
                    stmt.line
                )),
                op => Self::check(op.inner(), explained),
            },
        })
    }
}

#[cfg(test)]
#[path = "tests_admission.rs"]
mod tests_admission;
