//! The scenarios of the test of a rename or a move that changes the public API.

use super::*;

/// The API fact of the rename of `days`.
const RENAME: &str = "public API: `demo::calendar::days` is now `demo::calendar::day_count` (a different crate can no longer use the old path)";

/// The module `date` with a public function.
const DATE: &str = "pub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\npub fn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The module `date` after the move of `is_leap`.
const DATE_MOVED: &str = "use crate::calendar::is_leap;\n\npub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\n";

/// The module `calendar` with a private and a public function.
const CALENDAR: &str = "fn leap(y: u64) -> bool {\n    y % 4 == 0\n}\npub fn days(y: u64) -> u64 {\n    if leap(y) { 366 } else { 365 }\n}\n";

/// The library with a public and a private module.
const LIB: &str = "pub mod calendar;\nmod date;\n";

/// The library with two private modules.
const PRIVATE: &str = "mod calendar;\nmod date;\n";

/// The module `calendar` after the move of `is_leap`.
fn moved_calendar() -> String {
    format!("{CALENDAR}pub fn is_leap(y: u64) -> bool {{\n    y % 4 == 0\n}}\n")
}

/// The compare results of the bodies of the steps.
fn api_bodies() -> [(&'static str, BodyStatus); 7] {
    [
        ("demo::date::parse", equal("n1")),
        ("demo::date::is_leap", equal("n0")),
        ("demo::calendar::is_leap", equal("n0")),
        ("demo::calendar::leap", equal("n0")),
        ("demo::calendar::leap_year", equal("n0")),
        ("demo::calendar::days", equal("n1")),
        ("demo::calendar::day_count", equal("n1")),
    ]
}

/// The items that a different crate can use with `LIB`, `DATE`, and `CALENDAR` (the record of
/// the compiler).
fn lib_api() -> Vec<&'static str> {
    vec!["demo::calendar", "demo::calendar::days"]
}

/// `lib_api` after the move of `is_leap` into `calendar`.
fn moved_api() -> Vec<&'static str> {
    vec!["demo::calendar", "demo::calendar::days", "demo::calendar::is_leap"]
}

/// The report of a step with the record of the compiler for each tree: `api[0]` has the items
/// that a different crate can use before the step, `api[1]` after it.
fn run_api(trees: [&[(&str, &str)]; 2], api: [&[&str]; 2], claims: Vec<Claim>, bodies: &[(&str, BodyStatus)]) -> StepReport {
    run_api_exports(trees, [public(api[0]), public(api[1])], claims, bodies)
}

/// `run_api` with the records of the compiler of the two trees, with their exports.
fn run_api_exports(
    trees: [&[(&str, &str)]; 2],
    records: [crate::records::testing::Compiled; 2],
    claims: Vec<Claim>,
    bodies: &[(&str, BodyStatus)],
) -> StepReport {
    let (_d1, old) = load_files(trees[0]);
    let (_d2, new) = load_files(trees[1]);
    let oracle = FakeBodies(bodies.iter().map(|(name, status)| ((*name).to_string(), status.clone())).collect());
    verify_compiled(records, [&old, &new], &step(claims), &oracle, true)
}

/// The name `name` of `demo::date` from the glob import of its first line.
fn date_glob(name: &'static str) -> crate::records::testing::TestExport<'static> {
    crate::records::testing::TestExport {
        module: "demo::date",
        name,
        path: if name == "days" {
            "demo::calendar::days"
        } else {
            "demo::calendar::is_leap"
        },
        file: "src/date.rs",
        line: 1,
        glob: true,
        public: true,
    }
}

/// The API facts of a report. Each one has the class `other`, no spotlight, and no reason.
fn api(report: &StepReport) -> Vec<String> {
    let facts: Vec<&semilla_core::Fact> = report.facts.iter().filter(|fact| fact.description.contains("public API")).collect();
    assert!(
        facts
            .iter()
            .all(|fact| matches!(fact.compare, Compare::NoCode | Compare::CodeEqual) && !fact.spotlight && fact.reason.is_none()),
        "{report:#?}"
    );
    facts.iter().map(|fact| fact.description.clone()).collect()
}

/// The identity fact of a derived rename or move: it stays proved neutral.
fn proved(report: &StepReport, start: &str) {
    assert!(report.accepted(), "{report:#?}");
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with(start))
        .unwrap_or_else(|| panic!("{start}: {report:#?}"));
    assert_eq!(fact.compare, Compare::CodeEqual, "{report:#?}");
}

