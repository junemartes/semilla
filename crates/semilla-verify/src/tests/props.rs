//! The fixture of the test of the property claims: the step from `PROPS_BEFORE` to
//! `PROPS_AFTER` with a list of claims.

use super::*;

/// The two loaded trees of the step and the step with its claims. The fields drop in the
/// reverse order of their load.
pub(super) struct PropsStep {
    step: Step,
    new: Workspace,
    _d2: tempfile::TempDir,
    old: Workspace,
    _d1: tempfile::TempDir,
}

impl PropsStep {
    /// The step with the claims `claims`.
    pub(super) fn new(claims: Vec<Claim>) -> Self {
        let (d1, old) = load(PROPS_BEFORE);
        let (d2, new) = load(PROPS_AFTER);
        let step = step(claims);
        Self {
            step,
            new,
            _d2: d2,
            old,
            _d1: d1,
        }
    }

    /// The report of the step with the MIR facts of `bodies`.
    pub(super) fn report(&self, bodies: &impl BodyOracle) -> StepReport {
        verify_step(
            &StepInput {
                step: &self.step,
                before: &self.old,
                after: &self.new,
            },
            bodies,
            &NoOracle,
        )
        .report
    }
}
