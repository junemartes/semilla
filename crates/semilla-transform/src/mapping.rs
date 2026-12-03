//! The public interface of the check: the two trees and the text of an intent file give the
//! verdict, the result files, and the inventory as data. The printed texts are the texts of the
//! commands of the binary.

use std::collections::BTreeMap;

use crate::coarse::{Checked, Checker};
use crate::files::{Files, Outcome};
use crate::intent::Parser;
use crate::inventory::Inventory;
use crate::narrow::Narrow;
use crate::pairlist::{Frame, Pair};
use crate::pairtext::PairText;
use crate::review::Review;

/// The old tree, the new tree, and the text of an intent file.
#[derive(Clone, Copy)]
pub struct Mapping<'a> {
    pub old: &'a Files,
    pub new: &'a Files,
    pub text: &'a str,
}

/// The result of a check of an intent file.
pub struct Verdict<'a> {
    mapping: Mapping<'a>,
    checked: Checked,
}

/// The inventory text and the count of its entries.
pub struct Inventoried {
    pub text: String,
    pub count: usize,
}

impl<'a> Mapping<'a> {
    /// The check with the granularity rule.
    #[must_use]
    pub fn check(&self) -> Verdict<'a> {
        let (old, new) = Narrow {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .files();
        let checked = Checker {
            old: &old,
            new: &new,
            text: self.text,
        }
        .run();
        Verdict { mapping: *self, checked }
    }

    /// The check on each file of the two trees, also the files that it does not need to read.
    #[must_use]
    pub fn check_all_files(&self) -> Verdict<'a> {
        let checked = Checker {
            old: self.old,
            new: self.new,
            text: self.text,
        }
        .run();
        Verdict { mapping: *self, checked }
    }

    /// The text of each result file that differs from the old file, by its path.
    #[must_use]
    pub fn result(&self) -> BTreeMap<String, String> {
        let outcome = self.apply();
        outcome
            .files
            .texts
            .into_iter()
            .filter(|(path, text)| self.old.texts.get(path) != Some(text))
            .collect()
    }

    /// The units of the result tree that are not equal to the new tree. `side` is the name
    /// of the result tree in the text: "old" for an empty intent text, else "result".
    #[must_use]
    pub fn inventory(&self, side: &str) -> Inventoried {
        let outcome = self.apply();
        let (text, count) = Inventory {
            result: &outcome.files,
            new: self.new,
            side,
        }
        .text();
        Inventoried { text, count }
    }

    fn apply(&self) -> Outcome {
        Outcome::apply(self.old, self.new, &Parser::parse(self.text))
    }
}

impl Verdict<'_> {
    /// True when each statement is true, the result equals the new tree, and no statement is
    /// coarse.
    #[must_use]
    pub fn accepted(&self) -> bool {
        self.checked.accepted
    }

    /// True when the result equals the new tree with no false statement; a coarse statement
    /// can still make the file not accepted.
    #[must_use]
    pub fn equal(&self) -> bool {
        self.checked.pairs.is_some()
    }

    /// The full report: a line for each statement, each error and each file that differs,
    /// and the result line.
    #[must_use]
    pub fn report(&self) -> &str {
        &self.checked.text
    }

    /// The result line: `result: EQUAL: …`, `result: COARSE: …`, or `result: NOT EQUAL: …`.
    #[must_use]
    pub fn result_line(&self) -> &str {
        self.checked.text.lines().rfind(|line| line.starts_with("result: ")).unwrap_or_default()
    }

    /// Each answer that makes the file not accepted, in full: a false statement or a
    /// coarse statement with its indented lines, an error of the intent file, and a file
    /// that differs.
    #[must_use]
    pub fn answers(&self) -> Vec<String> {
        let blocks = self.checked.text.lines().fold(Vec::new(), |mut blocks: Vec<String>, line| {
            match blocks.last_mut() {
                Some(block) if line.starts_with(' ') => {
                    block.push('\n');
                    block.push_str(line);
                }
                _ => blocks.push(line.to_string()),
            }
            blocks
        });
        blocks.into_iter().filter(|block| Verdict::is_answer(block)).collect()
    }

    fn is_answer(block: &str) -> bool {
        let head = block.lines().next().unwrap_or_default();
        head.starts_with("ERROR ")
            || (head.starts_with("file ") && head.contains(" DIFFERS: "))
            || (head.starts_with("statement ") && (head.contains(": FALSE: ") || block.contains("\n    COARSE: ")))
    }

    /// The measure of the mapping, when the result equals the new tree.
    #[must_use]
    pub fn measure(&self) -> Option<String> {
        self.checked.pairs.as_ref().map(|pairs| pairs.measure().text())
    }

    /// The pairs of the list elements of the two trees, when the result equals the new tree:
    /// one value for each unit of the mapping, in the order of the trees, with its statements.
    #[must_use]
    pub fn pairs(&self) -> Option<Vec<Pair>> {
        let frame = Frame {
            entries: &self.checked.entries,
            text: self.mapping.text,
        };
        self.checked.pairs.as_ref().map(|pairs| pairs.list(&frame))
    }

    /// The text of the pairs, one line for each unit, when the result equals the new tree. It
    /// is printed from the list of [`Verdict::pairs`].
    #[must_use]
    pub fn pairs_text(&self) -> Option<String> {
        self.pairs().map(|pairs| PairText::of(&pairs))
    }

    /// The review view, when the result equals the new tree.
    #[must_use]
    pub fn review(&self) -> Option<String> {
        self.view().map(|review| review.text())
    }

    /// The frame of the review view, when the result equals the new tree: its head (the counts
    /// and the flags) and its contents (each step with its sentence, each statement with the
    /// counts of its own lines), with no code.
    #[must_use]
    pub fn frame(&self) -> Option<String> {
        self.view().map(|review| review.frame())
    }

    fn view(&self) -> Option<Review<'_>> {
        self.checked.pairs.as_ref().map(|pairs| Review {
            pairs,
            entries: &self.checked.entries,
            text: self.mapping.text,
            old: self.mapping.old,
            new: self.mapping.new,
        })
    }
}