/// A `pub fn` moves from a private module into a public module, and back.
pub(super) fn a_move_into_a_public_module() {
    let moved_calendar = moved_calendar();
    let bodies = api_bodies();
    // V3: a `pub fn` moves from a private module into a public module, with no visibility edit.
    let before = move_files(LIB, DATE, Some(CALENDAR));
    let after = move_files(LIB, DATE_MOVED, Some(&moved_calendar));
    let report = run_api([&before, &after], [&lib_api(), &moved_api()], Vec::new(), &bodies);
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(api(&report), ["public API: a different crate can now use `demo::calendar::is_leap`"]);
    assert_eq!(report.facts.len(), 2, "{report:#?}");
    // The text report shows the new fact with its class, and no line asks for a reason.
    let text = views::text_report(std::slice::from_ref(&report));
    assert!(
        text.contains("public API: a different crate can now use `demo::calendar::is_leap` [move · no code]") && !text.contains("needs a reason"),
        "{text}"
    );
    // The kind of the group stays `move`: the new fact is no second change.
    assert_eq!(semilla_core::report::derived_kind(&[&report]), Some(semilla_core::GroupKind::Move));
    // The reverse of V3: the item goes out of the public API.
    let report = run_api([&after, &before], [&moved_api(), &lib_api()], Vec::new(), &bodies);
    proved(&report, "moved `demo::calendar::is_leap` → `demo::date::is_leap`");
    assert_eq!(
        api(&report),
        ["public API: a different crate can no longer use `demo::calendar::is_leap`"]
    );
    // V3 with the claim `move-item`: the claim stays verified.
    let claims = vec![claim(
        "c1",
        "move-item",
        Some("demo::date::is_leap"),
        serde_json::json!({"to": "demo::calendar::is_leap"}),
    )];
    let report = run_api([&before, &after], [&lib_api(), &moved_api()], claims, &bodies);
    assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
    assert_eq!(api(&report), ["public API: a different crate can now use `demo::calendar::is_leap`"]);
}

/// A rename of a `pub fn` in a public module and in a private module.
pub(super) fn a_rename_of_a_pub_fn() {
    let bodies = api_bodies();
    let before = move_files(LIB, DATE, Some(CALENDAR));
    // A rename of a `pub fn` in a public module: the old public name stops to exist.
    let renamed = CALENDAR.replace("days", "day_count");
    let after = move_files(LIB, DATE, Some(&renamed));
    let renamed_api = ["demo::calendar", "demo::calendar::day_count"];
    let report = run_api([&before, &after], [&lib_api(), &renamed_api], Vec::new(), &bodies);
    proved(&report, "renamed `demo::calendar::days` → `demo::calendar::day_count`");
    assert_eq!(api(&report), [RENAME]);
    assert_eq!(semilla_core::report::derived_kind(&[&report]), Some(semilla_core::GroupKind::Rename));
    // The same rename with the claim `rename`: accepted, the claim is verified.
    let claims = || {
        vec![claim(
            "c1",
            "rename",
            Some("demo::calendar::days"),
            serde_json::json!({"to": "day_count"}),
        )]
    };
    let report = run_api([&before, &after], [&lib_api(), &renamed_api], claims(), &bodies);
    assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
    assert_eq!(api(&report), [RENAME]);
    // The public module is a private module: no different crate can use the name.
    let report = run_api(
        [&move_files(PRIVATE, DATE, Some(CALENDAR)), &move_files(PRIVATE, DATE, Some(&renamed))],
        [&[], &[]],
        Vec::new(),
        &bodies,
    );
    proved(&report, "renamed `demo::calendar::days` → `demo::calendar::day_count`");
    assert_eq!((api(&report).len(), report.facts.len()), (0, 1), "{report:#?}");
}

