//! The properties of a case whose step has a tree intent file (design 138).
//!
//! - [R138-8] Each reader of the stored step prints no statement of the typed form to paste, no
//!   `new_construct`, no proposal of Semilla, no node "mapped by Semilla", and no line "no intent
//!   file".
//! - [R138-9] The set of the compiled differences of the step does not depend on the form of its
//!   intent file: the same two trees with no intent file give the same changed bodies with the
//!   same graph lines, and the same compiled differences. The runner takes the two sets from the
//!   JSON of `semilla verify --json`: the field `tree.judgment` of the step with the file, and
//!   the fields `flow` and `compiled` of the step with no file.

use std::collections::BTreeSet;
use std::path::Path;

use super::{TREE_INTENT, Work};

/// The words that a reader of a step with a tree intent file never prints, joined by `|`.
const TYPED_WORDS: &str = "new_construct|proposed by Semilla|mapped by Semilla|no intent file";

/// The readers of a stored step, each as the words of a `semilla` command, joined by `|`. The
/// word `MD` is the path of the Markdown file of `review`.
const READERS: &str = "status|status --verbose|remaining|remaining --full|remaining --json|expand --step 0|verify|verify --json|review --md MD";

/// The changed bodies with their graph lines, and the compiled differences, of step 0.
type CompiledSet = (BTreeSet<(String, String, String)>, BTreeSet<(String, String)>);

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

    /// True if a line has a statement of the typed form: `s.NAME(` after a character that is
    /// not a part of a name.
    fn has_paste(line: &str) -> bool {
        line.match_indices("s.").any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let name: String = line[at + 2..].chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').collect();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && !name.is_empty() && line[at + 2 + name.len()..].starts_with('(')
        })
    }

    /// [R138-9] The problems of the compare of the compiled level of the step with the file and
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
        let (tree, typed) = (TreeCase::tree_set(&with), TreeCase::plain_set(&without));
        if tree == typed {
            return Ok(Vec::new());
        }
        Ok(vec![format!(
            "the compiled level depends on the form of the intent file:\n  with the tree intent file: {tree:?}\n  with no intent file: {typed:?}"
        )])
    }

    fn verify_json(&mut self, folder: &Path) -> Result<serde_json::Value, String> {
        let run = self.work.semilla(folder, &["verify".to_string(), "--json".to_string()])?;
        serde_json::from_str(&run.stdout).map_err(|error| format!("`semilla verify --json` gives no JSON ({error}):\n{}", run.text()))
    }

    /// The text of a field of a JSON value.
    fn text(value: &serde_json::Value, key: &str) -> String {
        value[key].as_str().unwrap_or_default().to_string()
    }

    /// The set of step 0 with the tree intent file, from its judgment.
    fn tree_set(json: &serde_json::Value) -> CompiledSet {
        let judgment = &json["steps"][0]["tree"]["judgment"];
        let bodies = judgment["bodies"].as_array().into_iter().flatten().map(|body| {
            let part = |k: usize| body[k].as_str().unwrap_or_default().to_string();
            (part(0), part(1), part(2))
        });
        let differences = judgment["differences"].as_array().into_iter().flatten();
        (
            bodies.collect(),
            differences.map(|d| (TreeCase::text(d, "body"), TreeCase::text(d, "place"))).collect(),
        )
    }

    /// The set of step 0 with no intent file, from its graph and its compiled causes.
    fn plain_set(json: &serde_json::Value) -> CompiledSet {
        let step = &json["steps"][0];
        let bodies = step["flow"]["bodies"].as_array().into_iter().flatten();
        let differences = step["compiled"]["differences"].as_array().into_iter().flatten();
        (
            bodies
                .map(|b| (TreeCase::text(b, "name"), TreeCase::text(b, "place"), TreeCase::text(b, "line")))
                .collect(),
            differences.map(|d| (TreeCase::text(d, "body"), TreeCase::text(d, "place"))).collect(),
        )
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
}
