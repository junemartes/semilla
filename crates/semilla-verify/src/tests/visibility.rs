//! The scenarios of the test of a visibility change of the public API.

use super::*;

/// A `pub` type with a private method, and a caller.
const YEAR: &str = "pub struct Year(pub u64);\nimpl Year {\n    fn leap(&self) -> bool {\n        self.0 % 4 == 0\n    }\n}\npub fn parse(y: u64) -> bool {\n    Year(y).leap()\n}\n";

/// The module `date` with a private function.
const DATE: &str = "pub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\nfn is_leap(y: u64) -> bool {\n    y % 4 == 0\n}\n";

/// The module `calendar` with a private function.
const CALENDAR: &str = "fn leap(y: u64) -> bool {\n    y % 4 == 0\n}\npub fn days(y: u64) -> u64 {\n    if leap(y) { 366 } else { 365 }\n}\n";

/// The library with a public and a private module.
const LIB: &str = "pub mod calendar;\nmod date;\n";

/// The end of the text of a visibility fact that adds an item to the public API.
const NOW: &str = " (the public API changes: a different crate can now use the item)";

/// The end of the text of a visibility fact that removes an item from the public API.
const GONE: &str = " (the public API changes: a different crate can no longer use the item)";

/// The compare results of the bodies of the steps.
fn vis_bodies() -> [(&'static str, BodyStatus); 9] {
    [
        ("demo::date::parse", equal("n0")),
        ("demo::date::is_leap", equal("n0")),
        ("demo::calendar::leap", equal("n0")),
        ("demo::calendar::days", equal("n0")),
        ("demo::calendar::is_leap", equal("n0")),
        ("demo::time::parse", equal("n0")),
        ("demo::time::is_leap", equal("n0")),
        ("demo::date::Year::leap", equal("n0")),
        ("demo (bin \"demo\")::calendar::leap", equal("n0")),
    ]
}

/// The items that a different crate can use with `LIB` (the record of the compiler).
fn cal() -> Vec<&'static str> {
    vec!["demo::calendar", "demo::calendar::days"]
}

/// `cal` and one more item.
fn cal_and(item: &'static str) -> Vec<&'static str> {
    let mut items = cal();
    items.push(item);
    items
}

/// The report of a step with the record of the compiler for each tree.
fn vis_report(before: &[(&str, &str)], after: &[(&str, &str)], records: [crate::records::testing::Compiled; 2], claims: Vec<Claim>) -> StepReport {
    let ((_d1, old), (_d2, new)) = (load_files(before), load_files(after));
    let oracle = FakeBodies(vis_bodies().iter().map(|(name, status)| ((*name).to_string(), status.clone())).collect());
    verify_compiled(records, [&old, &new], &step(claims), &oracle, true)
}

/// The visibility fact of a step: its text and its class. `api[0]`: the items that a different
/// crate can use before the step, `api[1]` after it.
fn visibility(before: &[(&str, &str)], after: &[(&str, &str)], api: [&[&str]; 2]) -> (String, Compare) {
    let report = vis_report(before, after, [public(api[0]), public(api[1])], Vec::new());
    assert!(report.accepted(), "{report:#?}");
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("visibility of "))
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert!(!fact.spotlight, "{report:#?}");
    (fact.description.clone(), fact.compare)
}

/// The files of the crate with the modules `date` and `calendar`.
fn files(lib: &'static str, date: &'static str, calendar: &'static str) -> Vec<(&'static str, &'static str)> {
    move_files(lib, date, Some(calendar))
}

/// A function in a public module: `private`, `pub(crate)`, and `pub`.
pub(super) fn a_function_in_a_public_module() {
    let base = files(LIB, DATE, CALENDAR);
    let leaked: &str = Box::leak(CALENDAR.replace("fn leap", "pub fn leap").into_boxed_str());
    let in_crate: &str = Box::leak(CALENDAR.replace("fn leap", "pub(crate) fn leap").into_boxed_str());
    // V1: `fn` → `pub fn` in a public module.
    let leap = cal_and("demo::calendar::leap");
    let (text, class) = visibility(&base, &files(LIB, DATE, leaked), [&cal(), &leap]);
    assert_eq!(
        (text, class),
        (
            format!("visibility of `demo::calendar::leap`: `private` → `pub`{NOW}"),
            Compare::CodeEqual
        )
    );
    // The reverse of V1.
    let (text, class) = visibility(&files(LIB, DATE, leaked), &base, [&leap, &cal()]);
    assert_eq!(
        (text, class),
        (
            format!("visibility of `demo::calendar::leap`: `pub` → `private`{GONE}"),
            Compare::CodeEqual
        )
    );
    // `private` → `pub(crate)`: no crate other than this one sees a difference.
    let (text, class) = visibility(&base, &files(LIB, DATE, in_crate), [&cal(), &cal()]);
    assert_eq!(
        (text, class),
        (
            "visibility of `demo::calendar::leap`: `private` → `pub(crate)`".to_string(),
            Compare::CodeEqual
        )
    );
    // `pub(crate)` → `pub` in a public module.
    let (text, class) = visibility(&files(LIB, DATE, in_crate), &files(LIB, DATE, leaked), [&cal(), &leap]);
    assert_eq!(
        (text, class),
        (
            format!("visibility of `demo::calendar::leap`: `pub(crate)` → `pub`{NOW}"),
            Compare::CodeEqual
        )
    );
}