/// A rename or a move of a private function: no new fact.
pub(super) fn a_private_function() {
    let moved_calendar = moved_calendar();
    let bodies = api_bodies();
    let before = move_files(LIB, DATE, Some(CALENDAR));
    // A rename of a private function: no new fact.
    let private = CALENDAR.replace("leap", "leap_year");
    let report = run_api(
        [&before, &move_files(LIB, DATE, Some(&private))],
        [&lib_api(), &lib_api()],
        Vec::new(),
        &bodies,
    );
    proved(&report, "renamed `demo::calendar::leap` → `demo::calendar::leap_year`");
    assert_eq!((api(&report).len(), report.facts.len()), (0, 1), "{report:#?}");
    let claims = vec![claim(
        "c1",
        "rename",
        Some("demo::calendar::leap"),
        serde_json::json!({"to": "leap_year"}),
    )];
    let report = run_api(
        [&before, &move_files(LIB, DATE, Some(&private))],
        [&lib_api(), &lib_api()],
        claims,
        &bodies,
    );
    assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
    assert_eq!((api(&report).len(), report.facts.len()), (0, 0), "{report:#?}");

    // A move of a private function between two private modules: no new fact.
    let date = DATE.replace("pub fn is_leap", "fn is_leap");
    let calendar = moved_calendar.replace("pub fn is_leap", "pub(crate) fn is_leap");
    let report = run_api(
        [
            &move_files(PRIVATE, &date, Some(CALENDAR)),
            &move_files(PRIVATE, DATE_MOVED, Some(&calendar)),
        ],
        [&[], &[]],
        Vec::new(),
        &bodies,
    );
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(api(&report).len(), 0, "{report:#?}");
    assert_eq!(descriptions(&report).len(), 2, "{report:#?}");
}

/// A visibility fact with an API text, and a glob `pub use` line that can bring the old path.
pub(super) fn a_visibility_fact_or_a_glob() {
    let moved_calendar = moved_calendar();
    let bodies = api_bodies();
    let date = DATE.replace("pub fn is_leap", "fn is_leap");
    // Rule 6 (V2): the step has a visibility fact with an API text for the same item. One
    // fact is sufficient.
    let report = run_api(
        [
            &move_files(LIB, &date, Some(CALENDAR)),
            &move_files(LIB, DATE_MOVED, Some(&moved_calendar)),
        ],
        [&lib_api(), &moved_api()],
        Vec::new(),
        &bodies,
    );
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(
        api(&report),
        ["visibility of `demo::calendar::is_leap`: `private` → `pub` (the public API changes: a different crate can now use the item)"]
    );

    // A glob `pub use` line of the root gives each public item of `date` to a different crate.
    // After the move, `date` has `is_leap` through a private `use` line only: the glob does not
    // give it (the effective visibility of the compiler).
    let glob = "mod calendar;\nmod date;\npub use date::*;\n";
    let report = run_api(
        [
            &move_files(glob, DATE, Some(CALENDAR)),
            &move_files(glob, DATE_MOVED, Some(&moved_calendar)),
        ],
        [&["demo::date::parse", "demo::date::is_leap"], &["demo::date::parse"]],
        Vec::new(),
        &bodies,
    );
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(api(&report), ["public API: a different crate can no longer use `demo::date::is_leap`"]);
}

/// A move between two public modules.
pub(super) fn two_public_modules() {
    let moved_calendar = moved_calendar();
    let bodies = api_bodies();
    // A move between two public modules. A `pub use` line can keep the old path: then the
    // text does not say that the old path stops.
    let both = "pub mod calendar;\npub mod date;\n";
    let old_api = [
        "demo::calendar",
        "demo::calendar::days",
        "demo::date",
        "demo::date::parse",
        "demo::date::is_leap",
    ];
    let new_api = [
        "demo::calendar",
        "demo::calendar::days",
        "demo::calendar::is_leap",
        "demo::date",
        "demo::date::parse",
    ];
    let report = run_api(
        [
            &move_files(both, DATE, Some(CALENDAR)),
            &move_files(both, DATE_MOVED, Some(&moved_calendar)),
        ],
        [&old_api, &new_api],
        Vec::new(),
        &bodies,
    );
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(
        api(&report),
        ["public API: `demo::date::is_leap` is now `demo::calendar::is_leap` (a different crate can no longer use the old path)"]
    );
    let glob = |date: &str| format!("pub use crate::calendar::*;\n\n{}", date.replace("use crate::calendar::is_leap;\n\n", ""));
    // The resolver: before, the glob gives `days` (the module defines `is_leap`); after, it
    // gives `days` and `is_leap`.
    let (glob_before, glob_after) = ([date_glob("days")], [date_glob("days"), date_glob("is_leap")]);
    let records = [(&old_api, &glob_before[..]), (&new_api, &glob_after[..])]
        .map(|(items, exports)| crate::records::testing::Compiled { exports, ..public(items) });
    let report = run_api_exports(
        [
            &move_files(both, &glob(DATE), Some(CALENDAR)),
            &move_files(both, &glob(DATE_MOVED), Some(&moved_calendar)),
        ],
        records,
        Vec::new(),
        &bodies,
    );
    proved(&report, "moved `demo::date::is_leap` → `demo::calendar::is_leap`");
    assert_eq!(
        api(&report),
        ["public API: `demo::date::is_leap` is now `demo::calendar::is_leap` (a `pub use` line keeps the old path)"]
    );
}

