//! The extracted and the inlined variables of a body pair.

use std::collections::{BTreeMap, BTreeSet};

use super::{Mapper, Variable, shallow_uses, simple_let};

impl<F: Fn(&str) -> String> Mapper<'_, '_, F> {
    /// The candidates of an extract and an inline: a `let v = E;` with no partner, whose
    /// name the other side does not have.
    pub(super) fn candidates(&self, old_words: &BTreeSet<String>, new_words: &BTreeSet<&str>, renames: &BTreeMap<String, String>) -> Vec<Variable> {
        let mut candidates: Vec<Variable> = Vec::new();
        for (n, stmt) in self.new.iter().enumerate() {
            if let Some((var, init)) = simple_let(stmt.node).filter(|_| self.pair_new[n].is_none())
                && !old_words.contains(&var)
            {
                candidates.push(Variable {
                    var,
                    expr: init.text.clone(),
                    stmt: n,
                    inline: false,
                });
            }
        }
        for (o, stmt) in self.old.iter().enumerate() {
            if let Some((var, init)) = simple_let(stmt.node).filter(|_| self.pair_old[o].is_none())
                && !new_words.contains(var.as_str())
                && !renames.contains_key(&var)
            {
                candidates.push(Variable {
                    var,
                    expr: (self.old_text)(&init.text),
                    stmt: o,
                    inline: true,
                });
            }
        }
        candidates
    }

    /// The candidates with no partner and with a use in a mapped pair: the extracted and the
    /// inlined variables. `n_old` is the count of the old statements.
    pub(super) fn used_variables(&self, candidates: Vec<Variable>, n_old: usize) -> Vec<Variable> {
        let mut variables = Vec::new();
        for variable in candidates.into_iter().filter(|v| {
            if v.inline {
                self.pair_old[v.stmt].is_none()
            } else {
                self.pair_new[v.stmt].is_none()
            }
        }) {
            let count: usize = (0..n_old)
                .filter_map(|o| self.pair_old[o].map(|n| (o, n)))
                // Only the parts of the statement itself: the statements inside have their own pairs.
                .map(|(o, n)| shallow_uses(self.old[o].node, self.new[n].node, self.old_text, &variable))
                .sum();
            if count > 0 {
                variables.push(variable);
            }
        }
        variables
    }
}
