//! [R120.4-1] The scope of each sentence of the agent (a `change` fact): an entry that a
//! statement states has only the sites in the scope of that statement.

use std::collections::BTreeMap;

use semilla_core::Fact;

use super::{Check, Target, parse_change};
use crate::StepInput;

/// The scope of each `change` statement of the step, in the order of the statements.
pub(crate) struct Scopes {
    statements: Vec<Vec<Target>>,
}

impl Scopes {
    /// Resolves the items of each `change` statement in the two trees. A statement whose form
    /// or path does not resolve has no scope here: the check of the agent reports it.
    pub(crate) fn of(input: &StepInput, renames: &semilla_syntax::Renames) -> Self {
        let causes = BTreeMap::new();
        let check = Check {
            before: input.before,
            after: input.after,
            edits: &[],
            facts: &[],
            renames,
            units: Vec::new(),
            old_paths: std::cell::OnceCell::default(),
            new_paths: std::cell::OnceCell::default(),
            stated_causes: &causes,
        };
        let statements = input
            .step
            .agent
            .change
            .iter()
            .filter_map(|text| parse_change(text).ok())
            .map(|(items, _)| items.iter().filter_map(|item| check.resolve(item).ok()).collect())
            .collect();
        Scopes { statements }
    }

    /// The first statement whose scope holds the item or the file of the fact, as the check of
    /// the agent gives a unit to the first statement that covers it.
    pub(crate) fn statement(&self, fact: &Fact) -> Option<usize> {
        self.statements.iter().position(|targets| {
            targets.iter().any(|target| {
                fact.at.as_ref().is_some_and(|at| target.scope.contains(&at.item)) || (target.file.is_some() && target.file == fact.file)
            })
        })
    }
}
