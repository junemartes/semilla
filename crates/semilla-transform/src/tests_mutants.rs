//! The property "no input makes the tool panic": each variant of an intent file gives a
//! report, the pairs, and the review. A variant has one statement removed, two statements
//! swapped between steps, or one inner statement of a `move`, `copy`, extract, or inline
//! moved out of it.

use crate::coarse::Checker;
use crate::files::Files;
use crate::intent::{Entry, Parser, Stmt};

/// Two trees and an intent file.
pub(crate) struct Mutants<'a> {
    pub(crate) old: &'a Files,
    pub(crate) new: &'a Files,
    pub(crate) text: &'a str,
}

impl Mutants<'_> {
    /// Runs the check and the pairs on each variant; a panic fails the test.
    pub(crate) fn no_panic(&self) {
        self.variants().iter().for_each(|text| {
            let checked = Checker {
                old: self.old,
                new: self.new,
                text,
            }
            .run();
            if let Some(pairs) = &checked.pairs {
                let review = crate::review::Review {
                    pairs,
                    entries: &checked.entries,
                    text,
                    old: self.old,
                    new: self.new,
                    warnings: &[],
                };
                let _ = (pairs.text(), pairs.measure().text(), review.text());
            }
        });
    }

    /// The text with the bytes `span` cut out.
    fn cut(&self, (start, end): (usize, usize)) -> String {
        format!("{}\n{}", &self.text[..start], &self.text[end..])
    }

    /// Each variant of the intent file.
    fn variants(&self) -> Vec<String> {
        let entries = Parser::parse(self.text, semilla_syntax::lang::Lang::Rust);
        let mut all = Vec::new();
        Entry::stmts(&entries, &mut all);
        let removed = all.iter().map(|stmt| self.cut(stmt.span));
        let outs = all.iter().flat_map(|outer| self.moved_out(outer));
        removed.chain(outs).chain(self.swaps(&entries)).collect()
    }

    /// Each inner statement of `outer` put after `outer` at its level.
    fn moved_out(&self, outer: &Stmt) -> Vec<String> {
        let mut inner = Vec::new();
        Entry::stmts(outer.op.inner(), &mut inner);
        inner
            .iter()
            .map(|stmt| {
                let (start, end) = stmt.span;
                let (_, outer_end) = outer.span;
                format!(
                    "{}{}\n{}\n{}",
                    &self.text[..start],
                    &self.text[end..outer_end],
                    &self.text[start..end],
                    &self.text[outer_end..]
                )
            })
            .collect()
    }

    /// The first statement of each step swapped with the first statement of the next step;
    /// with one step or none, the first and the last top statement swapped.
    fn swaps(&self, entries: &[Entry]) -> Vec<String> {
        let firsts: Vec<(usize, usize)> = entries
            .iter()
            .filter_map(|entry| {
                let mut stmts = Vec::new();
                Entry::stmts(std::slice::from_ref(entry), &mut stmts);
                stmts.first().map(|stmt| stmt.span)
            })
            .collect();
        let pairs: Vec<((usize, usize), (usize, usize))> = firsts.windows(2).map(|w| (w[0], w[1])).collect();
        pairs
            .iter()
            .filter(|(a, b)| a.1 <= b.0)
            .map(|(a, b)| {
                format!(
                    "{}{}{}{}{}",
                    &self.text[..a.0],
                    &self.text[b.0..b.1],
                    &self.text[a.1..b.0],
                    &self.text[a.0..a.1],
                    &self.text[b.1..]
                )
            })
            .collect()
    }
}

/// Each line of the list that `SPIKE_CORPUS` names is `OLD_DIR NEW_DIR INTENT_FILE`.
#[test]
#[ignore = "reads the corpus list that the variable SPIKE_CORPUS names"]
fn no_variant_of_a_corpus_file_panics() {
    let list = std::env::var("SPIKE_CORPUS").map_or_else(|_| String::new(), |path| std::fs::read_to_string(path).unwrap_or_default());
    list.lines().filter_map(|line| line.split_once(' ')).for_each(|(old, rest)| {
        let (new, intent) = rest.split_once(' ').unwrap_or((rest, ""));
        let load = |path: &str| Files::load(std::path::Path::new(path)).unwrap_or_default();
        let text = std::fs::read_to_string(intent).unwrap_or_default();
        eprintln!(
            "corpus {intent} {} {:?}",
            text.len(),
            Files::load(std::path::Path::new(old)).map(|f| f.texts.len())
        );
        Mutants {
            old: &load(old),
            new: &load(new),
            text: &text,
        }
        .no_panic();
    });
}
