//! The properties of a case whose step has a tree intent file (design 138).
//!
//! - [R138-8] Each reader of the stored step prints no statement of the typed form to paste, no
//!   `new_construct`, no proposal of Semilla, no node "mapped by Semilla", and no line "no intent
//!   file".
//! - [R152-6] The review of the product prints each changed line of the review view of the
//!   library: the signed lines of code under the statements of `semilla review` on the terminal
//!   and in its Markdown (in `diff` code blocks) are the signed lines of code of the view that
//!   `semilla step` prints, each as many times.
//! - [R154-1] Each graph change of a body shows one time in the judgment of each statement of
//!   `semilla verify`: under each statement of the body, the graph changes that it shows and the
//!   count `N more under [S]` add up to the same total, and the statements show that total
//!   together.
//! - [R143-10] The runner does not compare the step with the file and the same step with no
//!   intent file: a step with no tree intent file has no check (R144-1).

use std::path::Path;

use super::Work;

/// The words that a reader of a step with a tree intent file never prints, joined by `|`.
const TYPED_WORDS: &str = "new_construct|proposed by Semilla|mapped by Semilla|no intent file";

/// The readers of a stored step, each as the words of a `semilla` command, joined by `|`. The
/// word `MD` is the path of the Markdown file of `review`.
const READERS: &str = "status|status --verbose|expand --step 0|verify|verify --json|review --md MD --print";

/// The problems of the readers of a stored step, by property.
pub(super) struct Problems {
    /// [R138-8] The lines of the typed form.
    pub(super) typed: Vec<String>,
    /// [R152-6] The lines of the review.
    pub(super) review: Vec<String>,
    /// [R154-1] The graph changes in the judgment.
    pub(super) graph: Vec<String>,
}

/// The work folder of a case and the folder of its accepted step.
pub(super) struct TreeCase<'w> {
    pub(super) work: &'w mut Work,
    pub(super) first: &'w Path,
    /// The output of the accepted step: it holds the review view of the library.
    pub(super) step: &'w str,
}

