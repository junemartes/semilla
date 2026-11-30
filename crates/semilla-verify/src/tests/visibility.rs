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

/// The visibility fact of a step: its text and its class.
fn visibility(before: &[(&str, &str)], after: &[(&str, &str)]) -> (String, Compare) {
    let bodies = vis_bodies();
    let report = run_derived_files(before, after, &bodies);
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
    let (text, class) = visibility(&base, &files(LIB, DATE, leaked));
    assert_eq!(
        (text, class),
        (
            format!("visibility of `demo::calendar::leap`: `private` → `pub`{NOW}"),
            Compare::CodeEqual
        )
    );
    // The reverse of V1.
    let (text, class) = visibility(&files(LIB, DATE, leaked), &base);
    assert_eq!(
        (text, class),
        (
            format!("visibility of `demo::calendar::leap`: `pub` → `private`{GONE}"),
            Compare::CodeEqual
        )
    );
    // `private` → `pub(crate)`: no crate other than this one sees a difference.
    let (text, class) = visibility(&base, &files(LIB, DATE, in_crate));
    assert_eq!(
        (text, class),
        (
            "visibility of `demo::calendar::leap`: `private` → `pub(crate)`".to_string(),
            Compare::CodeEqual
        )
    );
    // `pub(crate)` → `pub` in a public module.
    let (text, class) = visibility(&files(LIB, DATE, in_crate), &files(LIB, DATE, leaked));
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
    // `pub` in a private module with no re-export. A `pub use` line of a different item of
    // the module does not bring the item.
    for lib in [
        LIB,
        "pub mod calendar;\nmod date;\npub use self::date::parse;\n",
        "pub mod calendar;\nmod date;\npub use self::date::{parse as read};\n",
    ] {
        let (text, class) = visibility(&files(lib, DATE, CALENDAR), &files(lib, public_date, CALENDAR));
        assert_eq!(
            (text, class),
            ("visibility of `demo::date::is_leap`: `private` → `pub`".to_string(), Compare::CodeEqual),
            "{lib}"
        );
    }
    // `pub` in a private module, and a `pub use` line that can bring the item: by its name, by
    // the name of the module, with a glob, and through an `as` name of a private `use` line.
    for (lib, cause) in [
        (
            "pub mod calendar;\nmod date;\npub use date::is_leap;\n",
            "a `pub use` line names `is_leap`",
        ),
        (
            "pub mod calendar;\nmod date;\npub use self::date::{parse, is_leap as leap};\n",
            "a `pub use` line names `is_leap`",
        ),
        (
            "pub mod calendar;\nmod date;\npub use crate::date as time;\n",
            "a `pub use` line names `date`",
        ),
        ("pub mod calendar;\nmod date;\npub use date::*;\n", "a glob `pub use` line names `date`"),
        (
            "pub mod calendar;\nmod date;\nuse date as time;\npub use time::*;\n",
            "a glob `pub use` line names `time`",
        ),
        (
            "pub mod calendar;\nmod date;\npub mod all {\n    pub use super::*;\n}\n",
            "a glob `pub use` line with a relative path",
        ),
        (
            "pub mod calendar;\nmod date;\nmacro_rules! export {\n    ($name:ident) => {\n        pub use $name::*;\n    };\n}\nexport!(date);\n",
            "the macro `export!` has a `pub use` line",
        ),
        ("pub mod calendar;\nmod date;\nother::export!(date);\n", "a macro call names `date`"),
        (
            "pub mod calendar;\nmod date;\n#[path = \"date.rs\"]\npub mod time;\n",
            "the module `demo::time` has a `#[path]` attribute",
        ),
    ] {
        let (text, class) = visibility(&files(lib, DATE, CALENDAR), &files(lib, public_date, CALENDAR));
        assert!(
            text.starts_with("visibility of `demo::date::is_leap`: `private` → `pub` (the public API can change: ") && text.contains(cause),
            "{lib}: {text}"
        );
        assert_eq!(class, Compare::CodeEqual, "{lib}");
    }
}

/// A method of a `pub` type, a method of a type that is not `pub`, and a module that becomes
/// public.
pub(super) fn a_method_or_a_module() {
    let year_public: &str = Box::leak(YEAR.replace("    fn leap", "    pub fn leap").into_boxed_str());
    let (text, class) = visibility(&files(LIB, YEAR, CALENDAR), &files(LIB, year_public, CALENDAR));
    assert_eq!(class, Compare::CodeEqual, "{text}");
    assert!(
        text.contains("(the public API can change: the type `Year` is `pub`, and a public signature can give it to a different crate)"),
        "{text}"
    );
    let hidden: &str = Box::leak(YEAR.replace("pub struct Year", "pub(crate) struct Year").into_boxed_str());
    let hidden_public: &str = Box::leak(hidden.replace("    fn leap", "    pub fn leap").into_boxed_str());
    let (text, class) = visibility(&files(LIB, hidden, CALENDAR), &files(LIB, hidden_public, CALENDAR));
    assert_eq!(
        (text, class),
        (
            "visibility of `demo::date::Year::leap`: `private` → `pub`".to_string(),
            Compare::CodeEqual
        )
    );
    // A module that becomes public.
    let (text, class) = visibility(&files(LIB, DATE, CALENDAR), &files("pub mod calendar;\npub mod date;\n", DATE, CALENDAR));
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
    let report = run_derived_files(&base, &files(LIB, moved_date, moved_calendar), &v2_bodies);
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
    let (text, class) = visibility(&binary(CALENDAR), &binary(leaked));
    assert_eq!(
        (text, class),
        (
            "visibility of `demo (bin \"demo\")::calendar::leap`: `private` → `pub`".to_string(),
            Compare::CodeEqual
        )
    );
}
