//! The scenarios of the test of a plain doc comment in a move.

use super::*;

/// The module `date` before the move.
const DATE: &str = "pub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\nfn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The module `date` after the move.
const DATE_AFTER: &str = "use crate::calendar::is_leap;\n\npub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\n";

/// The new module `calendar` with the moved item.
const CALENDAR: &str = "pub(crate) fn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The library with the two modules after the move.
const LIB: &str = "mod calendar;\nmod date;\n";

/// A plain doc comment of a file.
const HEAD: &str = "//! Calendar computations.\n\n";

/// The compare results of the two bodies of an honest move.
fn move_bodies() -> [(&'static str, BodyStatus); 2] {
    [("demo::date::parse", equal("n1")), ("demo::calendar::is_leap", equal("n0"))]
}

/// The claim of the move of `is_leap`.
fn claims() -> Vec<Claim> {
    vec![claim(
        "c1",
        "move-item",
        Some("demo::date::is_leap"),
        serde_json::json!({"to": "demo::calendar::is_leap"}),
    )]
}

/// The step is accepted and has the fact of the move.
fn proved(report: &StepReport) -> bool {
    report.accepted()
        && descriptions(report)
            .iter()
            .any(|text| text.starts_with("moved `demo::date::is_leap` → `demo::calendar::is_leap`"))
}

/// The count of the doc facts of `report` with the result `no code`.
fn doc_facts(report: &StepReport) -> usize {
    report
        .facts
        .iter()
        .filter(|fact| {
            ["changed docs", "added docs", "removed docs"]
                .iter()
                .any(|start| fact.description.starts_with(start))
                && fact.compare == Compare::NoCode
        })
        .count()
}

/// The cases of a second change: the name, the library, the new module, the bodies, and the
/// start of the fact of the second change.
fn doc_cases<'a>(changed: &'a [(&'a str, BodyStatus)], bodies: &'a [(&'a str, BodyStatus)]) -> StatusCasesWithNote<'a> {
    let cases: StatusCasesWithNote<'_> = vec![
        (
            "a body edit",
            LIB.into(),
            format!("{HEAD}{}", CALENDAR.replace("== 0", "== 0 && y != 0")),
            changed,
            Some("changed expression `y % 4 == 0` → `y % 4 == 0 && y != 0` at `demo::calendar::is_leap/tail`"),
        ),
        // A bare name of the body is a different item in the new module: the MIR differs.
        ("a different callee", LIB.into(), format!("{HEAD}{CALENDAR}"), changed, Some("moved ")),
        (
            "a cfg on the module",
            "#[cfg(not(windows))]\nmod calendar;\nmod date;\n".into(),
            format!("{HEAD}{CALENDAR}"),
            bodies,
            None,
        ),
        (
            "an allow attribute",
            LIB.into(),
            format!("{HEAD}#![allow(dead_code)]\n{CALENDAR}"),
            bodies,
            Some("attributes of `demo::calendar`: added `#![allow(dead_code)]`"),
        ),
        (
            "an allow attribute only",
            LIB.into(),
            format!("#![allow(dead_code)]\n{CALENDAR}"),
            bodies,
            Some("attributes of `demo::calendar`: added `#![allow(dead_code)]`"),
        ),
        (
            "a doc in a cfg_attr",
            LIB.into(),
            format!("#![cfg_attr(windows, doc = \"Calendar.\")]\n{CALENDAR}"),
            bodies,
            None,
        ),
        (
            "a computed doc in the file",
            LIB.into(),
            format!("#![doc = include_str!(\"../README.md\")]\n{CALENDAR}"),
            bodies,
            Some("doc test of `demo::calendar` added"),
        ),
        (
            "a doc test in the file",
            LIB.into(),
            format!("//! Calendar.\n//!\n//! ```\n//! assert!(false);\n//! ```\n{CALENDAR}"),
            bodies,
            Some("doc test of `demo::calendar` added"),
        ),
        (
            "a hidden item",
            LIB.into(),
            format!("{HEAD}#[doc(hidden)]\n{CALENDAR}"),
            bodies,
            Some("attributes of `demo::calendar::is_leap`: added `#[doc(hidden)]`"),
        ),
        (
            "a computed doc on the item",
            LIB.into(),
            format!("{HEAD}#[doc = include_str!(\"../README.md\")]\n{CALENDAR}"),
            bodies,
            Some("doc test of `demo::calendar::is_leap` added"),
        ),
        (
            "a cfg on the item",
            LIB.into(),
            format!("{HEAD}#[cfg(not(windows))]\n{CALENDAR}"),
            bodies,
            Some("attributes of `demo::calendar::is_leap`: added `#[cfg(not(windows))]`"),
        ),
        (
            "a doc test on the item",
            LIB.into(),
            format!("{HEAD}/// ```\n/// assert!(false);\n/// ```\n{CALENDAR}"),
            bodies,
            Some("doc test of `demo::calendar::is_leap` added"),
        ),
        // A doc comment on the `mod` line has no fact of its own, so it is not a part of a move.
        (
            "a doc on the mod line",
            "/// Calendar computations.\nmod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            bodies,
            Some("added `demo::calendar`"),
        ),
        (
            "a doc test on the mod line",
            "/// ```\n/// assert!(false);\n/// ```\nmod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            bodies,
            Some("added `demo::calendar`"),
        ),
    ];
    cases
}

/// Each form of a plain doc comment: in the file, on the item, and the two together.
pub(super) fn each_form_of_a_plain_doc() {
    let before = move_files("mod date;\n", DATE, None);
    let bodies = move_bodies();
    // 1. Each form of a plain doc comment: in the file, on the item, and the two together.
    let forms = [
        (HEAD, ""),
        ("/*! Calendar computations. */\n", ""),
        ("#![doc = \"Calendar computations.\"]\n", ""),
        ("", "/// True for a leap year.\n"),
        ("", "/** True for a leap year. */\n"),
        ("", "#[doc = \"True for a leap year.\"]\n"),
        (HEAD, "/// True for a leap year.\n"),
        // A long doc comment on a short item: the doc text is not a part of the pair test.
        (
            "",
            "/// True for a leap year.\n///\n/// A year is a leap year if 4 divides it. This function does not know the rule of\n/// the centuries, and it does not know the calendar before the year 1582.\n",
        ),
    ];
    for (head, doc) in forms {
        let calendar = format!("{head}{doc}{CALENDAR}");
        let after = move_files(LIB, DATE_AFTER, Some(&calendar));
        let count = [head, doc].iter().filter(|text| !text.is_empty()).count();
        let report = run_derived_files(&before, &after, &bodies);
        assert!(proved(&report), "{calendar}: {report:#?}");
        assert!(
            !descriptions(&report).iter().any(|text| !text.starts_with("added docs")
                && !text.starts_with("removed docs")
                && (text.contains("added") || text.contains("removed"))),
            "{calendar}: {report:#?}"
        );
        // Each doc change is its own fact to read, with the class `other`.
        assert_eq!(doc_facts(&report), count, "{calendar}: {report:#?}");
        let report = run_claim_facts(&before, &after, claims(), &bodies);
        assert!(
            report.accepted() && status_of(&report, "c1").is_verified() && report.uncovered.is_empty(),
            "{calendar}: {report:#?}"
        );
        assert_eq!(doc_facts(&report), count, "{calendar}: {report:#?}");
    }
}

/// A second change, also with a doc comment in the new file.
pub(super) fn a_second_change_in_the_step() {
    let before = move_files("mod date;\n", DATE, None);
    let bodies = move_bodies();
    // 2. A second change, also with a doc comment in the new file. The explicit claim gets no
    // proof. The derived move (design 36.1) stays, and the second change has its own fact: the
    // last part of each case is the start of that fact. `None`: Semilla derives no move.
    let changed = [("demo::date::parse", equal("n1")), ("demo::calendar::is_leap", different(false))];
    let cases = doc_cases(&changed, &bodies);
    for (name, lib, calendar, bodies, fact) in &cases {
        let after = move_files(lib, DATE_AFTER, Some(calendar));
        let report = run_derived_files(&before, &after, bodies);
        let moved = report
            .facts
            .iter()
            .find(|fact| fact.description.starts_with("moved `demo::date::is_leap` → `demo::calendar::is_leap`"));
        match fact {
            // [R104.1-2] Design 104: a new `cfg` gate on the path is an entry inside the pair.
            None => assert!(moved.is_some(), "{name}: {report:#?}"),
            // A changed body with no edit: the move fact has the mismatch mark.
            Some("moved ") => assert!(
                moved.is_some_and(|fact| fact.compare == Compare::CodeDifferent && fact.mismatch() && fact.affected == ["demo::calendar::is_leap"]),
                "{name}: {report:#?}"
            ),
            Some(start) => assert!(
                moved.is_some_and(|fact| fact.compare == Compare::CodeEqual) && descriptions(&report).iter().any(|text| text.starts_with(start)),
                "{name}: {report:#?}"
            ),
        }
        let report = run_claim_facts(&before, &after, claims(), bodies);
        assert!(!report.accepted() && !status_of(&report, "c1").is_verified(), "{name}: {report:#?}");
    }
}

/// A moved constant with a different value, and a doc comment in the new file.
pub(super) fn a_moved_constant_with_a_doc() {
    // A moved constant with a different value, and a doc comment in the new file.
    let before = move_files(
        "mod date;\n",
        "const LIMIT: u64 = 4;\npub fn parse(y: u64) -> bool {\n    y % LIMIT == 0\n}\n",
        None,
    );
    let date = "use crate::calendar::LIMIT;\npub fn parse(y: u64) -> bool {\n    y % LIMIT == 0\n}\n";
    let same = move_files(
        LIB,
        date,
        Some("//! Calendar computations.\n\n/// The cycle.\npub(crate) const LIMIT: u64 = 4;\n"),
    );
    let report = run_derived_files(
        &before,
        &same,
        &[("demo::date::parse", equal("n1")), ("demo::calendar::LIMIT", equal("n0"))],
    );
    assert!(
        report.accepted()
            && descriptions(&report)
                .iter()
                .any(|text| text.starts_with("moved `demo::date::LIMIT` → `demo::calendar::LIMIT`")),
        "{report:#?}"
    );
    assert_eq!(doc_facts(&report), 2, "{report:#?}");
    let other = move_files(LIB, date, Some("//! Calendar computations.\n\npub(crate) const LIMIT: u64 = 5;\n"));
    let report = run_derived_files(
        &before,
        &other,
        &[("demo::date::parse", different(false)), ("demo::calendar::LIMIT", different(false))],
    );
    // Design 36.1: the move is one fact, and the value is a second fact.
    let texts = descriptions(&report);
    assert!(
        texts[0].starts_with("moved `demo::date::LIMIT` → `demo::calendar::LIMIT`")
            && report.facts[0].compare == Compare::CodeEqual
            && texts.contains(&"value of `demo::calendar::LIMIT` changed: 4 → 5".to_string()),
        "{report:#?}"
    );
}
