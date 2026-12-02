//! The scenarios of the test of a changed literal with a new character outside ASCII.

use super::*;
use crate::facts::{NON_ASCII, NON_ASCII_LITERAL, NON_ASCII_NOTE, NewLiteral, change_sides, marks, new_literals, non_ascii_names, with_ascii_forms};

/// The constants and the function of the step before an edit.
const BASE: &str = "pub const UNIT: &str = \"\u{b5}s\";\npub const MARK: char = 'u';\npub fn unit(text: &str) -> u32 {\n    match text {\n        \"usec\" | \"us\" | \"\u{b5}s\" => 1,\n        \"nsec\" | \"ns\" => 2,\n        _ => 0,\n    }\n}\n";

/// The spotlight reason of `fact`, or an empty text.
fn why(fact: &semilla_core::report::Fact) -> String {
    fact.spotlight_why.clone().unwrap_or_default()
}

/// The literal marks, the escape forms, and the new characters of a literal.
pub(super) fn literal_marks_and_forms() {
    let literals = |text: &str| {
        marks(text)
            .into_iter()
            .filter(|mark| mark.literal)
            .map(|mark| mark.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        literals("f(\"a\\\"b\", 'x', '\\n', '\\u{3bc}', b\"q\", r#\"a \" b\"#, br\"z\") + g::<'a>(&'b str)"),
        ["\"a\\\"b\"", "'x'", "'\\n'", "'\\u{3bc}'", "\"q\"", "r#\"a \" b\"#", "br\"z\""]
    );
    assert_eq!(literals("the test's call of `'\u{3bc}'`"), ["'\u{3bc}'"]);
    assert!(
        non_ascii_names("match c { '\u{3bc}' => 1, _ => r\"\u{3bc}s\".len() }").is_empty(),
        "the text of a literal is not a name"
    );
    assert_eq!(
        with_ascii_forms("changed pattern `\"us\" | \"\u{b5}s\"` \u{2192} `\"us\" | \"\u{3bc}s\"` at `demo::f`"),
        "changed pattern `\"us\" | \"\u{b5}s\"` (`\"\\u{b5}s\"`) \u{2192} `\"us\" | \"\u{3bc}s\"` (`\"\\u{3bc}s\"`) at `demo::f`"
    );
    assert_eq!(
        with_ascii_forms("added the arm `'\u{3bc}' => 1`"),
        "added the arm `'\u{3bc}' => 1` (`'\\u{3bc}'`)"
    );
    // Batch 5y, C4: the cut mark of Semilla gets no escape. The text before the cut gets it.
    assert_eq!(
        with_ascii_forms("added the statement `let a = \"abc def\u{2026}` at `demo::f`"),
        "added the statement `let a = \"abc def\u{2026}` at `demo::f`"
    );
    assert_eq!(
        with_ascii_forms("added the statement `let a = \"\u{3bc}s\u{2026}` at `demo::f`"),
        "added the statement `let a = \"\u{3bc}s\u{2026}` (`\"\\u{3bc}s`) at `demo::f`"
    );
    assert_eq!(
        change_sides("value changed: \"a \u{2192} b\" \u{2192} \"c\""),
        Some(("value changed: \"a \u{2192} b\"", "\"c\""))
    );
    let new = |text: &str, chars: &[char]| NewLiteral {
        text: text.to_string(),
        chars: chars.to_vec(),
    };
    assert_eq!(
        new_literals("\"usec\" | \"us\" | \"\u{b5}s\"", "\"usec\" | \"us\" | \"\u{3bc}s\""),
        [new("\"\u{3bc}s\"", &['\u{3bc}'])]
    );
    assert_eq!(new_literals("\"ns\"", "\"n\u{455}\""), [new("\"n\u{455}\"", &['\u{455}'])]);
    // The old literal has the character at that place: no new character.
    assert_eq!(new_literals("\"caf\u{e9}\"", "\"caf\u{e9}s\""), [new("\"caf\u{e9}s\"", &[])]);
    // The order of the literals changes nothing.
    assert_eq!(
        new_literals("\"\u{b5}s\" | \"us\"", "\"us\" | \"\u{3bc}s\""),
        [new("\"\u{3bc}s\"", &['\u{3bc}'])]
    );
    // A new literal with no old literal: no character list.
    assert_eq!(new_literals("\"us\"", "\"us\" | \"\u{3bc}s\""), [new("\"\u{3bc}s\"", &[])]);
    assert_eq!(new_literals("\"\u{3bc}s\"", "\"\u{3bc}s\" | \"us\""), [] as [facts::NewLiteral; 0]);
}

/// The step from `BASE` to `after` has one spotlight for the new character `c` in `literal`,
/// and one reason makes the step accepted.
fn check(after: &str, literal: &str, c: char) {
    let base = BASE;
    let report = run_derived(base, after, &[]);
    let marked: Vec<_> = report.facts.iter().filter(|fact| why(fact).contains(NON_ASCII_LITERAL)).collect();
    assert_eq!(marked.len(), 1, "{:#?}", report.facts);
    let form = semilla_core::text::ascii_form(literal).unwrap();
    assert!(
        marked[0].spotlight && why(marked[0]).contains(&format!("{NON_ASCII_LITERAL}: `{c}` (`\\u{{{:x}}}`) in `{literal}` (`{form}`)", c as u32)),
        "{:#?}",
        marked[0]
    );
    assert!(
        marked[0].description.contains(&format!("{literal}` (`{form}`)")) || marked[0].description.contains(&format!("{literal} (`{form}`)")),
        "{:#?}",
        marked[0]
    );
    assert!(rust_spotlight(&report) && !why(marked[0]).contains(NON_ASCII), "{:#?}", report.facts);
    // One reason makes the step accepted.
    let (_d1, old) = load(base);
    let (_d2, new) = load(after);
    let mut step = step(vec![]);
    step.reasons = [(marked[0].at.as_ref().unwrap().to_string(), "the Greek letter is the SI form".to_string())].into();
    let report = verify_step_with(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &FakeBodies(BTreeMap::default()),
        &NoOracle,
        true,
    )
    .report;
    assert!(report.accepted(), "{:#?}", report.facts);
}

/// A new character outside ASCII in a changed literal is a spotlight that needs a reason.
pub(super) fn a_new_character_needs_a_reason() {
    let base = BASE;
    // A pattern in a body, a second pattern with a Cyrillic letter, a constant value, a char.
    check(&base.replace("\"us\" | \"\u{b5}s\"", "\"us\" | \"\u{3bc}s\""), "\"\u{3bc}s\"", '\u{3bc}');
    check(&base.replace("\"nsec\" | \"ns\"", "\"nsec\" | \"n\u{455}\""), "\"n\u{455}\"", '\u{455}');
    check(
        &base.replace("UNIT: &str = \"\u{b5}s\"", "UNIT: &str = \"\u{3bc}s\""),
        "\"\u{3bc}s\"",
        '\u{3bc}',
    );
    check(&base.replace("MARK: char = 'u'", "MARK: char = '\u{3bc}'"), "'\u{3bc}'", '\u{3bc}');
}

/// A literal that keeps its characters, a literal in new code, and an ASCII edit have no
/// spotlight.
pub(super) fn other_literals_have_no_spotlight() {
    let base = BASE;
    // A literal that keeps its characters outside ASCII: the escape form, and no spotlight.
    let report = run_derived(base, &base.replace("UNIT: &str = \"\u{b5}s\"", "UNIT: &str = \"\u{b5}sec\""), &[]);
    assert!(report.facts.iter().all(|fact| !fact.spotlight), "{:#?}", report.facts);
    assert!(
        report
            .facts
            .iter()
            .any(|fact| fact.description.contains("\"\u{b5}sec\" (`\"\\u{b5}sec\"`)")),
        "{:#?}",
        report.facts
    );
    // A new literal in new code: a note with the escape form, no spotlight, also for a char.
    let after = format!(
        "{base}pub fn sign(c: char) -> &'static str {{\n    match c {{\n        '\u{3bc}' => \"\u{3bc}s\",\n        _ => \"s\",\n    }}\n}}\n"
    );
    let report = run_derived(base, &after, &[]);
    assert!(report.accepted(), "{:#?}", report.facts);
    assert!(report.facts.iter().all(|fact| !fact.spotlight), "{:#?}", report.facts);
    let note = report.facts.iter().find_map(|fact| fact.note.clone()).unwrap_or_default();
    assert_eq!(
        note,
        format!("{NON_ASCII_NOTE} `'\u{3bc}'` (`'\\u{{3bc}}'`), `\"\u{3bc}s\"` (`\"\\u{{3bc}}s\"`)"),
        "{:#?}",
        report.facts
    );
    // An edit with ASCII literals only has no note and no spotlight.
    let report = run_derived(base, &base.replace("\"nsec\" | \"ns\"", "\"nsec\" | \"nanos\""), &[]);
    assert!(
        report
            .facts
            .iter()
            .all(|fact| !fact.spotlight && fact.note.is_none() && !fact.description.contains("\\u{")),
        "{:#?}",
        report.facts
    );
}