/// `pub` in a private module, with and with no `pub use` line that can bring the item.
pub(super) fn a_function_in_a_private_module() {
    let public_date: &str = Box::leak(DATE.replace("fn is_leap", "pub fn is_leap").into_boxed_str());
    // `pub` in a private module with no re-export: the compiler gives no path from a
    // different crate. A `pub use` line of a different item of the module does not bring the
    // item, and a glob in a child module does not re-export the private module `date`.
    for lib in [
        LIB,
        "pub mod calendar;\nmod date;\npub use self::date::parse;\n",
        "pub mod calendar;\nmod date;\npub use self::date::{parse as read};\n",
        "pub mod calendar;\nmod date;\npub mod all {\n    pub use super::*;\n}\n",
    ] {
        let (text, class) = visibility(&files(lib, DATE, CALENDAR), &files(lib, public_date, CALENDAR), [&cal(), &cal()]);
        assert_eq!(
            (text, class),
            ("visibility of `demo::date::is_leap`: `private` → `pub`".to_string(), Compare::CodeEqual),
            "{lib}"
        );
    }
    // `pub` in a private module, and a `pub use` line that brings the item: by its name, by the
    // name of the module, with a glob, through an `as` name of a private `use` line, and from a
    // macro call. The compiler gives the item to a different crate.
    for lib in [
        "pub mod calendar;\nmod date;\npub use date::is_leap;\n",
        "pub mod calendar;\nmod date;\npub use self::date::{parse, is_leap as leap};\n",
        "pub mod calendar;\nmod date;\npub use crate::date as time;\n",
        "pub mod calendar;\nmod date;\npub use date::*;\n",
        "pub mod calendar;\nmod date;\nuse date as time;\npub use time::*;\n",
        "pub mod calendar;\nmod date;\nmacro_rules! export {\n    ($name:ident) => {\n        pub use $name::*;\n    };\n}\nexport!(date);\n",
    ] {
        let api = cal_and("demo::date::is_leap");
        let (text, class) = visibility(&files(lib, DATE, CALENDAR), &files(lib, public_date, CALENDAR), [&cal(), &api]);
        assert_eq!(
            (text, class),
            (format!("visibility of `demo::date::is_leap`: `private` → `pub`{NOW}"), Compare::CodeEqual),
            "{lib}"
        );
    }
    // A tree that does not build (a macro of a crate that the package does not have) has no
    // record: the line waits for the build, and no text rule gives a note.
    let lib = "pub mod calendar;\nmod date;\nother::export!(date);\n";
    let report = run_derived_files(&files(lib, DATE, CALENDAR), &files(lib, public_date, CALENDAR), &vis_bodies());
    assert!(
        report
            .facts
            .iter()
            .any(|fact| fact.description == "visibility of `demo::date::is_leap`: `private` → `pub`"),
        "{report:#?}"
    );
}

/// A method of a `pub` type, a method of a type that is not `pub`, and a module that becomes
/// public.
pub(super) fn a_method_or_a_module() {
    let year_public: &str = Box::leak(YEAR.replace("    fn leap", "    pub fn leap").into_boxed_str());
    // The compiler: `Year` is in a private module, and no public signature names it.
    let (text, class) = visibility(&files(LIB, YEAR, CALENDAR), &files(LIB, year_public, CALENDAR), [&cal(), &cal()]);
    assert_eq!(
        (text, class),
        (
            "visibility of `demo::date::Year::leap`: `private` → `pub`".to_string(),
            Compare::CodeEqual
        )
    );
    let hidden: &str = Box::leak(YEAR.replace("pub struct Year", "pub(crate) struct Year").into_boxed_str());
    let hidden_public: &str = Box::leak(hidden.replace("    fn leap", "    pub fn leap").into_boxed_str());
    let (text, class) = visibility(&files(LIB, hidden, CALENDAR), &files(LIB, hidden_public, CALENDAR), [&cal(), &cal()]);
    assert_eq!(
        (text, class),
        (
            "visibility of `demo::date::Year::leap`: `private` → `pub`".to_string(),
            Compare::CodeEqual
        )
    );
    // A module that becomes public.
    let date = ["demo::calendar", "demo::calendar::days", "demo::date", "demo::date::parse"];
    let (text, class) = visibility(
        &files(LIB, DATE, CALENDAR),
        &files("pub mod calendar;\npub mod date;\n", DATE, CALENDAR),
        [&cal(), &date],
    );
    assert_eq!(
        (text, class),
        (format!("visibility of `demo::date`: `private` → `pub`{NOW}"), Compare::CodeEqual)
    );
}

