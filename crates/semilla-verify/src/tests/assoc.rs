//! The fixture and the scenarios of the test of the facts of associated items.

use super::*;

const BASE: &str = "#[derive(Clone)]\npub struct Kind;\npub struct Op(pub u8);\nimpl Op {\n    pub const DEFAULT: Op = Op(1);\n    const HIDDEN: u8 = 1;\n    pub fn get(&self) -> u8 {\n        self.0\n    }\n}\npub trait Named {\n    const NAME: &'static str;\n    type Out;\n}\nimpl Named for Op {\n    const NAME: &'static str = \"op\";\n    type Out = u8;\n}\nunsafe impl Sync for Op {}\npub fn limit() -> usize {\n    const MAX: usize = 32;\n    MAX\n}\n";
/// The tail of the fact text of an item that can change the public API.
pub(super) const API: &str = "(the public API can change: a different crate can use the item)";

/// The report of the step from `BASE` to `BASE` with the first `old` replaced by `new`.
pub(super) fn run_on_base(old: &str, new: &str) -> StepReport {
    let bodies = [("demo::Op::get", equal("n0")), ("demo::limit", equal("n0"))];
    assert!(BASE.contains(old), "{old}");
    // The compiler: each item is public, but the private constants.
    let record = crate::records::testing::Compiled {
        all_public: true,
        private: &["demo::Op::HIDDEN", "demo::limit::MAX"],
        ..Default::default()
    };
    let changed = BASE.replacen(old, new, 1);
    Compiled {
        texts: [BASE, &changed],
        records: [record, record],
    }
    .run(vec![], &bodies, true)
}

/// The text, the category, the API level, and the API changes of the one fact of the step
/// of `run_on_base`.
pub(super) fn one_fact(old: &str, new: &str) -> (String, Category, String, Vec<String>) {
    let report = run_on_base(old, new);
    assert_eq!(report.facts.len(), 1, "{old}: {:#?}", report.facts);
    (
        report.facts[0].description.clone(),
        report.facts[0].category,
        report.api_level.clone().unwrap_or_default(),
        report.api_changes.clone(),
    )
}

/// The facts of a new, a changed, and a removed associated constant or type.
pub(super) fn constant_facts() {
    // Rule 1 and rule 3: a new constant with an attribute and a visibility is one fact. No
    // general fact shows its tokens.
    let (text, category, level, api) = one_fact("    const HIDDEN", "    #[doc(hidden)]\n    pub const ANY: Op = Op(0);\n    const HIDDEN");
    assert_eq!(
        (text, category),
        (
            "added `demo::Op::ANY` (the public API changes: a different crate can now use the item)".to_string(),
            Category::Added
        )
    );
    assert_eq!((level.as_str(), api), ("minor", vec!["added `demo::Op::ANY`".to_string()]));
    // A changed value, a removed constant: the level is `major`.
    let (text, category, level, api) = one_fact("DEFAULT: Op = Op(1)", "DEFAULT: Op = Op(2)");
    assert_eq!(
        (text, category),
        (format!("value of `demo::Op::DEFAULT` changed: Op(1) → Op(2) {API}"), Category::Semantics)
    );
    assert_eq!((level.as_str(), api), ("major", vec!["signature of `demo::Op::DEFAULT`".to_string()]));
    let (text, category, level, api) = one_fact("    pub const DEFAULT: Op = Op(1);\n", "");
    assert_eq!(
        (text, category),
        (
            "removed `demo::Op::DEFAULT` (the public API changes: a different crate can no longer use the item)".to_string(),
            Category::Removed
        )
    );
    assert_eq!((level.as_str(), api), ("major", vec!["removed `demo::Op::DEFAULT`".to_string()]));
    // A private constant of an inherent impl is not a part of the public API.
    let (text, category, level, api) = one_fact("HIDDEN: u8 = 1", "HIDDEN: u8 = 2");
    assert_eq!(
        (text.as_str(), category),
        ("value of `demo::Op::HIDDEN` changed: 1 → 2", Category::Semantics)
    );
    assert_eq!((level.as_str(), api.len()), ("patch", 0));
    // A member of a trait impl has no visibility: the impl gives the answer.
    let (text, category, level, _) = one_fact("= \"op\"", "= \"operator\"");
    assert_eq!(
        (text, category, level.as_str()),
        (
            format!("value of `demo::<Op as Named>::NAME` changed: \"op\" → \"operator\" {API}"),
            Category::Semantics,
            "major"
        )
    );
    let (text, category, level, _) = one_fact("type Out = u8", "type Out = u16");
    assert_eq!(
        (text, category, level.as_str()),
        (
            format!("type of `demo::<Op as Named>::Out`: `type Out = u8;` → `type Out = u16;` {API}"),
            Category::Declaration,
            "major"
        )
    );
}

/// The facts of new methods and of a new impl block with a constant.
pub(super) fn method_and_impl_facts() {
    // New methods: one fact for each method, and no fact for the member list.
    let report = run_on_base(
        "    pub fn get",
        "    pub fn a(&self) -> u8 {\n        1\n    }\n    pub fn b(&self) -> u8 {\n        2\n    }\n    pub fn get",
    );
    assert_eq!(
        descriptions(&report),
        [
            "added `demo::Op::a` (the public API changes: a different crate can now use the item)",
            "added `demo::Op::b` (the public API changes: a different crate can now use the item)"
        ]
    );
    assert_eq!((report.api_level.as_deref(), report.api_changes.len()), (Some("minor"), 2), "{report:#?}");
    // The fact of a new impl block lists its members.
    // Design 56.2: the constant is an item, as a method, and it has its own fact.
    let report = run_on_base(
        "pub struct Op(pub u8);",
        "impl Kind {\n    /// Each kind.\n    pub const ALL: [u8; 1] = [1];\n}\npub struct Op(pub u8);",
    );
    assert_eq!(
        descriptions(&report),
        [
            "added `demo::Kind::ALL` (the public API changes: a different crate can now use the item)",
            "added `demo::impl Kind` with: `const ALL` (the public API changes: a different crate can now use the item)"
        ]
    );
    assert_eq!(
        (report.api_level.as_deref(), report.api_changes.clone()),
        (Some("minor"), vec!["added `demo::Kind::ALL`".to_string()])
    );
}
