//! The properties of a case whose step has a tree intent file (design 138).
//!
//! - [R138-8] Each reader of the stored step prints no statement of the typed form to paste, no
//!   `new_construct`, no proposal of Semilla, no node "mapped by Semilla", and no line "no intent
//!   file".
//! - [R141-1] The compare of two bodies is a function of the two bodies: for each pair of bodies
//!   (an old body and a new body) that the step with the file and the same step with no intent
//!   file both compare, with the same pairs of the definitions that the old body names, the
//!   verdict and the graph changes are equal. A pair that only one run
//!   compares is no difference. The runner takes the pairs of each run from the JSON of
//!   `semilla verify --json`: the field `tree.judgment.pairs` of the step with the file, and the
//!   field `compiled.pairs` of the step with no file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::{TREE_INTENT, Work};

/// The words that a reader of a step with a tree intent file never prints, joined by `|`.
const TYPED_WORDS: &str = "new_construct|proposed by Semilla|mapped by Semilla|no intent file";

/// The readers of a stored step, each as the words of a `semilla` command, joined by `|`. The
/// word `MD` is the path of the Markdown file of `review`.
const READERS: &str = "status|status --verbose|remaining|remaining --full|remaining --json|expand --step 0|verify|verify --json|review --md MD";

/// The pairs of bodies of a run: the two bodies (the name and the places), and the set of the
/// results (the verdict and the graph changes) that the run gives them.
type PairResults = BTreeMap<String, BTreeSet<String>>;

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

    /// [R141-1] The problems of the compare of the pairs of bodies of the step with the file and
    /// of the same step with no intent file.
    pub(super) fn compiled_problems(&mut self) -> Result<Vec<String>, String> {
        let with = self.verify_json(self.first)?;
        let plain = self.work.copy("c")?;
        std::fs::remove_file(plain.join("repo").join(TREE_INTENT)).map_err(|error| format!("the copy with no intent file: {error}"))?;
        let step = self.work.step(&plain, &[])?;
        if step.code != 0 {
            return Ok(vec![format!("the step with no intent file is not stored:\n{}", step.text())]);
        }
        let without = self.verify_json(&plain)?;
        let step = |json: &serde_json::Value, pointer: &str| json["steps"][0].pointer(pointer).cloned().unwrap_or_default();
        Ok(TreeCase::pair_problems(
            &step(&with, "/tree/judgment/pairs"),
            &step(&without, "/compiled/pairs"),
        ))
    }

    fn verify_json(&mut self, folder: &Path) -> Result<serde_json::Value, String> {
        let run = self.work.semilla(folder, &["verify".to_string(), "--json".to_string()])?;
        serde_json::from_str(&run.stdout).map_err(|error| format!("`semilla verify --json` gives no JSON ({error}):\n{}", run.text()))
    }

    /// The results of each pair of bodies of a list of the JSON of `verify --json`.
    fn pair_results(pairs: &serde_json::Value) -> PairResults {
        let mut results = PairResults::new();
        for pair in pairs.as_array().into_iter().flatten() {
            let bodies = format!(
                "`{}` at {}, naming {}",
                pair["name"].as_str().unwrap_or_default(),
                pair["places"],
                pair["names"]
            );
            let result = format!("{} | {}", pair["verdict"].as_str().unwrap_or_default(), pair["graph"]);
            results.entry(bodies).or_default().insert(result);
        }
        results
    }

    /// The pairs of bodies that both lists have with results that are not equal.
    fn pair_problems(with: &serde_json::Value, without: &serde_json::Value) -> Vec<String> {
        let (tree, plain) = (TreeCase::pair_results(with), TreeCase::pair_results(without));
        tree.iter()
            .filter_map(|(bodies, results)| {
                let other = plain.get(bodies)?;
                (other != results).then(|| {
                    format!(
                        "the compare of two bodies depends on the form of the intent file: {bodies}\n  with the tree intent file: {results:?}\n  with no intent file: {other:?}"
                    )
                })
            })
            .collect()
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
fn a_common_pair_of_bodies_with_two_results_is_a_problem() {
    let places =
        serde_json::json!([{"old": true, "file": "src/lib.rs", "first": 2, "last": 4}, {"old": false, "file": "src/lib.rs", "first": 2, "last": 5}]);
    let pair = |name: &str, verdict: &str| serde_json::json!({"name": name, "places": places, "verdict": verdict, "graph": ["same graph"]});
    let with = serde_json::json!([pair("shop::a", "different"), pair("shop::b", "equal")]);
    // Control: one common pair (`shop::a`) has two verdicts.
    let without = serde_json::json!([pair("shop::a", "equal"), pair("shop::b", "equal")]);
    let found = TreeCase::pair_problems(&with, &without);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`shop::a`"), "{found:?}");
    // Negative: a pair that only one run compares (a swap pairs `shop::a` with a different new
    // body) is no problem.
    let swapped = serde_json::json!([pair("shop::c", "equal"), pair("shop::b", "equal")]);
    assert_eq!(TreeCase::pair_problems(&with, &swapped), Vec::<String>::new());
}