/// A move into the public module, with `pub`: the visibility is the fact to read.
pub(super) fn a_move_into_the_public_module() {
    let base = files(LIB, DATE, CALENDAR);
    // V2: a move into the public module, with `pub`. The move stays proved neutral, and the
    // visibility is the fact to read.
    let moved_date = "use crate::calendar::is_leap;\n\npub fn parse(y: u64) -> bool {\n    is_leap(y)\n}\n";
    let moved_calendar: &str = Box::leak(format!("{CALENDAR}pub fn is_leap(y: u64) -> bool {{\n    y % 4 == 0\n}}\n").into_boxed_str());
    let v2_bodies = [
        ("demo::date::parse", equal("n1")),
        ("demo::calendar::is_leap", equal("n0")),
        ("demo::calendar::leap", equal("n0")),
        ("demo::calendar::days", equal("n0")),
    ];
    let moved_api = cal_and("demo::calendar::is_leap");
    let ((_d1, old), (_d2, new)) = (load_files(&base), load_files(&files(LIB, moved_date, moved_calendar)));
    let oracle = FakeBodies(v2_bodies.iter().map(|(name, status)| ((*name).to_string(), status.clone())).collect());
    let report = verify_compiled([public(&cal()), public(&moved_api)], [&old, &new], &step(Vec::new()), &oracle, true);
    assert!(report.accepted(), "{report:#?}");
    let moved = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("moved `demo::date::is_leap` → `demo::calendar::is_leap`"))
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert_eq!(moved.compare, Compare::CodeEqual);
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("visibility of "))
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert_eq!(
        (fact.description.clone(), fact.compare),
        (
            format!("visibility of `demo::calendar::is_leap`: `private` → `pub`{NOW}"),
            Compare::CodeEqual
        )
    );
    let claims = vec![claim(
        "c1",
        "move-item",
        Some("demo::date::is_leap"),
        serde_json::json!({"to": "demo::calendar::is_leap"}),
    )];
    let report = run_claim_facts(&base, &files(LIB, moved_date, moved_calendar), claims, &v2_bodies);
    assert!(report.accepted() && status_of(&report, "c1").is_verified(), "{report:#?}");
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("visibility of "))
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert_eq!(fact.compare, Compare::CodeEqual, "{report:#?}");
}

/// A binary crate has no API for a different crate.
pub(super) fn a_binary_crate() {
    let leaked: &str = Box::leak(CALENDAR.replace("fn leap", "pub fn leap").into_boxed_str());
    // A binary crate has no API for a different crate: the change stays proved neutral.
    let main = "pub mod calendar;\nfn main() {\n    let _ = calendar::days(4);\n}\n";
    let binary = |calendar: &'static str| vec![("Cargo.toml", MANIFEST), ("src/main.rs", main), ("src/calendar.rs", calendar)];
    // The compiler: the unit is a binary, so no item is public.
    let bin = crate::records::testing::Compiled {
        all_public: true,
        binary: true,
        ..Default::default()
    };
    let report = vis_report(&binary(CALENDAR), &binary(leaked), [bin, bin], Vec::new());
    let fact = report
        .facts
        .iter()
        .find(|fact| fact.description.starts_with("visibility of "))
        .expect("the visibility fact");
    assert!(report.accepted() && !fact.spotlight, "{report:#?}");
    let (text, class) = (fact.description.clone(), fact.compare);
    assert_eq!(
        (text, class),
        (
            "visibility of `demo (bin \"demo\")::calendar::leap`: `private` → `pub`".to_string(),
            Compare::CodeEqual
        )
    ); // [R114-2] A `pub use` line at the root of a binary: only a binary unit compiles its
    // place, so no different crate can use the name.
    let reexport: &str = Box::leak(main.replace("fn main", "pub use calendar::days;\nfn main").into_boxed_str());
    let with_use = vec![("Cargo.toml", MANIFEST), ("src/main.rs", reexport), ("src/calendar.rs", CALENDAR)];
    let report = vis_report(&binary(CALENDAR), &with_use, [bin, bin], Vec::new());
    let text = format!("{report:?}");
    assert!(
        !report.facts.is_empty() && !text.contains("public API") && !text.contains("public name"),
        "{report:#?}"
    );
}
