//! The fixture of the test of the scope of a property claim: a step that adds `demo::label`
//! and the type `demo::Label` with a `Display` impl and a `Drop` impl.

use super::*;

/// A type path with the crate that defines it.
pub(super) fn type_in(path: &str, krate: &str) -> (String, String) {
    (path.to_string(), krate.to_string())
}

/// The MIR facts of `demo::label` with the types `reach` that go to another crate and the
/// dropped types `drops`.
pub(super) fn label_facts(reach: Vec<(String, String)>, drops: Vec<(String, String)>) -> BodyFacts {
    BodyFacts {
        name: "demo::label".into(),
        reach_types: reach,
        drop_types: drops,
        ..Default::default()
    }
}

/// The MIR facts of the `Display` impl of `demo::Label`: it writes a file.
pub(super) fn fmt_facts() -> BodyFacts {
    BodyFacts {
        name: "<demo::Label as std::fmt::Display>::fmt".into(),
        externals: vec!["std::fs::write".into()],
        impl_of: vec!["demo::Label".into()],
        ..Default::default()
    }
}

/// The MIR facts of the `Drop` impl of `demo::Label`: it writes a file.
pub(super) fn drop_facts() -> BodyFacts {
    BodyFacts {
        name: "<demo::Label as std::ops::Drop>::drop".into(),
        externals: vec!["std::fs::write".into()],
        impl_of: vec!["demo::Label".into()],
        drop_of: Some("demo::Label".into()),
        ..Default::default()
    }
}

/// The result of the claim `op` on `demo::label` with the MIR facts `facts`.
pub(super) fn check_label_claim(facts: Vec<BodyFacts>, op: &str) -> semilla_core::report::ClaimResult {
    let before = "pub fn other() {}\n";
    let after = "pub fn other() {}\npub struct Label(pub u64);\npub fn label() -> u64 {\n    1\n}\n";
    let (_d1, old) = load(before);
    let (_d2, new) = load(after);
    let step = step(vec![claim("c1", op, Some("demo::label"), serde_json::json!({}))]);
    verify_step(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &MirFacts(facts),
        &NoOracle,
    )
    .report
    .claims[0]
        .clone()
}
