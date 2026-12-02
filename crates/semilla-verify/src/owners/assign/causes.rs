//! The owners of the bodies with no text edit: the evidence, the build inputs, and the facts of
//! the bodies with no known cause.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use semilla_core::{Anchor, Category, Fact};

use super::super::{CRATE_BODIES, NoEdit, Owner, body_fact, build_inputs, changed_callee, evidence, is_derived, node_states, note_signature, record};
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
                // step is the cause. The fact of the callee says so.
                // Since design 44, a body with symbol data has the links: the named constants, the
                // `const fn` chain, a new callee, and a changed MIR signature are symbol links.
                let symbols = matches!(&body.elements, Some(diff) if !diff.no_symbols) && matches!(body.status, BodyStatus::Different { .. });
                let found = evidence(input, self.report, body, &name, &self.owner_map, &self.assoc, symbols).or_else(|| {
                    if symbols {
                        return None;
                    }
                    let (owner, callee) = changed_callee(input, &name, &self.owner_map)?;
                    note_signature(self.report, owner, &callee);
                    Some(owner)
                });
                match found {
                    Some(owner) => {
                        // A manifest key that owns a changed body is a build input (brief 5h, B3):
                        // it has the same spotlight as each other build input, and it needs a reason
                        // (`package.description` that `env!` reads, as `package.version`).
                        if let Owner::Fact(index) = owner
                            && self
                                .report
                                .facts
                                .get(index)
                                .is_some_and(|fact| fact.file.as_deref().is_some_and(crate::files::is_manifest))
                        {
                            let entry = self.cause_count.entry(index).or_default();
                            entry.0 += 1;
                            entry.2.insert(index);
                        }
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
                record(self.report, Owner::Fact(*cause), &name);
                let entry = self.cause_count.entry(*cause).or_default();
                entry.0 += 1;
                entry.1 += usize::from(causes.len() > 1);
                entry.2.extend(causes.iter().copied());
            }
            self.owner_map.insert(name, Owner::Fact(causes[0]));
        }
        rest
    }

    /// The spotlight, the reason, and the cause text of each build input fact that owns bodies.
    pub(super) fn cause_notes(&mut self) {
        let report = &mut *self.report;
        for (index, (count, shared, group)) in std::mem::take(&mut self.cause_count) {
            let mut why = if count == 1 {
                "a build input: the MIR of 1 body changed with no edit of its text, and this change can reach its crate".to_string()
            } else {
                format!("a build input: the MIR of {count} bodies changed with no edit of their text, and this change can reach their crates")
            };
            let mut causes: Vec<String> = Vec::new();
            if group.len() > 1 {
                let list: Vec<String> = group
                    .iter()
                    .filter_map(|other| report.facts.get(*other))
                    .map(|fact| format!("`{}`", fact.description))
                    .collect();
                // D10 of batch 5k: the facts of one group can have different counts. A body with
                // one possible cause (a body that reads this key with `env!`, a body of a crate
                // that only this change can reach) is not in the count of the other facts.
                // Design 37.14: the text shows at most `CAUSE_LIMIT` causes and a cut mark with the
                // count of the others. The fact keeps the full list in `causes`.
                let limit = semilla_core::report::CAUSE_LIMIT;
                // R76.1-1: the full text of the step has the line `each cause` of the fact.
                let short = if list.len() > limit {
                    format!(
                        "{}, and {} more (`{}` shows each cause)",
                        list[..limit].join(", "),
                        list.len() - limit,
                        semilla_core::budget::step_text_command(report.step)
                    )
                } else {
                    list.join(", ")
                };
                if shared == count {
                    let _ = write!(why, ". The bodies have one of these causes: {short}");
                } else {
                    let _ = write!(
                        why,
                        ". {shared} of the bodies have one of these causes: {short}. This change is the only cause of the other {}",
                        count - shared
                    );
                }
                if list.len() > limit {
                    causes = list;
                }
            }
            let Some(fact) = report.facts.get_mut(index) else { continue };
            fact.causes = causes;
            fact.spotlight_why = Some(match fact.spotlight_why.take() {
                Some(known) => format!("{known}; {why}"),
                None => why,
            });
            // The cause needs a reason, also when its key is on the allow list (`package.version`).
            if !fact.spotlight {
                fact.spotlight = true;
                fact.reason = self.input.step.reasons.get(&fact.part).cloned();
            }
        }
    }

    /// True if a changed expansion is at the body: a call in the item, in an item around it, or
    /// a call that makes it.
    fn expanded_at(&self, name: &str) -> bool {
        let input = self.input;
        let inside = |link: &crate::expand::Link| {
            [input.before, input.after].iter().enumerate().any(|(side, ws)| {
                ws.items.get(name.split("::{").next().unwrap_or(name)).is_some_and(|item| {
                    link.ranges
                        .iter()
                        .any(|(at, file, start, end)| *at == side && *file == item.file && *start <= item.line_start && item.line_end <= *end)
                })
            })
        };
        input
            .expansions
            .iter()
            .any(|link| inside(link) || link.items.iter().any(|item| name == item || name.starts_with(&format!("{item}::"))))
    }

    /// Design 40.3: the elements with no owner in a body with an edit. The edits keep the doubt
    /// rule, so the fact has no spotlight: it names the places of the change.
    /// R73.2-1: the owner of such an element is the set of the changed inputs of the body that
    /// reach it. With no changed input outside the text of the body (no symbol link of the body to
    /// a changed definition, no changed expansion at the body, and no build input), the only
    /// changed input is the text of the body: the fact names the places of its edits. Else the
    /// fact keeps its text: the cause is not known.
    pub(super) fn unowned_notes(&mut self, outside: bool) {
        let input = self.input;
        for (name, (nodes, edits)) in &self.unowned_of {
            body_fact(input, self.report, name, nodes, false);
            let linked = self
                .through_of
                .values()
                .any(|symbols| symbols.values().any(|bodies| bodies.contains(name)));
            let expanded = self.expanded_at(name);
            if outside || linked || expanded {
                continue;
            }
            let mut places: Vec<String> = Vec::new();
            for edit in edits.iter().map(|index| &input.edits[*index]) {
                let Some(file) = edit.file.as_deref() else { continue };
                let place = format!("{file}:{}{}", if edit.after.is_none() { "-" } else { "" }, edit.line);
                if !places.contains(&place) {
                    places.push(place);
                }
            }
            if places.is_empty() {
                continue;
            }
            let text = format!(
                "the cause: the edit{} of this body at {} (the step changes no other input of the body)",
                if places.len() == 1 { "" } else { "s" },
                places.join(", ")
            );
            if let Some(fact) = self.report.facts.last_mut() {
                fact.note = Some(match fact.note.take() {
                    Some(note) => format!("{note}; {text}"),
                    None => text,
                });
            }
        }
    }

    /// The bodies with no edit and with nodes go to the list of their crate. No known cause: a new
    /// fact with the spotlight. Two bodies of one item (a function and its closure) give one fact
    /// (batch 6b, part 1). Gives the list of each crate.
    pub(super) fn no_edit_bodies(&mut self, pending: Pending<'m>) -> NoEdit {
        let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
        let mut no_edit: NoEdit = BTreeMap::new();
        for (body, name) in pending {
            let nodes = match (&body.status, &body.elements) {
                (BodyStatus::Different { .. }, Some(diff)) => Some(self.map.own(diff).unowned).filter(|nodes| !nodes.is_empty()),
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
        let place = anchor.to_string();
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
        let (description, why) = if crate::is_test_harness_main(name) {
            let krate = name.split("::").next().unwrap_or(name);
            (
                format!("the test harness of `{krate}` changed: the test runner, or the form of the generated `main`"),
                "the function that runs the tests changed, and Semilla does not know the cause: give the cause as the reason".to_string(),
            )
        } else if known {
            (
                format!("indirect change, cause not known: `{name}` ({side})"),
                "an indirect change that Semilla cannot explain: give the cause as the reason".to_string(),
            )
        } else {
            (
                format!("code that Semilla does not see: `{name}` ({side})"),
                "a MIR body with no source item (generated code): give the cause as the reason".to_string(),
            )
        };
        Fact {
            expanded: Vec::new(),
            kind: None,
            state: None,
            template: None,
            cases: Vec::new(),
            source: Vec::new(),
            check: String::new(),
            check_head: 0,
            nodes: Vec::new(),
            syntax_only: false,
            not_stated: false,
            order: None,
            comments: Vec::new(),
            positions: Vec::new(),
            build_code: None,
            build_code_change: false,
            causes: Vec::new(),
            reason_covers: 0,
            branches: None,
            through: BTreeMap::default(),
            test: false,
            unsafe_code: false,
            other_edits: 0,
            reason_key: None,
            reason_item: None,
            id: format!("f{}", self.report.facts.len() + 1),
            at: Some(anchor),
            file: body.span.as_ref().map(|(file, _)| file.clone()),
            part: "indirect change".into(),
            description,
            status: "derived".into(),
            category: Category::Indirect,
            compare: crate::Compare::default(),
            pair_bodies: None,
            affected: vec![name.to_string()],
            spotlight: true,
            rust_code: false,
            file_cause: false,
            spotlight_why: Some(why),
            reason: input.step.reasons.get(&place).cloned(),
            sites: Vec::new(),
            content: None,
            equal_sites: Vec::new(),
            note: None,
        }
    }

    /// The bodies with no edit and with nodes: one fact for each body, at most `CRATE_BODIES`
    /// in a crate; else one fact for the crate (design 40.3).
    /// [R77.3-5] A body with no edit whose only changed inputs are changed definitions that it
    /// names (the symbol links of design 44: a changed field type, a changed type definition), with
    /// no changed expansion at the body and no build input: the change of each element with no
    /// owner comes from those definitions (the dependence rule of R73.2-1), so the facts of the
    /// definitions are the cause, and the fact has no spotlight.
    pub(super) fn crate_facts(&mut self, no_edit: NoEdit, outside: bool) {
        let input = self.input;
        for (krate, bodies) in no_edit {
            if bodies.len() <= CRATE_BODIES {
                for (name, nodes) in &bodies {
                    let causes: Vec<String> = self
                        .through_of
                        .iter()
                        .filter(|(_, symbols)| symbols.values().any(|linked| linked.contains(name)))
                        .filter_map(|(fact, _)| self.report.facts.get(*fact).map(|fact| fact.id.clone()))
                        .collect();
                    if !causes.is_empty() && !outside && !self.expanded_at(name) {
                        body_fact(input, self.report, name, nodes, false);
                        let text = format!(
                            "the cause: a changed definition that the body uses ({}); the step changes no other input of the body",
                            causes.join(", ")
                        );
                        if let Some(fact) = self.report.facts.last_mut() {
                            fact.note = Some(match fact.note.take() {
                                Some(note) => format!("{note}; {text}"),
                                None => text,
                            });
                        }
                        continue;
                    }
                    body_fact(input, self.report, name, nodes, true);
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
                status: "derived".into(),
                category: Category::Indirect,
                affected: names,
                spotlight: true,
                spotlight_why: Some("an indirect change that Semilla cannot explain: give the cause as the reason".to_string()),
                reason: input.step.reasons.get(&anchor.to_string()).cloned(),
                ..Default::default()
            });
        }
    }

    /// The symbols of the links and the branch mark of each fact, the node states, and the counts
    /// of the map.
    pub(super) fn finish(self) {
        let Assign {
            input,
            report,
            mut map,
            through_of,
            branch_of,
            ..
        } = self;
        // The symbols of the links (design 44): "through: `T` (2 bodies)".
        for (fact, symbols) in through_of {
            if let Some(fact) = report.facts.get_mut(fact) {
                for (symbol, bodies) in symbols {
                    let list = fact.through.entry(symbol).or_default();
                    list.extend(bodies.into_iter().filter(|body| fact.affected.contains(body)));
                    list.sort();
                    list.dedup();
                }
                fact.through.retain(|_, bodies| !bodies.is_empty());
            }
        }
        // The branch mark (design 40.4) of each fact whose elements change the branches.
        for (fact, elements) in branch_of {
            if let Some(fact) = report.facts.get_mut(fact) {
                fact.branches = crate::mirmap::branch_mark(&elements);
            }
        }
        node_states(input, report);
        // Each edit counts one time: an edit with the doubt rule in one body is a doubt.
        map.counts.owners = map.owning.len();
        map.counts.doubt = map.idle_doubt.difference(&map.owning).count();
        map.counts.equal = map
            .idle_equal
            .iter()
            .filter(|edit| !map.owning.contains(edit) && !map.idle_doubt.contains(edit))
            .count();
        map.counts.errors = map.errors;
        map.counts.examples = std::mem::take(&mut map.examples);
        map.counts.mapper_skipped.clone_from(&input.maps.over_limit);
        (map.counts.round3, map.counts.composites, map.counts.gap_pairs) = (input.maps.round3, input.maps.composites, input.maps.gap_pairs);
        report.mir_map = map.counts;
    }
}
