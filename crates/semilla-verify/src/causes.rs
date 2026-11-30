//! The cause of each compiled difference of a step (design 106.22, R106.22-1), and the part
//! "what it causes" of the block of each statement (R106.22-2).
//!
//! The pass reads only the data that the step has after the map: the compared bodies, the
//! graph changes of each body, the entries, and the dependence data (the bodies of each entry,
//! the symbol links, the expansions of the macro calls, the reverse call graph). It searches
//! for no new cause, and it changes no entry, no owner, and no line of the remaining diff.

use std::collections::BTreeSet;

use semilla_core::Fact;
use semilla_core::causes::{CauseClass, CompiledCauses, CompiledDifference};
use semilla_core::report::FlowReport;

use crate::flow::BodyChanges;

/// The name of the phase in the timing of a step.
pub(crate) const PHASE: &str = "the causes of the compiled differences (design 106.22)";

/// The data of the step that the classes read.
struct Causes<'a> {
    facts: &'a [Fact],
    flow: &'a FlowReport,
    bodies: &'a [BodyChanges],
    /// The entry of the changed macro definition of each body with no edit (R100.7-1), by the
    /// index of the body.
    by_macro: Vec<Vec<String>>,
    index: crate::checks::BodyIndex,
}

/// True when `name` is `body` or a nested body of it (`f::{closure#0}` is a part of `f`).
pub(crate) fn within(name: &str, body: &str) -> bool {
    name == body || name.strip_prefix(body).is_some_and(|rest| rest.starts_with("::{"))
}

/// One compiled body by its MIR name and by the source item that holds it (the form of the
/// lists of an entry: `shop::<Meters as From>::from`).
struct Key<'a> {
    name: &'a str,
    item: Option<String>,
}

impl Key<'_> {
    /// True if a list of bodies of an entry has the body.
    fn listed<'b>(&self, mut list: impl Iterator<Item = &'b String>) -> bool {
        list.any(|body| within(self.name, body) || self.item.as_deref().is_some_and(|item| within(item, body)))
    }
}

/// True for an entry with a place in the source: not the entry of the section "compiled code
/// that changes with no edit" (R92.4-1), and not a change of a build input.
fn placed(fact: &Fact) -> bool {
    fact.section() != Some(1) && !build_input(fact)
}

/// True for the entry of a manifest, a lock file, or a tool chain file.
fn build_input(fact: &Fact) -> bool {
    fact.file.as_deref().is_some_and(crate::files::is_manifest)
}

/// The items that hold the definition of a body: each path prefix of the body, or of the self
/// type of an impl body (`<shop::f::Local as shop::Value>::get` is defined in `shop::f`).
fn parents(name: &str) -> Vec<String> {
    let path = name
        .strip_prefix('<')
        .and_then(|rest| rest.split_once(" as ").map(|(head, _)| head))
        .unwrap_or(name);
    let segments: Vec<&str> = path.split("::").collect();
    (1..segments.len()).map(|count| segments[..count].join("::")).collect()
}

