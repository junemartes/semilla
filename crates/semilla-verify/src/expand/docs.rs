//! [R123-21] The doc tests of a file that a doc attribute includes (`#[doc = include_str!(…)]`).
//!
//! Rustdoc gives the doc test of line K of an included file at the line of the call plus K − 1,
//! with the name of the item of the attribute. The expansion record gives each call that reads
//! the file (`reads`), with its place and the item that holds it. The file entry reads the doc
//! tests of the item of each call from the doc test record of the two trees: a changed doc test
//! makes it the entry of a doc test (R123-14); equal doc tests take away the spotlight of the
//! file. Each call that includes the file gives the same doc text, so a call that the check build
//! does not compile (`#[cfg(doctest)]`) has the doc tests of a call that it compiles. The
//! spotlight stays when a tree has no record, and when the expansion record has no call that
//! reads the file.

use semilla_core::Fact;
use semilla_core::doctests::DocTestState;
use semilla_syntax::doc::{CallSide, DocTests};

use super::Site;
use crate::files::DOC_INCLUDE;
use crate::{StepInput, StepOutcome};

/// The doc tests of the included files of one step.
pub(super) struct Included<'a> {
    sites: &'a [Site<'a>],
    states: [std::sync::Arc<DocTestState>; 2],
}

/// What the record says about one included file: the text of each changed doc test, or no
/// change.
enum Found {
    Changed(Vec<String>),
    Same,
}

/// The doc tests of one call that reads an included file.
struct SiteTests {
    /// The item of the doc text (the crate root for a call with no item).
    item: String,
    /// The change of the doc tests of the item, or `None` for equal doc tests.
    tests: Option<DocTests>,
    /// True if a tree has a doc test of the item at the call.
    held: bool,
}

impl<'a> Included<'a> {
    /// The pass, or `None` when a tree has no doc test record (the spotlight stays).
    pub(super) fn new(input: &'a StepInput<'a, 'a>, sites: &'a [Site<'a>]) -> Option<Self> {
        Some(Included {
            sites,
            states: [input.before.doc_tests.get()?, input.after.doc_tests.get()?],
        })
    }

    /// Gives each file fact with the spotlight of a doc include the doc tests of the record.
    pub(super) fn apply(&self, outcome: &mut StepOutcome) {
        let found: Vec<(usize, Found)> = outcome
            .report
            .facts
            .iter()
            .enumerate()
            .filter(|(_, fact)| fact.at.is_none() && fact.spotlight_why.as_deref() == Some(DOC_INCLUDE))
            .filter_map(|(index, fact)| Some((index, self.found(fact.file.as_deref()?)?)))
            .collect();
        let changed: Vec<usize> = found
            .into_iter()
            .map(|(index, found)| {
                let fact = &mut outcome.report.facts[index];
                fact.spotlight = false;
                fact.spotlight_why = None;
                Self::describe(fact, &found);
                (index, found)
            })
            .filter(|(_, found)| matches!(found, Found::Changed(_)))
            .map(|(index, _)| index)
            .collect();
        outcome.doc_test_owners(&changed);
    }

    /// The fact text with the result of the record.
    fn describe(fact: &mut Fact, found: &Found) {
        let text = match found {
            Found::Changed(lines) => lines.join("; "),
            Found::Same => "no doc test changes (the doc test record of rustdoc)".to_string(),
        };
        fact.description = format!("{}; {text}", fact.description);
    }

    /// The doc tests of the calls that read the file, or `None` when the record does not decide:
    /// no call, or a tree with no list.
    fn found(&self, file: &str) -> Option<Found> {
        let calls: Vec<&Site> = self
            .sites
            .iter()
            .filter(|site| [site.old, site.new].iter().flatten().any(|e| e.reads.iter().any(|read| read == file)))
            .collect();
        if calls.is_empty() {
            return None;
        }
        let results: Vec<SiteTests> = calls.into_iter().map(|site| self.site_tests(site)).collect();
        if results.iter().any(|result| matches!(result.tests, Some(DocTests::Waits(_)))) {
            return None;
        }
        let lines: Vec<String> = results
            .iter()
            .filter_map(|result| result.tests.as_ref().map(|tests| crate::facts::doc_test_text(&result.item, tests)))
            .collect();
        // Equal doc tests decide only when a call holds a doc test: a call of a `const` with an
        // include line can be the only call in the record.
        match (lines.is_empty(), results.iter().any(|result| result.held)) {
            (false, _) => Some(Found::Changed(lines)),
            (true, true) => Some(Found::Same),
            (true, false) => None,
        }
    }

    /// The item of the doc text of one call (the crate root for a call with no item) and the doc
    /// tests of its two sides.
    fn site_tests(&self, site: &Site) -> SiteTests {
        let item = |side: usize| site.at[side].as_ref().map_or_else(|| site.crate_name.clone(), |at| at.item.clone());
        let items = [item(0), item(1)];
        let sides: [Option<CallSide>; 2] = [0, 1].map(|side| {
            [site.old, site.new][side].map(|e| CallSide {
                state: &self.states[side],
                file: &e.file,
                line: e.line,
                item: &items[side],
            })
        });
        let shown = usize::from(site.new.is_some());
        SiteTests {
            item: items[shown].clone(),
            tests: DocTests::of_call([sides[0].as_ref(), sides[1].as_ref()]),
            held: sides.iter().flatten().any(CallSide::has_tests),
        }
    }
}
