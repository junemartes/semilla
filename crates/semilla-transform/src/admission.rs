//! Admission rules for intents submitted for review.

use crate::intent::{Entry, Op, Parser};
use crate::set::SetList;

impl SetList {
    /// Parse each registered intent and check how it explains changes to existing files.
    ///
    /// # Errors
    /// Returns the intent path and the first rule violation, parse error or read error.
    pub fn check_file_explanations(&self) -> Result<(), String> {
        self.rows.iter().try_for_each(|row| Self::check_intent(&self.dir.join(&row.intent)))
    }

    /// Check a proposed intent before its revisions or registration exist.
    ///
    /// # Errors
    /// Returns the path and the first rule violation, parse error or read error.
    pub fn check_intent(path: &std::path::Path) -> Result<(), String> {
        std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| Admission::check(&Parser::parse(&text, crate::regions::Intent::lang_of_paths(&text)), false))
            .map_err(|error| format!("{}: {error}", path.display()))
    }
}

struct Admission;

impl Admission {
    fn check(entries: &[Entry], explained: bool) -> Result<(), String> {
        Self::entries(entries, explained)?;
        let mut statements = Vec::new();
        Entry::stmts(entries, &mut statements);
        if statements.is_empty() {
            return Err("include a statement under a step that explains it".into());
        }
        Ok(())
    }

    fn entries(entries: &[Entry], explained: bool) -> Result<(), String> {
        entries.iter().try_for_each(|entry| match entry {
            Entry::Step { text, body, line } => {
                if text.trim().is_empty() {
                    return Err(format!("intent line {line}: place each statement under a step that explains it"));
                }
                Self::check(body, true)
            }
            Entry::In { body, .. } | Entry::Files { body, .. } | Entry::Bind { body, .. } => Self::entries(body, explained),
            Entry::Error { line, message } => Err(format!("intent line {line}: {message}")),
            Entry::Stmt(stmt) => match &stmt.op {
                Op::ChangeFile(path)
                | Op::MoveFile {
                    from: path, changed: true, ..
                } => Err(format!(
                    "intent line {}: explain the changes inside {path:?} with a checked operation",
                    stmt.line
                )),
                _ if !explained => Err(format!("intent line {}: place each statement under a step that explains it", stmt.line)),
                op => Self::entries(op.inner(), explained),
            },
        })
    }
}

#[cfg(test)]
#[path = "tests_admission.rs"]
mod tests_admission;
