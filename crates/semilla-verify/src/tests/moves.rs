//! The scenarios of the test of the moves of a constant and of a struct with an `impl` block.

use super::*;

// A struct with an `impl` block.
const YEAR: &str = "pub struct Year(pub u64);\nimpl Year {\n    pub fn leap(&self) -> bool {\n        self.0 % 4 == 0\n    }\n}\n";
const PARSE: &str = "pub fn parse(y: u64) -> bool {\n    Year(y).leap()\n}\n";

/// A moved constant has its proof, and a moved constant with a different value has a second fact.
pub(super) fn moved_constant_keeps_its_proof() {
    // A constant.
    let before = move_files(
        "mod date;\n",
        "const LIMIT: u64 = 4;\npub fn parse(y: u64) -> bool {\n    y % LIMIT == 0\n}\n",
        None,
    );
    let after = move_files(
        "mod calendar;\nmod date;\n",
        "use crate::calendar::LIMIT;\npub fn parse(y: u64) -> bool {\n    y % LIMIT == 0\n}\n",
        Some("pub(crate) const LIMIT: u64 = 4;\n"),
    );
    let bodies = [("demo::date::parse", equal("n1")), ("demo::calendar::LIMIT", equal("n0"))];
    let report = run_derived_files(&before, &after, &bodies);
    assert!(
        report.accepted()
            && descriptions(&report)
                .iter()
                .any(|text| text.starts_with("moved `demo::date::LIMIT` → `demo::calendar::LIMIT`")),
        "{report:#?}"
    );
    assert_move_claim_verified(&before, &after, "demo::date::LIMIT", "demo::calendar::LIMIT", &bodies);
    // A different value is not a move.
    let changed = move_files(
        "mod calendar;\nmod date;\n",
        "use crate::calendar::LIMIT;\npub fn parse(y: u64) -> bool {\n    y % LIMIT == 0\n}\n",
        Some("pub(crate) const LIMIT: u64 = 5;\n"),
    );
    let report = run_derived_files(
        &before,
        &changed,
        &[("demo::date::parse", different(false)), ("demo::calendar::LIMIT", different(false))],
    );
    // Design 36.1: the move is one fact, and the value is a second fact with the changed bodies.
    let texts = descriptions(&report);
    assert_eq!(
        texts,
        [
            "moved `demo::date::LIMIT` → `demo::calendar::LIMIT`, with 1 `use` line(s)",
            "visibility of `demo::calendar::LIMIT`: `private` → `pub(crate)`",
            "value of `demo::calendar::LIMIT` changed: 4 → 5"
        ]
    );
    assert!(
        report.facts[0].compare == Compare::CodeEqual
            && report.facts[2].category == Category::Semantics
            && report.facts[2].affected == ["demo::calendar::LIMIT", "demo::date::parse"],
        "{report:#?}"
    );
}

/// A moved struct with an `impl` block has its proof, and an edit in its method is a fact at
/// the new path.
pub(super) fn moved_struct_keeps_its_proof() {
    let date = format!("{YEAR}{PARSE}");
    let date_after = format!("use crate::calendar::Year;\n{PARSE}");
    let before = move_files("mod date;\n", &date, None);
    let after = move_files("mod calendar;\nmod date;\n", &date_after, Some(YEAR));
    let bodies = [("demo::date::parse", equal("n1")), ("demo::calendar::Year::leap", equal("n1"))];
    let report = run_derived_files(&before, &after, &bodies);
    assert!(
        report.accepted()
            && descriptions(&report)
                .iter()
                .any(|text| text.starts_with("moved `demo::date::Year` → `demo::calendar::Year`")),
        "{report:#?}"
    );
    assert!(
        !descriptions(&report)
            .iter()
            .any(|text| text.contains("added") || text.contains("removed")),
        "{report:#?}"
    );
    assert_move_claim_verified(&before, &after, "demo::date::Year", "demo::calendar::Year", &bodies);
    // An edit in a method of the moved type (design 36.1): the edit is a fact at the new path.
    let edited = YEAR.replace("% 4", "% 400");
    let after = move_files("mod calendar;\nmod date;\n", &date_after, Some(&edited));
    let report = run_derived_files(
        &before,
        &after,
        &[("demo::date::parse", equal("n1")), ("demo::calendar::Year::leap", different(false))],
    );
    assert_eq!(
        descriptions(&report),
        [
            "moved `demo::date::Year` → `demo::calendar::Year`, with 1 impl and 1 `use` line(s)",
            "changed literal `4` → `400` at `demo::calendar::Year::leap/tail/lhs/rhs`"
        ]
    );
    assert!(
        report.facts[0].compare == Compare::CodeEqual
            && report.facts[1].compare == Compare::CodeDifferent
            && report.facts[1].affected == ["demo::calendar::Year::leap"],
        "{report:#?}"
    );
}

/// The claim `move-item` from `from` to `to` holds on the step from `before` to `after`.
fn assert_move_claim_verified(before: &[(&str, &str)], after: &[(&str, &str)], from: &str, to: &str, bodies: &[(&str, BodyStatus)]) {
    let claims = vec![claim("c1", "move-item", Some(from), serde_json::json!({"to": to}))];
    let report = run_claim_files(before, after, claims, bodies);
    assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
}
