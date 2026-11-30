//! The scenarios of the test of a hidden change next to a derived identity.

use super::*;

/// A field rename and a changed literal in the same body are two facts.
pub(super) fn rename_and_literal_in_one_body() {
    // Design 36.1: a rename and a changed literal in the same body. The rename is one fact, and
    // the literal is a second fact with the changed body.
    let before = "#[derive(Debug)]\npub struct Account {\n    pub balance: u32,\n}\npub fn get(a: &Account) -> u32 {\n    a.balance + 1\n}\n";
    let after = before
        .replace("pub balance: u32", "pub cents: u32")
        .replace("a.balance + 1", "a.cents + 2");
    let debug = "<demo::Account as std::fmt::Debug>::fmt";
    let report = run_derived(before, &after, &[("demo::get", different(false)), (debug, different(false))]);
    let texts = descriptions(&report);
    assert_eq!(texts[0], "renamed `demo::Account.balance` → `demo::Account.cents`", "{texts:?}");
    // The body with the literal is not a body of the rename fact.
    assert!(
        report.facts[0].category == Category::Rename && report.facts[0].affected == [debug],
        "{:#?}",
        report.facts[0]
    );
    assert!(
        report
            .facts
            .iter()
            .any(|f| f.description == "changed literal `1` → `2` at `demo::get/tail/rhs`"
                && f.compare == Compare::CodeDifferent
                && f.affected == ["demo::get"]),
        "{:#?}",
        report.facts
    );
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

/// A move is one fact, and a dropped `pub` or a body change is a second fact.
pub(super) fn move_with_visibility_and_body_change() {
    // A move: the derived fact with no claim.
    let bodies = [("demo::b::over", equal("n0")), ("demo::b::run", equal("n1"))];
    let report = run_derived(MOVE_BEFORE, MOVE_AFTER, &bodies);
    assert!(
        descriptions(&report)
            .iter()
            .any(|d| d.starts_with("moved `demo::a::over` → `demo::b::over`")),
        "{report:#?}"
    );
    // A move and a dropped `pub`: the move is one fact, and the visibility is a second fact.
    let narrow = MOVE_AFTER.replace("    pub fn over", "    fn over");
    // The compiler: each item is public, but `over` after the step.
    let report = Compiled {
        texts: [MOVE_BEFORE, &narrow],
        records: [
            all_public(),
            crate::records::testing::Compiled {
                all_public: true,
                private: &["demo::b::over"],
                ..Default::default()
            },
        ],
    }
    .run(vec![], &bodies, true);
    let texts = descriptions(&report);
    assert_eq!(
        texts,
        [
            "moved `demo::a::over` → `demo::b::over`, with 2 `use` line(s)",
            "visibility of `demo::b::over`: `pub` → `private` (the public API changes: a different crate can no longer use the item)"
        ]
    );
    assert!(
        report.facts[0].compare == Compare::CodeEqual && report.facts[1].category == Category::Visibility && report.notes.is_empty(),
        "{report:#?}"
    );
    // A move and a body change: the edit is a fact at the new path, with the changed body.
    let changed = MOVE_AFTER.replace("x > LIMIT", "x >= LIMIT");
    let report = run_derived(
        MOVE_BEFORE,
        &changed,
        &[("demo::b::over", different(false)), ("demo::b::run", equal("n1"))],
    );
    let moved = report
        .facts
        .iter()
        .find(|f| f.description.starts_with("moved `demo::a::over` → `demo::b::over`"))
        .unwrap();
    assert!(
        moved.compare == Compare::CodeEqual && moved.affected.is_empty() && !moved.mismatch(),
        "{moved:#?}"
    );
    assert!(
        report
            .facts
            .iter()
            .any(|f| f.description == "changed operator `x > LIMIT` → `x >= LIMIT` at `demo::b::over/tail`"
                && f.category == Category::Semantics
                && f.compare == Compare::CodeDifferent
                && f.affected == ["demo::b::over"]),
        "{:#?}",
        report.facts
    );
    assert!(
        !descriptions(&report)
            .iter()
            .any(|d| d.starts_with("added `") || d.starts_with("removed `")),
        "{:?}",
        descriptions(&report)
    );
}

/// A function rename keeps its proof only when an edit explains the change of its body.
pub(super) fn function_rename_with_literal() {
    // A function rename and a changed literal in its body.
    let before = "pub fn percent(a: u64) -> u64 {\n    a / 100\n}\npub fn charge(a: u64) -> u64 {\n    percent(a) + 1\n}\n";
    let after = before.replace("percent", "pct").replace("a / 100", "a / 10");
    let report = run_derived(before, &after, &[("demo::pct", different(false)), ("demo::charge", equal("n0"))]);
    let renamed = report
        .facts
        .iter()
        .find(|f| f.description == "renamed `demo::percent` → `demo::pct`")
        .unwrap();
    assert!(renamed.compare == Compare::CodeEqual && !renamed.mismatch(), "{renamed:#?}");
    assert!(
        report
            .facts
            .iter()
            .any(|f| f.description == "changed literal `100` → `10` at `demo::pct/tail/rhs`"
                && f.compare == Compare::CodeDifferent
                && f.affected == ["demo::pct"]),
        "{:#?}",
        report.facts
    );
    // Rule 4: the body of the renamed item changes, and no edit explains it. The rename fact
    // has the result `code different` and the mismatch mark.
    let after = before.replace("percent", "pct");
    let report = run_derived(before, &after, &[("demo::pct", different(false)), ("demo::charge", equal("n0"))]);
    let renamed = report
        .facts
        .iter()
        .find(|f| f.description == "renamed `demo::percent` → `demo::pct`")
        .unwrap();
    assert!(
        renamed.compare == Compare::CodeDifferent && renamed.mismatch() && renamed.affected == ["demo::pct"],
        "{renamed:#?}"
    );
}
