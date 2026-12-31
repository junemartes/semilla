//! The verification report of the demo data set.

use semilla_core::{Report, StepReport};

use super::demo_changeset;

/// Builds the verification report for [`demo_changeset`]: the step 5 has an error, so the change
/// set is rejected.
#[must_use]
pub fn demo_report() -> Report {
    let steps = demo_changeset()
        .steps
        .into_iter()
        .map(|step| StepReport {
            step: step.index,
            errors: match step.index {
                5 => vec!["the intent file does not make the tree of the step: `shop_core/src/billing.rs` differs".into()],
                _ => Vec::new(),
            },
            intent: step.intent,
            ..StepReport::default()
        })
        .collect();
    Report {
        steps,
        warnings: vec!["the item `shop_core::report::summary` has a new default".into()],
        phase: "full".into(),
        ..Report::default()
    }
}