impl TreeCase<'_> {
    /// [R138-8] The problems of the output of each reader, and [R152-6] the problems of the
    /// lines of the review.
    /// [R154-1] The third list has the problems of the graph changes in the judgment.
    pub(super) fn reader_problems(&mut self) -> Result<Problems, String> {
        let md = self.first.join("review.md");
        let (mut problems, mut review, mut graph) = (Vec::new(), Vec::new(), Vec::new());
        for reader in READERS.split('|') {
            let args: Vec<String> = reader
                .split_whitespace()
                .map(|word| if word == "MD" { md.display().to_string() } else { word.to_string() })
                .collect();
            super::NO_WORKER.with(|flag| flag.set(true));
            let run = self.work.semilla(self.first, &args);
            super::NO_WORKER.with(|flag| flag.set(false));
            let mut text = run?.all();
            if reader == "verify" {
                graph.extend(TreeCase::graph_problems(&text));
            }
            if args[0] == "review" {
                let markdown = std::fs::read_to_string(&md).unwrap_or_default();
                review.extend(TreeCase::review_problems(self.step, &text, &markdown));
                text.push_str(&markdown);
            }
            problems.extend(
                TreeCase::typed_lines(&text)
                    .into_iter()
                    .map(|line| format!("`semilla {reader}` prints `{line}`")),
            );
        }
        Ok(Problems {
            typed: problems,
            review,
            graph,
        })
    }

    /// [R154-1] The problems of the graph changes in the judgment of a text: a body whose
    /// statements give different totals (the changes that a statement shows and the count of the
    /// line `N more under`), or whose statements show the changes a different number of times
    /// than that total.
    fn graph_problems(text: &str) -> Vec<String> {
        let mut statements: std::collections::BTreeMap<String, Vec<(usize, usize)>> = std::collections::BTreeMap::new();
        let mut body = String::new();
        let judgment = text.lines().skip_while(|line| !line.contains("judgment of each statement"));
        for line in judgment
            .take_while(|line| !line.trim_start().starts_with("map check:"))
            .map(str::trim_start)
        {
            TreeCase::graph_line(line, &mut body, &mut statements);
        }
        statements
            .into_iter()
            .filter_map(|(body, counts)| {
                let totals: Vec<usize> = counts.iter().map(|(own, more)| own + more).collect();
                let shown: usize = counts.iter().map(|(own, _)| own).sum();
                (totals.iter().any(|total| *total != shown)).then(|| {
                    format!(
                        "`semilla verify`: the statements of {body} show {shown} graph change line(s); the total under each statement: {totals:?}"
                    )
                })
            })
            .collect()
    }

    /// Reads one line of the judgment: a `differs:` line starts a body under its statement, a
    /// graph change line (`+`, `−`, `~`, or `moved` for a point that moves to a different body
    /// of its item) and a line `N more under` add to the counts of that body.
    fn graph_line(line: &str, body: &mut String, statements: &mut std::collections::BTreeMap<String, Vec<(usize, usize)>>) {
        if line.starts_with('[') || line.starts_with("equal: ") {
            body.clear();
        }
        if let Some(rest) = line.strip_prefix("differs: ") {
            *body = rest.split("): ").next().unwrap_or(rest).to_string();
            statements.entry(body.clone()).or_default().push((0, 0));
        }
        let Some(counts) = statements.get_mut(body.as_str()).and_then(|list| list.last_mut()) else {
            return;
        };
        let more = line.strip_suffix(char::is_whitespace).unwrap_or(line).split_once(" more under [");
        match more.map(|(count, _)| count.parse::<usize>()) {
            Some(Ok(count)) => counts.1 += count,
            _ if ["+ ", "− ", "~ ", "moved "].iter().any(|sign| line.starts_with(sign)) => counts.0 += 1,
            _ => {}
        }
    }

    /// [R152-6] The problems of the review of the product: the signed lines of code of the
    /// terminal text and of the `diff` blocks of the Markdown differ from those of the view of
    /// the library in the output of the step.
    fn review_problems(step: &str, terminal: &str, markdown: &str) -> Vec<String> {
        let view = step.split_once("\nreview view:\n").map_or("", |(_, view)| view);
        let mut fenced = false;
        let diff_blocks = markdown.lines().filter(|line| {
            let fence = line.starts_with("```");
            let open = fence && line.trim_start_matches('`') == "diff";
            fenced = (fenced || open) && !(fenced && fence);
            fenced && !fence
        });
        let expected = TreeCase::signed(view.lines());
        [("the terminal text", TreeCase::signed(terminal.lines())), ("the Markdown", TreeCase::signed(diff_blocks))]
            .into_iter()
            .filter(|(_, lines)| *lines != expected)
            .map(|(form, lines)| {
                let missing = expected.iter().find(|line| !lines.contains(line));
                let extra = lines.iter().find(|line| !expected.contains(line));
                format!(
                    "`semilla review --md` prints in {form} {} signed lines of code, the view of the step {}; the first missing: {missing:?}; the first extra: {extra:?}",
                    lines.len(),
                    expected.len()
                )
            })
            .collect()
    }

    /// The signed lines of code of a text (`+  12  CODE`, `-   3 [1][2]  CODE`) with no indent,
    /// sorted: two lists compare as multisets.
    fn signed<'t>(lines: impl Iterator<Item = &'t str>) -> Vec<String> {
        let mut found: Vec<String> = lines
            .map(str::trim_start)
            .filter(|line| {
                let rest = line.strip_prefix(['+', '-']).map_or("", str::trim_start);
                let digits = rest.chars().take_while(char::is_ascii_digit).count();
                digits > 0 && rest[digits..].chars().next().is_none_or(|c| c == ' ')
            })
            .map(str::to_string)
            .collect();
        found.sort();
        found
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

#[test]
fn the_review_property_finds_a_missing_and_an_extra_line() {
    let step = "accepted\n\nreview view:\nstep \"s\"\n  [1] rewrite { 2 } => { 3 }\n      -    2  a(2)\n      +    2 [1][2]  a(3)\n";
    let terminal = "step 0  \"s\"\n    [1] rewrite { 2 } => { 3 }\n        -    2  a(2)\n        +    2 [1][2]  a(3)\n          + check `x` (src/lib.rs:2)\nresult: accepted\n";
    let markdown = "#### `[1]`\n\n```diff\n-    2  a(2)\n+    2 [1][2]  a(3)\n```\n\n```text\n+    9  other\n```\n";
    assert_eq!(TreeCase::review_problems(step, terminal, markdown), Vec::<String>::new());
    // Negative: a line that the Markdown leaves out, and a line twice on the terminal.
    let short = markdown.replace("+    2 [1][2]  a(3)\n", "");
    let twice = format!("{terminal}    +    2 [1][2]  a(3)\n");
    let problems = TreeCase::review_problems(step, &twice, &short);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems[0].contains("the terminal text 3 signed lines") && problems[1].contains("first missing: Some(\"+    2 [1][2]  a(3)\")"),
        "{problems:?}"
    );
}

#[test]
fn the_graph_property_finds_a_list_under_two_statements() {
    let one = "judgment of each statement (…):\n  [1] 1 body: 0 with equal compiled code, 1 with a compiled difference\n      differs: `f` (src/lib.rs:1): graph changes: +1 call\n          + call `g` (src/lib.rs:2)\n          + arrow call `g` (src/lib.rs:2) → return (src/lib.rs:3)\n";
    let two = "  [2] 1 body: 0 with equal compiled code, 1 with a compiled difference\n      differs: `f` (src/lib.rs:1): graph changes: +1 call\n";
    let tail = "  map check: 1 compiled difference(s)\n  + other (src/lib.rs:9)\n";
    let split = format!(
        "{}    1 more under [2]\n{two}          + arrow call `g` (src/lib.rs:2) → return (src/lib.rs:3)\n    1 more under [1]\n{tail}",
        one.replace("          + arrow call `g` (src/lib.rs:2) → return (src/lib.rs:3)\n", "")
    );
    assert_eq!(TreeCase::graph_problems(&split), Vec::<String>::new());
    // Negative: the same list under each of the two statements.
    let repeated =
        format!("{one}{two}          + call `g` (src/lib.rs:2)\n          + arrow call `g` (src/lib.rs:2) → return (src/lib.rs:3)\n{tail}");
    let problems = TreeCase::graph_problems(&repeated);
    assert!(problems.len() == 1 && problems[0].contains("show 4 graph change line(s)"), "{problems:?}");
}
