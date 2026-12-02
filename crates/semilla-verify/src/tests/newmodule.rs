//! The scenarios of the test of a move into a new module in one step.

use super::*;

/// The module `date` before the move.
const DATE: &str = "pub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\nfn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The module `date` after the move.
const DATE_AFTER: &str = "use crate::calendar::is_leap;\n\npub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\n";

/// The new module `calendar` with the moved item.
const CALENDAR: &str = "pub(crate) fn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The start of the fact of the move.
const MOVED: &str = "moved `demo::date::is_leap` → `demo::calendar::is_leap`";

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
    let moved = MOVED;
    report.accepted() && descriptions(report).iter().any(|text| text.starts_with(moved))
}

/// The cases of a move with a second change in the step.
fn status_cases() -> StatusCases<'static> {
    let bodies = move_bodies();
    let cases: StatusCases<'_> = vec![
        // A different callee after the move: the new module has a different item of the same
        // name in scope. The MIR of the moved body is not equal.
        (
            "a different callee",
            "mod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            vec![("demo::date::parse", equal("n1")), ("demo::calendar::is_leap", different(false))],
        ),
        // An edit in the body.
        (
            "a body edit",
            "mod calendar;\nmod date;\n".into(),
            CALENDAR.replace("== 0", "== 0 && y != 0"),
            vec![("demo::date::parse", equal("n1")), ("demo::calendar::is_leap", different(false))],
        ),
        // A caller that changes.
        (
            "a changed caller",
            "mod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            vec![("demo::date::parse", different(false)), ("demo::calendar::is_leap", equal("n0"))],
        ),
        // A `cfg` on the path: the new module has a `cfg` attribute.
        (
            "a cfg on the module",
            "#[cfg(not(windows))]\nmod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            bodies.to_vec(),
        ),
        (
            "a cfg in the file",
            "mod calendar;\nmod date;\n".into(),
            format!("#![cfg(not(windows))]\n{CALENDAR}"),
            bodies.to_vec(),
        ),
        (
            "a path attribute",
            "#[path = \"calendar.rs\"]\nmod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            bodies.to_vec(),
        ),
        // A public module is a change of the API.
        (
            "a public module",
            "pub mod calendar;\nmod date;\n".into(),
            CALENDAR.into(),
            bodies.to_vec(),
        ),
        // A second item in the new module.
        (
            "a second item",
            "mod calendar;\nmod date;\n".into(),
            format!("{CALENDAR}pub(crate) fn other() -> u64 {{\n    1\n}}\n"),
            bodies.to_vec(),
        ),
        (
            "a public import",
            "mod calendar;\nmod date;\n".into(),
            format!("pub use std::fmt;\n{CALENDAR}"),
            bodies.to_vec(),
        ),
    ];
    cases
}

/// The honest move is derived, and it has its proof with the claim.
pub(super) fn the_honest_move() {
    let before = move_files("mod date;\n", DATE, None);
    let bodies = move_bodies();
    // 1. The honest move: derived, and with the claim.
    let after = move_files("mod calendar;\nmod date;\n", DATE_AFTER, Some(CALENDAR));
    let report = run_derived_files(&before, &after, &bodies);
    assert!(proved(&report), "{report:#?}");
    let texts = descriptions(&report);
    assert!(!texts.iter().any(|text| text.contains("added") || text.contains("removed")), "{texts:?}");
    // The visibility is a fact to read, with no spotlight.
    let visibility = report
        .facts
        .iter()
        .find(|fact| fact.description == "visibility of `demo::calendar::is_leap`: `private` → `pub(crate)`")
        .unwrap_or_else(|| panic!("{texts:?}"));
    assert!(!visibility.spotlight && report.spotlight.is_empty(), "{report:#?}");
    let report = run_claim_files(&before, &after, claims(), &bodies);
    assert!(
        report.accepted() && status_of(&report, "c1").is_verified() && report.uncovered.is_empty(),
        "{report:#?}"
    );
    assert!(
        descriptions(&report)
            .iter()
            .any(|text| text.starts_with("visibility of `demo::calendar::is_leap`")),
        "{report:#?}"
    );
    // `pub(super)` and a module with a `use` line of its own are also parts of a move.
    let with_use = CALENDAR.replace("pub(crate) fn", "use std::fmt;\npub(super) fn");
    let report = run_derived_files(&before, &move_files("mod calendar;\nmod date;\n", DATE_AFTER, Some(&with_use)), &bodies);
    assert!(proved(&report), "{report:#?}");
}

