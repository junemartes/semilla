//! The properties of a case whose step has a tree intent file (design 138).
//!
//! - [R138-8] Each reader of the stored step prints no statement of the typed form to paste, no
//!   `new_construct`, no proposal of Semilla, no node "mapped by Semilla", and no line "no intent
//!   file".
//! - [R143-10] The runner does not compare the step with the file and the same step with no
//!   intent file: the graph compare pairs the points of a body by the pairs of the file (R142-1),
//!   and a body that a statement lists has the equal-MIR check (R143-1), so the two runs differ
//!   by design where the run with no file uses the syntax match of Semilla.

use std::path::Path;

use super::Work;

/// The words of the timing line of the syntax match of Semilla (`semilla_syntax::MATCH_RUNS`).
const MATCH_RUNS: &str = "the syntax match of Semilla";

/// The words that a reader of a step with a tree intent file never prints, joined by `|`.
const TYPED_WORDS: &str = "new_construct|proposed by Semilla|mapped by Semilla|no intent file";

/// The readers of a stored step, each as the words of a `semilla` command, joined by `|`. The
/// word `MD` is the path of the Markdown file of `review`.
const READERS: &str = "status|status --verbose|remaining|remaining --full|remaining --json|expand --step 0|verify|verify --json|review --md MD";

/// The work folder of a case and the folder of its accepted step.
pub(super) struct TreeCase<'w> {
    pub(super) work: &'w mut Work,
    pub(super) first: &'w Path,
}

impl TreeCase<'_> {
    /// [R138-8] The problems of the output of each reader.
    pub(super) fn reader_problems(&mut self) -> Result<Vec<String>, String> {
        let md = self.first.join("review.md");
        let mut problems = Vec::new();
        for reader in READERS.split('|') {
            let args: Vec<String> = reader
                .split_whitespace()
                .map(|word| if word == "MD" { md.display().to_string() } else { word.to_string() })
                .collect();
            super::NO_WORKER.with(|flag| flag.set(true));
            let run = self.work.semilla(self.first, &args);
            super::NO_WORKER.with(|flag| flag.set(false));
            let mut text = run?.all();
            if args[0] == "review" {
                text.push_str(&std::fs::read_to_string(&md).unwrap_or_default());
            }
            problems.extend(
                TreeCase::typed_lines(&text)
                    .into_iter()
                    .map(|line| format!("`semilla {reader}` prints `{line}`")),
            );
        }
        Ok(problems)
    }

    /// [R142-6] The problem of a check of the stored step that runs the syntax match of Semilla:
    /// `semilla verify` with the timing lines has no count of it.
    pub(super) fn match_problems(&mut self) -> Result<Vec<String>, String> {
        super::TIMED.with(|flag| flag.set(true));
        let run = self.work.semilla(self.first, &["verify".to_string()]);
        super::TIMED.with(|flag| flag.set(false));
        let run = run?;
        Ok(run
            .stderr
            .lines()
            .filter(|line| line.starts_with("[timing]") && line.contains(MATCH_RUNS))
            .map(|line| format!("a check of a step with a tree intent file runs the syntax match of Semilla: {line}"))
            .collect())
    }

    /// The lines of a text with a word of the typed form or a statement to paste.
    fn typed_lines(text: &str) -> Vec<String> {
        text.lines()
            .filter(|line| TYPED_WORDS.split('|').any(|word| line.contains(word)) || TreeCase::has_paste(line))
            .map(|line| line.chars().take(160).collect())
            .collect()
    }

    /// True if a line has a statement of the typed form to paste: `s.NAME(ARGS);` as the text of
    /// the line or of a code span (after a backtick), where the arguments end at the matching
    /// `)` and a `;` follows. Code inside a statement of the intent file (`{ s.push(x); }`) or
    /// inside a graph line (`n += s.len() as u32`) is no statement to paste.
    fn has_paste(line: &str) -> bool {
        line.match_indices("s.").any(|(at, _)| {
            let own = line[..at].trim().is_empty() || line[..at].ends_with('`');
            let name: String = line[at + 2..].chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').collect();
            let rest = &line[at + 2 + name.len()..];
            own && !name.is_empty() && TreeCase::statement_end(rest)
        })
    }

    /// True if the text starts with `(`, and the `)` that closes it has `;` after it. A `(` or
    /// a `)` inside a string literal does not count.
    fn statement_end(text: &str) -> bool {
        if !text.starts_with('(') {
            return false;
        }
        let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
        for (at, c) in text.char_indices() {
            match (quoted, escaped, c) {
                (true, true, _) => escaped = false,
                (true, false, '\\') => escaped = true,
                (_, false, '"') => quoted = !quoted,
                (false, _, '(') => depth += 1,
                (false, _, ')') if depth == 1 => return text[at + 1..].starts_with(';'),
                (false, _, ')') => depth -= 1,
                _ => {}
            }
        }
        false
    }
}

#[test]
fn the_reader_property_finds_each_typed_line() {
    let text =
        "to confirm it: `s.added(\"shop::x\", \"\");`\n  n1 mapped by Semilla (a pair)\nthe items.len() of s.lines\n[1] rewrite { s.x } => { s.y }\n";
    let found = TreeCase::typed_lines(text);
    assert_eq!(found.len(), 2, "{found:?}");
    // Negative: a field or a method of a value whose name ends with `s` is no statement.
    assert_eq!(TreeCase::typed_lines("items.len()\nfacts.push(x)\n"), Vec::<String>::new());
    // Negative: code in a graph line or in a statement of the intent file is no statement to
    // paste; a statement with a `)` in a string is one.
    let code = "  + arrow check `overflow: n += s.len() as u32` (src/lib.rs:10) → return (ok)\n[1] replace { s.push(x); } => { s.push(y); }\n";
    assert_eq!(TreeCase::typed_lines(code), Vec::<String>::new());
    assert!(TreeCase::has_paste("  s.rewritten(\"f(a)\", \"x\");"));
}
