//! [R118-5] The option `semilla expand --macros`: the differences of the expanded code of each
//! macro call of a step, with the class of each one (design 118). The text is data only: no
//! result of the step reads it.

use anyhow::Result;
use semilla_level::{At, Level as _};

use super::App;

impl App {
    /// The text of `semilla expand --macros` for the step that `--step` and `--commit` name.
    pub(crate) fn expand_macros(&mut self, step: Option<usize>, commit: Option<&str>) -> Result<String> {
        let (one, _) = self.named_step(step, commit)?;
        let (expansion, code) = self.expansion_step(&one.base_tree, &one.head_tree)?;
        let repo = self.repo.clone();
        let at = At {
            repo: &repo,
            mode: self.mode,
        };
        self.with_level(|app, level| {
            level.expand_macros(at, code, &expansion, || {
                let trees = [app.workspace(&one.base_tree)?, app.workspace(&one.head_tree)?];
                // [R147-1] The calls pair by the map of the tree intent file of the step.
                let map = match one.steps.first().and_then(|step| Some((step, step.agent.tree_intent.as_ref()?))) {
                    Some((step, file)) => {
                        let (_, _, pairs, _, origins) = app.tree_form(step, file)?;
                        Some((pairs, origins))
                    }
                    None => None,
                };
                Ok((trees, map))
            })
        })
    }
}
