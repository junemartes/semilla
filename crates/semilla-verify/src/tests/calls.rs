//! The fixture of the tests of the claim `calls-only`: a step that adds the function
//! `demo::save`, with the calls and the drop types of its MIR.

use super::*;

/// The result of the claim `calls-only` with the list `calls` on `demo::save`, when its MIR
/// calls `externals` and drops values of the types `drops`.
pub(super) fn check_calls_only(externals: &[&str], drops: &[&str], calls: &serde_json::Value) -> semilla_core::report::ClaimResult {
    let before = "pub fn other() {}\n";
    let after = "pub fn other() {}\npub fn save() -> u64 {\n    1\n}\n";
    let (_d1, old) = load(before);
    let (_d2, new) = load(after);
    let step = step(vec![claim("c1", "calls-only", Some("demo::save"), serde_json::json!({ "calls": calls }))]);
    // The driver gives the crate that defines each callee: `std::iter` is a re-export of `core`.
    let origins = externals
        .iter()
        .filter_map(|call| {
            call.strip_prefix("std::iter::")
                .map(|rest| (call.to_string(), ("core".to_string(), format!("core::iter::traits::iterator::{rest}"))))
        })
        .collect();
    let facts = BodyFacts {
        name: "demo::save".into(),
        externals: externals.iter().map(std::string::ToString::to_string).collect(),
        origins,
        drop_types: drops.iter().map(|ty| (ty.to_string(), "std".to_string())).collect(),
        ..Default::default()
    };
    verify_step(
        &StepInput {
            step: &step,
            before: &old,
            after: &new,
        },
        &MirFacts(vec![facts]),
        &NoOracle,
    )
    .report
    .claims[0]
        .clone()
}