/// A variant and a method of a trait: the enum and the trait give the answer.
pub(super) fn a_variant_or_a_trait_method() {
    // A variant has no visibility of its own: the enum gives the answer.
    for (vis, expected) in [("pub ", 1), ("", 0)] {
        let before = format!(
            "{vis}enum Event {{\n    Open,\n    Close,\n}}\npub fn code(e: &Event) -> u32 {{\n    match e {{\n        Event::Open => 1,\n        Event::Close => 2,\n    }}\n}}\n"
        );
        let after = before.replace("Open", "Opened");
        let claims = vec![claim("c1", "rename", Some("demo::Event::Open"), serde_json::json!({"to": "Opened"}))];
        // The compiler: a variant of a public enum is public.
        let items: &[&str] = if vis.is_empty() {
            &["demo::code"]
        } else {
            &[
                "demo::code",
                "demo::Event",
                "demo::Event::Open",
                "demo::Event::Opened",
                "demo::Event::Close",
            ]
        };
        let report = run_api(
            [
                &[("Cargo.toml", MANIFEST), ("src/lib.rs", &before)],
                &[("Cargo.toml", MANIFEST), ("src/lib.rs", &after)],
            ],
            [items, items],
            claims,
            &[("demo::code", equal("n1"))],
        );
        assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
        let facts = api(&report);
        assert_eq!(facts.len(), expected, "{report:#?}");
        assert!(facts.iter().all(|text| text == "public API: `demo::Event::Open` is now `demo::Event::Opened` (a different crate can no longer use the old path)"), "{facts:?}");
    }
    // A method of a trait has no visibility of its own: the trait gives the answer.
    for (vis, expected) in [("pub ", 1), ("", 0)] {
        let before = format!(
            "pub struct A;\n{vis}trait Price {{\n    fn price(&self) -> u32;\n    fn twice(&self) -> u32 {{\n        self.price() * 2\n    }}\n}}\nimpl Price for A {{\n    fn price(&self) -> u32 {{\n        3\n    }}\n}}\npub fn total(a: &A) -> u32 {{\n    a.price()\n}}\n"
        );
        let after = before.replace("price", "cost");
        let claims = vec![claim("c1", "rename", Some("demo::Price::price"), serde_json::json!({"to": "cost"}))];
        let bodies = [
            ("demo::Price::twice", equal("n0")),
            ("demo::<A as Price>::cost", equal("n0")),
            ("demo::total", equal("n0")),
        ];
        // The compiler: a method of a public trait is public.
        let items: &[&str] = if vis.is_empty() {
            &["demo::A", "demo::total"]
        } else {
            &[
                "demo::A",
                "demo::total",
                "demo::Price",
                "demo::Price::price",
                "demo::Price::cost",
                "demo::Price::twice",
            ]
        };
        let report = run_api(
            [
                &[("Cargo.toml", MANIFEST), ("src/lib.rs", &before)],
                &[("Cargo.toml", MANIFEST), ("src/lib.rs", &after)],
            ],
            [items, items],
            claims,
            &bodies,
        );
        assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
        let facts = api(&report);
        assert_eq!(facts.len(), expected, "{report:#?}");
        assert!(
            facts
                .iter()
                .all(|text| text == "public API: `demo::Price::price` is now `demo::Price::cost` (a different crate can no longer use the old path)"),
            "{facts:?}"
        );
    }
}
