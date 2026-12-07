//! The tests of the clear review view: moved code prints one time, under the statement that
//! moves it, and each changed line prints under each statement that changes a token of it.

use crate::tests_view37::Lib;
use crate::viewfold::ViewFold;

/// A run of statements that moves out of a function into a new function, with an edit on the
/// way, and a parameter `remove` in the old function.
pub(crate) const OLD_EXTRACT: &str = "struct Checker;

impl Checker {
    fn not_run(text: String, kept: &Files, outcome: &Outcome) -> String {
        let left: Vec<&String> = outcome
            .files
            .texts
            .keys()
            .filter(|path| is_rust(path) && !kept.has(path))
            .collect();
        if left.is_empty() {
            return text;
        }
        text
    }
}
";

pub(crate) const NEW_EXTRACT: &str = "struct Checker;

impl Checker {
    fn not_run(text: String, left: &[String]) -> String {
        if left.is_empty() {
            return text;
        }
        text
    }

    fn left_out(kept: &Files, outcome: &Outcome) -> Vec<String> {
        outcome
            .files
            .texts
            .keys()
            .filter(|path| is_rust(path) && !kept.has(path))
            .cloned()
            .collect()
    }
}
";

pub(crate) const INTENT_EXTRACT: &str = "in fn not_run {
    remove { kept: &Files }
    remove { outcome: &Outcome }
    add { left: &[String] }
}
move { let left: Vec<&String> = … ; } => { } to fn left_out in impl { Checker } after { fn not_run … } {
    replace { let left: Vec<&String> = $e.collect(); } => { $e.cloned().collect() }
}
";

/// The lines of the view under statement `stmt`: from its head in the body (its last head) to
/// the next head.
pub(crate) fn under(view: &str, stmt: usize) -> String {
    let head = format!("[{stmt}] ");
    let lines: Vec<&str> = view.lines().collect();
    let start = (0..lines.len())
        .rfind(|k| lines[*k].trim_start().starts_with(&head))
        .unwrap_or(lines.len());
    let end = (start + 1..lines.len())
        .find(|k| {
            let line = lines[*k].trim_start();
            line.starts_with('[') && line[1..].split(']').next().is_some_and(|n| n.parse::<usize>().is_ok()) || line.starts_with("in ")
        })
        .unwrap_or(lines.len());
    lines[start.min(lines.len())..end].join("\n")
}

/// A run that moves into a new function, and a `let` that a second `move` carries into the
/// moved run.
const OLD_TAIL: &str = "struct J;

impl J {
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![];
        let count = |k: u8| k + 1;
        out.push(format!(\"{}\", count(1)));
        out
    }
}
";

const NEW_TAIL: &str = "struct J;

impl J {
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![];
        out.extend(self.tail());
        out
    }

    pub fn tail(&self) -> Vec<String> {
        let count = |k: u8| k + 1;
        let mut out = vec![format!(\"{}\", count(1))];
        out
    }
}
";

const INTENT_TAIL: &str = "in fn lines in impl { J } {
    move { out.push(format!(…)); … out } => { out.extend(self.tail()); out } to fn tail in impl { J } after { pub fn lines … } {
        replace { out.push(format!($..a)); } => { let mut out = vec![format!($..a)]; }
    }
    move { let count = …; } to before { out.push(format!(…)); }
}
";

#[test]
fn a_move_into_code_that_a_different_statement_shows_prints_its_moved_lines() {
    let lib = Lib::of(OLD_TAIL, NEW_TAIL);
    let view = lib.view(INTENT_TAIL, ViewFold::default());
    let last = under(&view, 3);
    assert!(last.contains("moved src/lib.rs:6 "), "{last}\n---\n{view}");
    assert!(last.contains("let count = |k: u8| k + 1;"), "{last}\n---\n{view}");
}
