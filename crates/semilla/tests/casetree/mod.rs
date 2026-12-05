//! The properties of a case whose step has a tree intent file (design 138).
//!
//! - [R138-8] Each reader of the stored step prints no statement of the typed form to paste, no
//!   `new_construct`, no proposal of Semilla, no node "mapped by Semilla", and no line "no intent
//!   file".
//! - [R152-6] The review of the product prints each changed line of the review view of the
//!   library: the signed lines of code under the statements of `semilla review` on the terminal
//!   and in its Markdown (in `diff` code blocks) are the signed lines of code of the view that
//!   `semilla step` prints, each as many times.
//! - [R154-1] Each graph change of a body shows one time in the judgment of the step (`semilla
//!   verify --json`): the graph change lines under the statements of the body and in the group
//!   of the lines that no printed statement shows are the full list of the graph changes of the
//!   body, each one time.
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
            let run = run?;
            if reader == "verify --json" {
                graph.extend(TreeCase::graph_problems(&run.stdout));
            }
            let mut text = run.all();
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

    /// [R154-1] The problems of the graph changes in the judgment of the JSON text of `semilla
    /// verify --json`: for each body with a compiled difference in a statement, the graph change
    /// lines under the statements and in the group of the lines that no printed statement shows
    /// (`left`), with no mark `(with [S])`, are each line of the graph changes of the body in the
    /// flow report (`differences[].graph`), each one time.
    fn graph_problems(json: &str) -> Vec<String> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return vec!["`semilla verify --json` prints no JSON text".to_string()];
        };
        let steps = value["steps"].as_array().map_or(&[][..], Vec::as_slice);
        steps
            .iter()
            .filter(|step| step["tree"]["judgment"].is_object())
            .flat_map(|step| TreeCase::judgment_problems(&step["tree"]["judgment"], &step["step"]))
            .collect()
    }

    /// The problems of the graph changes of one judgment.
    fn judgment_problems(judgment: &serde_json::Value, step: &serde_json::Value) -> Vec<String> {
        let texts = |value: &serde_json::Value| -> Vec<String> {
            value
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(|text| text.as_str().map(str::to_string))
                .collect()
        };
        let statements = judgment["statements"].as_array().map_or(&[][..], Vec::as_slice);
        let blocks: Vec<String> = statements
            .iter()
            .flat_map(|statement| texts(&statement["bodies"]))
            .chain(texts(&judgment["left"]))
            .collect();
        let mut shown: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
        for block in &blocks {
            TreeCase::shown_lines(block, &mut shown);
        }
        let differences = judgment["differences"].as_array().map_or(&[][..], Vec::as_slice);
        let mut problems: Vec<String> = differences
            .iter()
            .filter(|difference| difference["class"] == "Direct")
            .filter_map(|difference| {
                let body = difference["body"].as_str().unwrap_or_default();
                let name = body.split("::{removed by the intent file}").next().unwrap_or(body);
                let key = format!("`{name}` ({})", difference["place"].as_str().unwrap_or_default());
                let mut full = texts(&difference["graph"]);
                let mut lines = shown.remove(&key).unwrap_or_default();
                full.sort();
                lines.sort();
                (full != lines)
                    .then(|| format!("`semilla verify --json` step {step}: the judgment shows {lines:?} for {key}; its graph changes are {full:?}"))
            })
            .collect();
        problems.extend(
            shown.into_iter().filter(|(_, lines)| !lines.is_empty()).map(|(key, lines)| {
                format!("`semilla verify --json` step {step}: {key} shows {lines:?} and has no compiled difference in a statement")
            }),
        );
        problems
    }

    /// Adds the graph change lines of one text of a body to the lines of its key `` `NAME`
    /// (PLACE)``: the lines after the first line that start with six spaces, with no indent of
    /// the text (four spaces) and no mark `(with [S])`.
    fn shown_lines(block: &str, shown: &mut std::collections::BTreeMap<String, Vec<String>>) {
        let mut lines = block.lines();
        let head = lines.next().unwrap_or_default();
        let from = head.find('`').unwrap_or(0);
        let key = head[from..].split("): ").next().unwrap_or_default();
        let graph = lines
            .filter_map(|line| line.strip_prefix("    "))
            .filter(|line| line.starts_with("  "))
            .map(|line| match line.rsplit_once(" (with [") {
                Some((text, mark)) if mark.ends_with("])") => text.to_string(),
                _ => line.to_string(),
            });
        shown.entry(format!("{key})")).or_default().extend(graph);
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
fn the_graph_property_compares_the_shown_lines_with_the_full_list() {
    let judgment = |one: &str, two: &str| {
        serde_json::json!({"steps": [{"step": 0, "tree": {"judgment": {
            "statements": [{"bodies": [one]}, {"bodies": [two]}],
            "differences": [{"body": "k::f", "place": "src/lib.rs:1", "class": "Direct",
                "graph": ["  + call `g`", "  + arrow call `g` → return"]}],
        }}}]})
        .to_string()
    };
    let one = "`k::f` (src/lib.rs:1): graph changes: +1 call\n      + call `g` (with [2])\n    1 more under [2]";
    let two = "`k::f` (src/lib.rs:1): graph changes: +1 call\n      + arrow call `g` → return\n    1 more under [1]";
    assert_eq!(TreeCase::graph_problems(&judgment(one, two)), Vec::<String>::new());
    // Negative: a lost line, also when each count loses it too.
    let lost = "`k::f` (src/lib.rs:1): graph changes: +1 call";
    let problems = TreeCase::graph_problems(&judgment(one.split("\n    1 more").next().unwrap_or(one), lost));
    assert!(problems.len() == 1 && problems[0].contains("its graph changes are"), "{problems:?}");
    // Negative: the full list under each of the two statements.
    let full = "`k::f` (src/lib.rs:1): graph changes: +1 call\n      + call `g`\n      + arrow call `g` → return";
    assert_eq!(TreeCase::graph_problems(&judgment(full, full)).len(), 1);
}