impl Causes<'_> {
    /// The record of the graph changes of a body.
    fn record(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|body| body.name == name || body.shown == name)
    }

    /// True if an edit of the step is in the body. A body with no graph record has an edit when
    /// an entry with a place lists it as its own body and not through a changed symbol.
    fn edit(&self, key: &Key) -> bool {
        match self.record(key.name) {
            Some(at) => self.bodies[at].edit,
            None => self
                .facts
                .iter()
                .filter(|fact| placed(fact) && !fact.positions.is_empty())
                .any(|fact| key.listed(fact.affected.iter()) && !key.listed(fact.through.values().flatten())),
        }
    }

    /// The entries that the dependence data names for a body with no edit, and the words of
    /// each dependence.
    fn indirect(&self, key: &Key) -> (Vec<String>, Vec<&'static str>) {
        let name = key.name;
        let mut causes: Vec<String> = Vec::new();
        let mut by: Vec<&'static str> = Vec::new();
        let mut add = |ids: Vec<String>, words: &'static str| {
            if ids.is_empty() {
                return;
            }
            // Two macro calls of one body can name one entry: each entry is in the list one time.
            let mut seen = BTreeSet::new();
            let new: Vec<String> = ids.into_iter().filter(|id| !causes.contains(id) && seen.insert(id.clone())).collect();
            causes.extend(new);
            if !by.contains(&words) {
                by.push(words);
            }
        };
        let real = || self.facts.iter().filter(|fact| placed(fact));
        add(
            real()
                .filter(|fact| key.listed(fact.through.values().flatten()))
                .map(|fact| fact.id.clone())
                .collect(),
            "the body names a changed symbol",
        );
        add(
            self.record(name).map_or_default(|at| self.by_macro[at].clone()),
            "the code of a changed macro definition",
        );
        add(
            self.flow
                .expansions
                .iter()
                .filter(|site| site.bodies.iter().any(|line| line.starts_with(&format!("{name} ("))))
                .flat_map(|site| site.owners.iter().cloned())
                .collect(),
            "the expansion of a macro call",
        );
        let parents = parents(name);
        add(
            self.flow
                .expansions
                .iter()
                .filter(|site| parents.iter().any(|parent| site.at.split('/').next() == Some(parent.as_str())))
                .flat_map(|site| site.owners.iter().cloned())
                .collect(),
            "a macro call of the item that defines it",
        );
        add(
            real()
                .filter(|fact| fact.affected.iter().any(|body| parents.contains(body)))
                .map(|fact| fact.id.clone())
                .collect(),
            "an edit of the item that defines it",
        );
        // The `main` that rustc generates for a test target lists each test of the target.
        let harness = crate::is_test_harness_main(name);
        add(
            real().filter(|fact| harness && fact.test).map(|fact| fact.id.clone()).collect(),
            "the test harness lists each test of the target",
        );
        let callees: BTreeSet<&str> = self
            .flow
            .reached
            .iter()
            .filter(|reached| reached.name == name)
            .filter_map(|reached| reached.chain.rsplit(" → ").next())
            .collect();
        add(
            real()
                .filter(|fact| fact.affected.iter().any(|body| callees.iter().any(|callee| within(callee, body))))
                .map(|fact| fact.id.clone())
                .collect(),
            "it calls a changed body",
        );
        add(
            real()
                .filter(|fact| key.listed(fact.affected.iter()))
                .map(|fact| fact.id.clone())
                .collect(),
            "an affected body of the entry",
        );
        (causes, by)
    }

    /// The class of one compared body that is not equal.
    fn difference(&self, body: &crate::BodyComparison) -> CompiledDifference {
        let key = Key {
            name: &body.name,
            item: self.index.item_of(body),
        };
        let place = body
            .span
            .as_ref()
            .map_or_else(|| "no place".to_string(), |(file, line)| format!("{file}:{line}"));
        let mut found = CompiledDifference {
            body: body.name.clone(),
            place,
            ..CompiledDifference::default()
        };
        if self.edit(&key) {
            found.causes = self
                .facts
                .iter()
                .filter(|fact| placed(fact) && key.listed(fact.affected.iter()))
                .map(|fact| fact.id.clone())
                .collect();
            found.indirect_parts = self
                .facts
                .iter()
                .filter(|fact| fact.section() == Some(1) && key.listed(fact.affected.iter()))
                .map(|fact| fact.id.clone())
                .collect();
            return found;
        }
        let (causes, by) = self.indirect(&key);
        if !causes.is_empty() {
            found.class = CauseClass::Indirect;
            found.causes = causes;
            found.by = by.join("; ");
            return found;
        }
        let builds: Vec<String> = self.facts.iter().filter(|fact| build_input(fact)).map(|fact| fact.id.clone()).collect();
        found.class = CauseClass::Build;
        if matches!(body.status, crate::BodyStatus::Different { cfg_changed: true }) {
            found.by = "the build configuration changes".into();
        } else if builds.is_empty() {
            found.class = CauseClass::Unknown;
        } else {
            found.by = "a manifest, a lock file, or a tool chain file changes".into();
            found.causes = builds;
        }
        found
    }
}

