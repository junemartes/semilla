//! [R118-5] The option `semilla expand --macros`: the differences of the expanded code of each
//! macro call of a step, with the class of each one (design 118). The text is data only: no
//! result of the step reads it.

use std::sync::Arc;

use anyhow::Result;
use semilla_syntax::Workspace;
use semilla_verify::expand::ExpansionUnit;

use super::App;

/// The expansion records of the two versions of a step, and the source tree of each version.
pub(crate) type ExpansionSides = (Arc<[Vec<ExpansionUnit>; 2]>, [Workspace; 2]);

impl App {
    /// The text of `semilla expand --macros` for the step that `--step` and `--commit` name.
    pub(crate) fn expand_macros(&mut self, step: Option<usize>, commit: Option<&str>) -> Result<String> {
        let (one, _) = self.named_step(step, commit)?;
        let (units, trees) = self.expansion_sides(&one.base_tree, &one.head_tree)?;
        // [R119-2] The renames of pass A: the outcome of the check of the step.
        let renames = self
            .check_set(&one, false)?
            .outcomes
            .into_iter()
            .next()
            .map_or_default(|outcome| outcome.renames);
        let versions = semilla_verify::macros::Versions {
            units: [&units[0], &units[1]],
            trees: [&trees[0], &trees[1]],
            renames: &renames,
        };
        // [R127-7] The outcome of the check of the step is in the store by the digest of its inputs.
        let store = crate::recstore::PhaseDb::of(&self.repo.cache_dir(), &one.base_tree, &one.head_tree);
        Ok(semilla_verify::macros::Outcome::of_store(&versions, store.as_deref()).text())
    }
}
