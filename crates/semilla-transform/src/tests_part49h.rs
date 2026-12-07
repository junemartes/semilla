//! The tests of the bound of a `refine` run (see "The bound of a refine run" in `README.md`):
//! one count of applies over the whole run, a fixed order of value, a result at the bound, and
//! a second run that continues.

use std::collections::BTreeMap;

use crate::files::Files;
use crate::mapping::Mapping;
use crate::refinerun::{RefineRun, Refined};

/// Two trees with one file `src/lib.rs`.
struct Lib {
    old: Files,
    new: Files,
}

/// Three statements with a form with a named hole, in the order of the file: `b` keeps a call
/// of 16 tokens, `c` keeps a call of 14 tokens that the `add` of `d` writes again with a
/// confirmation `unlike`, and `a` keeps a call of 19 tokens.
const OLD: &str = "fn b(x: u8) -> u8 {\n    let y = compute(x, 1, 2, 3, 4, 5, 6);\n    y\n}\n\nfn c(p: u8, q: u8, r: u8, s: u8) -> u8 {\n    let z = helper(p, q, r, s, 7, 8);\n    z\n}\n\nfn d(p: u8, q: u8, r: u8, s: u8) -> u8 {\n    p\n}\n\nfn a(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let parts = Eval::join(old, point, comma, Part::Text(text));\n    Ok((vec![edit], parts))\n}\n";
const NEW: &str = "fn b(x: u8) -> u8 {\n    let y = if x > 0 { compute(x, 1, 2, 3, 4, 5, 6) } else { 0 };\n    y\n}\n\nfn c(p: u8, q: u8, r: u8, s: u8) -> u8 {\n    let z = if p > 0 { helper(p, q, r, s, 7, 8) } else { 0 };\n    z\n}\n\nfn d(p: u8, q: u8, r: u8, s: u8) -> u8 {\n    let w = helper(p, q, r, s, 7, 8);\n    p\n}\n\nfn a(old: &Src, point: usize, comma: Option<u8>, text: String) -> Parts {\n    let group = comma.and_then(|_| old.bare_use_leaf(point));\n    let (parts, brace) = match group {\n        Some((parts, brace)) => (parts, Some(brace)),\n        None => (Eval::join(old, point, comma, Part::Text(text)), None),\n    };\n    Ok((vec![edit], parts))\n}\n";
const WEAK: &str = "step \"Each value has a branch.\" {\n    replace { let y = compute(x, 1, 2, 3, 4, 5, 6); } => { let y = if x > 0 { compute(x, 1, 2, 3, 4, 5, 6) } else { 0 }; }\n    replace { let z = helper(p, q, r, s, 7, 8); } => { let z = if p > 0 { helper(p, q, r, s, 7, 8) } else { 0 }; }\n    in fn d {\n        add { let w = helper(p, q, r, s, 7, 8); } before { p }\n            unlike { helper ( p , q , … ) }: \"a new value\"\n    }\n    replace { let parts = Eval::join(old, point, comma, Part::Text(text)); }\n    => { let group = comma.and_then(|_| old.bare_use_leaf(point));\n        let (parts, brace) = match group {\n            Some((parts, brace)) => (parts, Some(brace)),\n            None => (Eval::join(old, point, comma, Part::Text(text)), None),\n        }; }\n}\n";

impl Lib {
    fn of(old: &str, new: &str) -> Lib {
        let files = |text: &str| Files::from_texts(BTreeMap::from([("src/lib.rs".to_string(), text.to_string())]));
        Lib {
            old: files(old),
            new: files(new),
        }
    }

    fn mapping<'a>(&'a self, text: &'a str) -> Mapping<'a> {
        Mapping {
            old: &self.old,
            new: &self.new,
            text,
        }
    }

    /// One run of `refine` with the bound `bound`.
    fn run(&self, text: &str, bound: usize) -> Refined {
        RefineRun {
            old: &self.old,
            new: &self.new,
            bound,
            until: None,
        }
        .run(text.to_string())
    }
}

/// The text of the named hole of each kept call: `b`, `c` (refused: its form takes away the
/// warning that the `unlike` of `d` names), and `a`.
const FORM_B: &str = "let y = $keep1;";
const FORM_C: &str = "let z = $keep1;";
const FORM_A: &str = "let parts = $keep1;";

/// The bounds of the tests: from no trial to more trials than the run needs.
const LAST_BOUND: usize = 12;

/// One bound over the whole run: the run makes no more applies than its bound and the check
/// that ends it, the checks of its rounds included; the file that it writes is accepted, and
/// two runs give the same file.
#[test]
fn one_bound_counts_the_applies_of_all_rounds() {
    let lib = Lib::of(OLD, NEW);
    let full = lib.run(WEAK, 400);
    assert!(full.rounds >= 1 && full.used > 2 && full.used < 400, "{}", full.last_line());
    (0..=LAST_BOUND).for_each(|bound| lib.bounded(bound));
}

