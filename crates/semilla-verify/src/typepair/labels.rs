//! [R110.1-6] The label of pass B for a use that follows a pair of types and that the syntax
//! cannot relate (design 110): a field access such as `s.1` → `s.end` needs the type of `s`, so
//! its node is no node of the statement. When the compiled conversion relates the node, pass B
//! gives its entry the label "follows the pair of types of ID (by the compiled code)", with the
//! judgment of the conversion for the body of the node. The label changes no entry, no owner,
//! no count, and no result: the entry stays an entry of Semilla, and it is never a guarantee.

use std::collections::BTreeSet;

use super::{Checked, RULE_LABEL};
use crate::StepOutcome;

impl Checked {
    /// The name of the statement in a label: the source of the entry of the pair (`a1`), else
    /// the id of the entry (a pair that Semilla derives).
    fn label_source(&self, outcome: &StepOutcome) -> Option<String> {
        let fact = outcome.fact_of.get(*self.edits.first()?).copied().flatten()?;
        let fact = outcome.report.facts.get(fact)?;
        Some(fact.source.first().cloned().unwrap_or_else(|| fact.id.clone()))
    }

    /// The judgment of the conversion for the compiled bodies of a node: "equal code under the
    /// map" when the compiled code of each body is equal under the map, else "not decided". A
    /// node with no MIR element is a part of a signature that follows the map (R103.3-3).
    fn use_judgment(&self, outcome: &StepOutcome, edit: usize) -> String {
        let bodies: Vec<&String> = outcome.report.node_mir.get(&edit).map_or_default(|mir| mir.bodies.iter().collect());
        let names = bodies.iter().map(|body| format!("`{body}`")).collect::<Vec<_>>().join(", ");
        if bodies.is_empty() {
            // [R103.3-3] A node with no MIR element follows by its compiled signature.
            let item = outcome
                .edits
                .get(edit)
                .and_then(|edit| edit.after.as_ref().or(edit.before.as_ref()))
                .map_or_default(|anchor| anchor.item.clone());
            format!("the compiled signature of `{item}` is equal under the map (R103.3-3)")
        } else if bodies.iter().all(|body| self.equal.contains(body)) {
            format!("equal code under the map in {names}")
        } else {
            format!("not decided: the compiled code of {names} is not equal under the map")
        }
    }
}

/// [R110.1-6] The labels of pass B: each entry of Semilla with a node that the compiled conversion
/// of a pair of types relates, and that is no entry of the pair, gets one label for each pair.
pub(crate) fn apply(outcome: &mut StepOutcome) {
    let pairs: Vec<Checked> = outcome
        .transforms
        .types
        .iter()
        .filter(|pair| pair.error.is_none() && pair.untranslated.is_none() && !pair.related.is_empty())
        .cloned()
        .collect();
    for pair in pairs {
        let Some(source) = pair.label_source(outcome) else { continue };
        let own: BTreeSet<usize> = pair
            .edits
            .iter()
            .filter_map(|edit| outcome.fact_of.get(*edit).copied().flatten())
            .collect();
        let mut labeled: BTreeSet<usize> = BTreeSet::new();
        for edit in &pair.related {
            let Some(fact) = outcome.fact_of.get(*edit).copied().flatten() else {
                continue;
            };
            if own.contains(&fact) || !labeled.insert(fact) {
                continue;
            }
            let label = format!(
                "follows the pair of types of {source} (by the compiled code, {RULE_LABEL}): {}",
                pair.use_judgment(outcome, *edit)
            );
            if let Some(entry) = outcome.report.facts.get_mut(fact).filter(|entry| entry.source.is_empty()) {
                entry.check = format!("{}; {label}", entry.check);
            }
        }
    }
}