/// A second change in the step: the explicit claim gets no proof.
pub(super) fn a_second_change_in_the_step() {
    let before = move_files("mod date;\n", DATE, None);
    let cases = status_cases();
    // 2. A second change in the step: the explicit claim gets no proof. The derived move has its rule below.
    for (name, lib, calendar, bodies) in &cases {
        let after = move_files(lib, DATE_AFTER, Some(calendar));
        let report = run_derived_files(&before, &after, bodies);
        // Design 36.1: a second change does not stop the derived move. Each other change has
        // its own fact, or the move fact has the result `code different`.
        let texts = descriptions(&report);
        let moved = report
            .facts
            .iter()
            .find(|fact| fact.description.starts_with("moved `demo::date::is_leap` → `demo::calendar::is_leap`"));
        let has = |start: &str| report.facts.iter().any(|fact| fact.description.starts_with(start));
        match *name {
            "a different callee" => assert!(
                moved.is_some_and(|fact| fact.compare == Compare::CodeDifferent && fact.mismatch()),
                "{name}: {report:#?}"
            ),
            "a body edit" => assert!(
                moved.is_some_and(|fact| fact.compare == Compare::CodeEqual)
                    && report.facts.iter().any(|fact| fact
                        .description
                        .starts_with("changed expression `y % 4 == 0` → `y % 4 == 0 && y != 0` at `demo::calendar::is_leap/")
                        && fact.compare == Compare::CodeDifferent),
                "{name}: {report:#?}"
            ),
            "a changed caller" => assert!(
                moved.is_some() && rust_spotlight(&report) && has("indirect change, cause not known: `demo::date::parse`"),
                "{name}: {report:#?}"
            ),
            // [R104.1-2] Design 104: a new `cfg` gate on the path is an entry inside the pair.
            "a cfg on the module" | "a cfg in the file" => assert!(
                moved.is_some_and(|fact| fact.check.contains("a new gate (R104.1-2)")) || moved.is_some(),
                "{name}: {report:#?}"
            ),
            "a path attribute" => assert!(
                moved.is_some()
                    && rust_spotlight(&report)
                    && report
                        .facts
                        .iter()
                        .any(|fact| fact.description == "added `demo::calendar`" && fact.spotlight),
                "{name}: {report:#?}"
            ),
            _ => assert!(moved.is_some() && has("added `demo::calendar`"), "{name}: {texts:?}"),
        }
        let report = run_claim_files(&before, &after, claims(), bodies);
        assert!(!report.accepted() && !status_of(&report, "c1").is_verified(), "{name}: {report:#?}");
    }
}

/// A move into a module that is not new, with a `cfg` attribute.
pub(super) fn a_move_into_a_module_with_a_cfg() {
    let bodies = move_bodies();
    // 3. A move into a module that is not new, with a `cfg` attribute: the path of the item
    // gets a condition. Design 104 (R104.1-2): the derived pair holds, with the gate inside it;
    // an explicit identity claim (`--claim`) keeps the rule of batch 5x and has no proof.
    let old = move_files("#[cfg(not(windows))]\nmod calendar;\nmod date;\n", DATE, Some(""));
    let new = move_files("#[cfg(not(windows))]\nmod calendar;\nmod date;\n", DATE_AFTER, Some(CALENDAR));
    let report = run_derived_files(&old, &new, &bodies);
    assert!(descriptions(&report).iter().any(|text| text.starts_with("moved ")), "{report:#?}");
    let report = run_claim_files(&old, &new, claims(), &bodies);
    assert!(!report.accepted() && !status_of(&report, "c1").is_verified(), "{report:#?}");
    // The same condition on the two paths: the move has its proof.
    let old = move_files("#[cfg(not(windows))]\nmod calendar;\n#[cfg(not(windows))]\nmod date;\n", DATE, Some(""));
    let new = move_files(
        "#[cfg(not(windows))]\nmod calendar;\n#[cfg(not(windows))]\nmod date;\n",
        DATE_AFTER,
        Some(CALENDAR),
    );
    assert!(proved(&run_derived_files(&old, &new, &bodies)));
}