impl Lib {
    /// The run with the bound `bound` makes no more applies than the bound (one for the first
    /// check) and one more check, writes an accepted file, and writes it again on a second run.
    fn bounded(&self, bound: usize) {
        let run = self.run(WEAK, bound);
        let text = run.text.clone().expect("refine writes the file");
        // The first check runs also with no bound, and the last check can pass the bound.
        let first = usize::from(bound == 0);
        assert!(run.used <= bound + first + 1, "{bound}: {}", run.last_line());
        assert!(run.accepted && self.mapping(&text).check().accepted(), "{bound}: {text}");
        assert_eq!(self.run(WEAK, bound).text, run.text, "{bound}");
    }
}

/// The order of value: the form that removes the most written tokens goes first. The file
/// holds the form of `b` before the form of `a`, but no bound writes `b` with no
/// `a`, and some bound writes `a` with no `b`.
#[test]
fn the_form_that_removes_the_most_tokens_goes_first() {
    let lib = Lib::of(OLD, NEW);
    let written: Vec<(bool, bool)> = (0..=LAST_BOUND)
        .map(|bound| {
            let text = lib.run(WEAK, bound).text.unwrap_or_default();
            (text.contains(FORM_A), text.contains(FORM_B))
        })
        .collect();
    assert!(!written.contains(&(false, true)), "{written:?}");
    assert!(written.contains(&(true, false)), "{written:?}");
    assert!(written.contains(&(true, true)), "{written:?}");
}

/// At the bound, the run writes the file with each form that it proved up to there, and its
/// last line gives the trials, the forms by kind, and the candidates that it did not try.
#[test]
fn a_run_at_its_bound_writes_its_proved_forms() {
    let lib = Lib::of(OLD, NEW);
    let partial = (0..=LAST_BOUND)
        .map(|bound| lib.run(WEAK, bound))
        .find(|run| run.text.as_deref().is_some_and(|text| text.contains(FORM_A) && !text.contains(FORM_B)))
        .expect("a bound writes the form of `a` only");
    let line = partial.last_line();
    assert!(
        line.starts_with(&format!(
            "refine: {} of {} trials, 1 forms written (0 finer, 0 move, 1 note), ",
            partial.used, partial.bound
        )),
        "{line}"
    );
    assert!(line.ends_with(" candidates not tried; run it again to continue"), "{line}");
    assert!(partial.not_tried > 0, "{line}");
    let none = lib.run(WEAK, 0);
    assert_eq!(none.text.as_deref(), Some(WEAK));
    assert!(none.last_line().contains("0 forms written"), "{}", none.last_line());
}

/// A second run on the result of a bounded run tries the candidates that are left; at the end
/// no candidate is left, and a run changes nothing.
#[test]
fn a_second_run_continues_until_no_candidate_is_left() {
    let lib = Lib::of(OLD, NEW);
    let bound = (0..=LAST_BOUND)
        .find(|bound| {
            lib.run(WEAK, *bound)
                .text
                .is_some_and(|text| text.contains(FORM_A) && !text.contains(FORM_B))
        })
        .expect("a bound writes the form of `a` only");
    let first = lib.run(WEAK, bound).text.expect("the first run writes the file");
    let second = lib.run(&first, bound);
    let text = second.text.clone().expect("the second run writes the file");
    assert!(text.contains(FORM_A) && text.contains(FORM_B), "{text}");
    let last = std::iter::successors(Some(text), |text| {
        let next = lib.run(text, bound).text.expect("a run writes the file");
        (next != *text).then_some(next)
    })
    .last()
    .expect("a run");
    let fixed = lib.run(&last, bound);
    assert_eq!(fixed.text.as_deref(), Some(last.as_str()));
    assert_eq!(fixed.written, [0, 0, 0], "{}", fixed.last_line());
    assert_eq!(lib.run(WEAK, 400).text.as_deref(), Some(last.as_str()));
}

/// A form of a note that takes away the warning that the confirmation `unlike` of a different
/// statement names: the check refuses the file with it (`UNLIKE:`), so `refine` does not write
/// it, writes the other forms, and keeps the file accepted.
#[test]
fn refine_does_not_write_a_form_that_takes_away_a_confirmed_warning() {
    let lib = Lib::of(OLD, NEW);
    let before = lib.mapping(WEAK).check();
    assert!(before.accepted(), "{}", before.report());
    assert!(before.notes_text().contains("statement 2 (intent line 3)"), "{}", before.notes_text());
    let with_c = WEAK.replacen(
        "replace { let z = helper(p, q, r, s, 7, 8); } => { let z = if p > 0 { helper(p, q, r, s, 7, 8) } else { 0 }; }",
        "replace { let z = $keep1; } => { let z = if p > 0 { $keep1 } else { 0 }; }",
        1,
    );
    let refused = lib.mapping(&with_c).check();
    assert!(!refused.accepted(), "{}", refused.report());
    assert!(refused.report().contains("UNLIKE"), "{}", refused.report());
    let run = lib.run(WEAK, 400);
    let text = run.text.expect("refine writes the file");
    assert!(text.contains(FORM_A) && text.contains(FORM_B) && !text.contains(FORM_C), "{text}");
    let after = lib.mapping(&text).check();
    assert!(after.accepted(), "{}", after.report());
}
