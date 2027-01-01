//! The owners of the bodies with no text edit: the evidence, the build inputs, and the facts of
//! the bodies with no known cause.

use std::collections::BTreeMap;

use semilla_core::{Anchor, Fact};

use super::super::{CRATE_BODIES, NoEdit, body_fact, build_inputs, changed_callee, evidence, is_derived, record};
use super::{Assign, Pending};
use crate::{BodyComparison, BodyStatus};

impl<'m> Assign<'m> {
    /// The evidence for the bodies with no text edit. A named const or static can get its owner in
    /// this loop, so the loop runs until no new owner appears. Gives the bodies with no owner.
    pub(super) fn evidence_owners(&mut self, mut pending: Pending<'m>) -> Pending<'m> {
        let input = self.input;
        loop {
            let mut progress = false;
            let mut rest = Vec::new();
            for (body, name) in pending {
                // Batch 5n, A1: with no other evidence, a callee whose MIR signature changed in this
                // step is the cause.
                // Since design 44, a body with symbol data has the links: the named constants, the
                // `const fn` chain, a new callee, and a changed MIR signature are symbol links.
                let symbols = matches!(&body.elements, Some(diff) if !diff.no_symbols) && matches!(body.status, BodyStatus::Different { .. });
                let found = evidence(input, self.report, body, &name, &self.owner_map, &self.assoc, symbols).or_else(|| {
                    if symbols {
                        return None;
                    }
                    changed_callee(input, &name, &self.owner_map)
                });
                match found {
                    Some(owner) => {
                        record(self.report, owner, &name);
                        self.owner_map.insert(name, owner);
                        progress = true;
                    }
                    None => rest.push((body, name)),
                }
            }
            pending = rest;
            if !progress || pending.is_empty() {
                break;
            }
        }
        pending
    }

    /// A build input fact that can reach the crate of the body is the cause (brief 5f, B2). With
    /// more than one such fact, the body goes under each of them. Gives the bodies with no owner.
    pub(super) fn build_input_owners(&mut self, pending: Pending<'m>) -> Pending<'m> {
        let input = self.input;
        let inputs = build_inputs(input, self.report);
        let crates: std::collections::BTreeSet<&str> = input
            .before
            .crates
            .iter()
            .chain(&input.after.crates)
            .map(|krate| krate.name.as_str())
            .collect();
        let mut rest = Vec::new();
        for (body, name) in pending {
            // The crate of the body: the package of the first path segment (after the `<` of a
            // trait impl name). A body of a different target than the library has the package
            // of its target (design 56.1).
            let krate = Some(semilla_syntax::load::package_of(name.trim_start_matches('<'))).filter(|first| crates.contains(first));
            let causes: Vec<usize> = inputs
                .iter()
                .filter(|(_, reach)| reach.as_ref().is_none_or(|reach| krate.is_some_and(|krate| reach.contains(krate))))
                .map(|(index, _)| *index)
                .collect();
            if causes.is_empty() {
                rest.push((body, name));
                continue;
            }
            for cause in &causes {
                record(self.report, *cause, &name);
            }
            self.owner_map.insert(name, causes[0]);
        }
        rest
    }

    /// The bodies with no edit and with nodes go to the list of their crate. No known cause: a new
    /// fact. Two bodies of one item (a function and its closure) give one fact
    /// (batch 6b, part 1). Gives the list of each crate.
    pub(super) fn no_edit_bodies(&mut self, pending: Pending<'m>) -> NoEdit {
        let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
        let mut no_edit: NoEdit = BTreeMap::new();
        for (body, name) in pending {
            let nodes = match (&body.status, &body.elements) {
                (BodyStatus::Different { .. }, Some(diff)) => Some(self.map.own(diff)).filter(|nodes| !nodes.is_empty()),
                _ => None,
            };
            if let Some(nodes) = nodes {
                let krate = name.trim_start_matches('<').split("::").next().unwrap_or(&name).to_string();
                let list = no_edit.entry(krate).or_default();
                match list.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, known)) => known.extend(nodes),
                    None => list.push((name, nodes)),
                }
                continue;
            }
            let fact = self.unknown_fact(body, &name);
            if unknown.contains_key(&fact.description) {
                continue;
            }
            unknown.insert(fact.description.clone(), self.report.facts.len());
            self.report.facts.push(fact);
        }
        no_edit
    }

    /// The fact of a body with no known cause: an indirect change, a changed test harness, or code
    /// with no source item.
    fn unknown_fact(&self, body: &BodyComparison, name: &str) -> Fact {
        let input = self.input;
        let anchor = Anchor::item(name);
        // A known origin: a syntax item, or a derive of a type of the workspace.
        let known = input.after.items.contains_key(name)
            || input.before.items.contains_key(name)
            || self.assoc.contains_key(name)
            || is_derived(name, input.before)
            || is_derived(name, input.after);
        let side = match body.status {
            BodyStatus::BeforeOnly => "the body exists only before the step",
            BodyStatus::AfterOnly => "the body exists only after the step",
            _ => "the MIR changed, but the text did not",
        };
        let description = if crate::is_test_harness_main(name) {
            let krate = name.split("::").next().unwrap_or(name);
            format!("the test harness of `{krate}` changed: the test runner, or the form of the generated `main`")
        } else if known {
            format!("indirect change, cause not known: `{name}` ({side})")
        } else {
            format!("code that Semilla does not see: `{name}` ({side})")
        };
        Fact {
            positions: Vec::new(),
            id: format!("f{}", self.report.facts.len() + 1),
            at: Some(anchor),
            file: body.span.as_ref().map(|(file, _)| file.clone()),
            part: "indirect change".into(),
            description,
            affected: vec![name.to_string()],
        }
    }

    /// The bodies with no edit and with nodes: one fact for each body, at most `CRATE_BODIES`
    /// in a crate; else one fact for the crate (design 40.3).
    pub(super) fn crate_facts(&mut self, no_edit: NoEdit) {
        for (krate, bodies) in no_edit {
            if bodies.len() <= CRATE_BODIES {
                for (name, nodes) in &bodies {
                    body_fact(self.report, name, nodes);
                }
                continue;
            }
            let names: Vec<String> = bodies.iter().map(|(name, _)| name.clone()).collect();
            let shown: Vec<String> = names.iter().take(CRATE_BODIES).map(|name| format!("`{name}`")).collect();
            let anchor = Anchor::item(&krate);
            self.report.facts.push(Fact {
                id: format!("f{}", self.report.facts.len() + 1),
                at: Some(anchor.clone()),
                part: "indirect change".into(),
                description: format!(
                    "the compiled code of {} bodies of the crate `{krate}` changes with no edit of their text: {}, and {} more",
                    names.len(),
                    shown.join(", "),
                    names.len() - CRATE_BODIES
                ),
                affected: names,
                ..Default::default()
            });
        }
    }
}