/// [R106.22-1] Gives each compiled difference of the step its class, and [R106.22-2] each
/// statement its part "what it causes". A step with no compiled code has no classes.
pub(crate) fn apply(input: &crate::StepInput, outcome: &mut crate::StepOutcome) {
    let Some(flow) = outcome.report.flow.as_ref() else { return };
    if outcome.bodies.is_empty() {
        return;
    }
    let facts = &outcome.report.facts;
    let mut map = crate::mirmap::MirMap::new(input.before, input.after, &outcome.edits);
    let fact_of = |edit: usize| outcome.fact_of.get(edit).copied().flatten().filter(|fact| *fact < facts.len());
    let by_macro: Vec<Vec<String>> = outcome
        .flow_changes
        .iter()
        .map(|body| {
            let ids: BTreeSet<String> = body
                .elements
                .iter()
                .flat_map(|element| element.anchor.macro_tokens.iter())
                .filter_map(|(side, place)| map.holder(*side, place).and_then(fact_of))
                .map(|fact| facts[fact].id.clone())
                .collect();
            ids.into_iter().collect()
        })
        .collect();
    let causes = Causes {
        facts,
        flow,
        bodies: &outcome.flow_changes,
        by_macro,
        index: crate::checks::BodyIndex::new(&outcome.bodies, input.after, input.before),
    };
    let differences: Vec<CompiledDifference> = outcome
        .bodies
        .iter()
        .filter(|body| !matches!(body.status, crate::BodyStatus::Equal { .. }))
        .map(|body| causes.difference(body))
        .collect();
    let compiled = CompiledCauses {
        differences,
        ..CompiledCauses::default()
    };
    let parts: Vec<String> = outcome
        .report
        .method_calls
        .iter()
        .map(|statement| statement_causes(facts, flow, &compiled, &statement.id))
        .collect();
    for (statement, part) in outcome.report.method_calls.iter_mut().zip(parts) {
        statement.causes = part;
    }
    outcome.report.compiled = Some(compiled);
}

/// [R106.22-2] The part "what it causes" of one statement: the hidden graph changes of its
/// entries, then the other graph changes, then the count of the indirect differences that name
/// one of its entries. A statement with no entry has no part.
fn statement_causes(facts: &[Fact], flow: &FlowReport, compiled: &CompiledCauses, id: &str) -> String {
    let entries: Vec<&str> = facts
        .iter()
        .filter(|fact| !id.is_empty() && fact.source.iter().any(|source| source == id))
        .map(|fact| fact.id.as_str())
        .collect();
    if entries.is_empty() {
        return String::new();
    }
    let graphs: Vec<&semilla_core::report::EntryGraph> = entries.iter().filter_map(|entry| flow.entries.get(*entry)).collect();
    let join = |pick: fn(&semilla_core::report::EntryGraph) -> &String| -> String {
        let all: Vec<&str> = graphs.iter().map(|graph| pick(graph).as_str()).filter(|text| !text.is_empty()).collect();
        all.join(", ")
    };
    let (hidden, shown) = (join(|graph| &graph.hidden), join(|graph| &graph.shown));
    let mut parts: Vec<String> = Vec::new();
    if !hidden.is_empty() {
        parts.push(format!("hidden effects: {hidden}"));
    }
    if !shown.is_empty() {
        parts.push(format!("control flow: {shown}"));
    }
    if parts.is_empty() {
        parts.push("no control-flow change".into());
    }
    parts.push(format!(
        "{} indirect difference(s) name it as a possible cause",
        compiled.naming(&entries)
    ));
    parts.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_that_defines_a_body_is_each_prefix_of_its_path_or_of_its_self_type() {
        assert_eq!(parents("<shop::f::Local as shop::Value>::get"), ["shop", "shop::f"]);
        assert_eq!(parents("shop::f::{closure#0}"), ["shop", "shop::f"]);
        // Negative: a body of the crate root has no parent item.
        assert_eq!(parents("main"), Vec::<String>::new());
        assert!(within("shop::f::{closure#0}", "shop::f"));
        assert!(!within("shop::fx", "shop::f"));
    }
}
