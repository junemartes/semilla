use super::{
    BTreeMap, BTreeSet, BodyComparison, BodyOracle, BodyStatus, MOST_SELECTIONS, Selection, StepFacts, StepInput, cfgcond, checks, followers, joint,
    srcconfig,
};

pub(super) struct Compilation {
    pub(super) renames: semilla_syntax::Renames,
    pub(super) bodies: Vec<BodyComparison>,
    pub(super) followers: followers::Followers,
    pub(super) unit_files: [Vec<(String, BTreeSet<String>)>; 2],
    pub(super) selections: Vec<Selection>,
    pub(super) full_list: bool,
    pub(super) build_failed: bool,
    pub(super) scope: Option<cfgcond::Scope>,
    pub(super) facts_span: Option<semilla_core::tasks::Span>,
}

pub(super) struct CompileInputs<'s, 'w, B: BodyOracle> {
    pub(super) input: &'s StepInput<'s, 'w>,
    pub(super) bodies: &'s B,
    pub(super) shared: &'s joint::OpaqueBases<'w, B::Store>,
}

impl<B: BodyOracle> CompileInputs<'_, '_, B> {
    pub(super) fn compile(&self, report: &mut StepFacts) -> Compilation {
        let Self { input, bodies, shared } = *self;
        let step = input.step;
        let oracle = bodies;
        // 1. The rename map of the step: the pairs of its tree intent file fill it below.
        let mut renames = semilla_syntax::Renames::default();
        // Each part of the main chain is a task on the time line.
        let compare_span = semilla_core::tasks::span("the compare of the bodies of the step");

        // 2. The MIR bodies.
        let added: Vec<String> = step.claims.iter().flat_map(checks::declared_new_items).collect();
        // The MIR names the members of a type by their paths (`k::Pair.a`, `k::Kind::Small`), so the
        // rename map of the items also maps the renamed fields and variants.
        // The inputs of a proof that the build configuration selects.
        // The conditions that the checked configurations cover. The rule of
        // the build configuration does not apply to them: the proof in each configuration is the
        // check. An error here comes again from the compare.
        //
        // A proof can need a feature state that no checked unit has. Then the
        // verifier asks the oracle for a configuration with this state, and it does each check
        // again. Soundness: an added configuration is a checked configuration as each other one.
        // Each proof must hold in it, and the joint check reads the true values of its units
        // from the compiler. The selection is only the way to get the units: a selection that
        // gives a different state adds a check, and the gap stays. The list starts empty in each
        // check, so the result is a function of the two trees and the claims only.
        let mut selections: Vec<Selection> = Vec::new();
        let can_add = bodies.set_selections(step, &[]).unwrap_or(false);
        // The list of the step: a list that is not the full list adds no
        // configuration.
        let full_list = bodies.full_list(step);
        let mut scope: Option<cfgcond::Scope> = None;
        // The compare result of each body with no rule of the build configuration: the
        // MIR level N0 after the rename and move map (N1), in the checked configurations.
        let raw: std::cell::RefCell<Vec<(String, BodyStatus)>> = std::cell::RefCell::new(Vec::new());
        // The name of a compiled body has no twin number.
        // A twin in a file that no checked unit reads gives no compiled body.
        // The opaque inputs of the runs of this check: those of the step, if they are
        // for the two trees of this input.
        let own;
        let bases = if shared.fits(input.before, input.after) {
            shared
        } else {
            own = joint::OpaqueBases::new(input.before, input.after).with_store(bodies.phase_store(input.step));
            &own
        };
        // The units of each side with the files that they read (the compiler).
        let unit_files: [Vec<(String, BTreeSet<String>)>; 2] = {
            let truths = bodies.truths(step).unwrap_or_default();
            let units = |side: usize| -> Vec<(String, BTreeSet<String>)> {
                truths
                    .get(side)
                    .into_iter()
                    .flatten()
                    .filter(|config| config.known)
                    .flat_map(|config| config.units.iter().map(|unit| (unit.target.clone(), unit.files.clone())))
                    .collect()
            };
            [units(0), units(1)]
        };
        let read_files: Vec<BTreeSet<String>> = bodies
            .truths(step)
            .unwrap_or_default()
            .iter()
            .map(|side| {
                side.iter()
                    .filter(|config| config.known)
                    .flat_map(|config| config.units.iter().flat_map(|unit| unit.files.iter().cloned()))
                    .collect()
            })
            .collect();
        let read = |side: usize| read_files.get(side).filter(|files| !files.is_empty());
        // The rename map of a tree step comes from the pairs of its file: each reader of the
        // map (the compare, the graphs, the equal-MIR checks) pairs the bodies by them.
        let tree_renames = step.agent.tree_intent.as_ref().and_then(|_| bodies.tree_renames(step));
        report.tree_pairs = step.agent.tree_intent.as_ref().and_then(|_| bodies.tree_pairs(step));
        if let Some(map) = &tree_renames {
            let kept = map.iter().filter(|(_, to)| !to.ends_with(semilla_core::treebodies::REMOVED));
            renames.items.extend(kept.map(|(from, to)| (from.clone(), to.clone())));
        }
        let renames = renames;
        let body_renames = tree_renames.unwrap_or_else(|| checks::body_renames_read(&renames.items, input.before, input.after, [read(0), read(1)]));
        let settled = Comparison {
            input,
            bodies,
            bases,
            renames: &renames,
            body_renames: &body_renames,
            added: &added,
            full_list,
            can_add,
            raw: &raw,
        }
        .settle(&mut scope, &mut selections);
        {
            let _compare_span = compare_span;
        }
        let facts_span = semilla_core::tasks::span("the facts of the core check");
        let mut build_failed = false;
        let mut bodies = match settled {
            Ok(bodies) => bodies,
            Err(error) => {
                report.shown.errors.push(format!("the body check failed: {error:#}"));
                build_failed = true;
                Vec::new()
            }
        };
        Self::restore(&raw, &mut bodies);
        // A made body that follows its item is no compared body of its own.
        // A made body of an item whose attributes a statement changes is a body of its own.
        let tree_map = oracle.tree_map(step);
        let attributes = followers::Attributes {
            trees: [input.before, input.after],
            map: tree_map.as_ref(),
        };
        let (bodies, followers) = followers::Followers::split(bodies, &attributes);
        Compilation {
            renames,
            bodies,
            followers,
            unit_files,
            selections,
            full_list,
            build_failed,
            scope,
            facts_span,
        }
    }

    fn restore(raw: &std::cell::RefCell<Vec<(String, BodyStatus)>>, bodies: &mut [BodyComparison]) {
        // The rules of the build configuration change no compare result. Each body gets
        // its raw status again. The data of the rules (`config`, `stopped`) stays for the notes.
        // An equal result above N1 is not a result of this compare.
        let raw = raw.borrow();
        let same = raw.len() == bodies.len() && raw.iter().zip(bodies.iter()).all(|((name, _), body)| *name == body.name);
        bodies.iter_mut().enumerate().for_each(|(index, body)| {
            let status = if same {
                Some(&raw[index].1)
            } else {
                raw.iter().find(|(name, _)| *name == body.name).map(|(_, status)| status)
            };
            if let Some(status) = status {
                body.status = status.clone();
            }
            if matches!(&body.status, BodyStatus::Equal { level, .. } if level != "n0" && level != "n1") {
                body.status = BodyStatus::Different { cfg_changed: false };
            }
        });
    }
}

struct Comparison<'s, 'w, B: BodyOracle> {
    input: &'s StepInput<'s, 'w>,
    bodies: &'s B,
    bases: &'s joint::OpaqueBases<'w, B::Store>,
    renames: &'s semilla_syntax::Renames,
    body_renames: &'s BTreeMap<String, String>,
    added: &'s [String],
    full_list: bool,
    can_add: bool,
    raw: &'s std::cell::RefCell<Vec<(String, BodyStatus)>>,
}

impl<B: BodyOracle> Comparison<'_, '_, B> {
    fn settle(&self, scope: &mut Option<cfgcond::Scope>, selections: &mut Vec<Selection>) -> anyhow::Result<Vec<BodyComparison>> {
        loop {
            if let Some(bodies) = self.next(scope, selections)? {
                return Ok(bodies);
            }
        }
    }

    fn next(&self, scope: &mut Option<cfgcond::Scope>, selections: &mut Vec<Selection>) -> anyhow::Result<Option<Vec<BodyComparison>>> {
        let Self {
            input,
            bodies,
            bases,
            renames,
            body_renames,
            added,
            full_list,
            can_add,
            raw,
        } = *self;
        let step = input.step;
        let truths = bodies.truths(step).unwrap_or_default();
        let cover = cfgcond::Cover::cached(&[(input.before, &truths[0]), (input.after, &truths[1])]);
        let atoms = cover.atoms();
        match &scope {
            Some(_) => cfgcond::Scope::set(cover),
            None => *scope = Some(cfgcond::enter(cover)),
        }
        // One run of the body check with a part of the rule on again (`cfgcond::Mode`).
        let run = |mode: &cfgcond::Mode| -> anyhow::Result<(Vec<BodyComparison>, joint::Bodies)> {
            cfgcond::with_mode(mode, || {
                let opaque = joint::Recorder::new(bases);
                let mut bodies = bodies.compare_with(step, body_renames, added, &opaque)?;
                if matches!(mode, cfgcond::Mode::Plain) {
                    *raw.borrow_mut() = bodies.iter().map(|body| (body.name.clone(), body.status.clone())).collect();
                }
                bodies.iter_mut().for_each(Self::covered_config);
                // The code that a `cfg` attribute selects is not in the MIR.
                srcconfig::apply(&mut bodies, input.before, input.after, &renames.items);
                // With no body, the opaque inputs have no use.
                if !bodies.is_empty() {
                    opaque.opaque().apply(&mut bodies, &renames.items);
                }
                Ok((bodies, opaque.bodies()))
            })
        };
        // The rule goes off for a proof only if the checked units have each valuation of the
        // atoms of the proof.
        let settled = run(&cfgcond::Mode::Plain).and_then(|(plain, seen)| {
            let joint = joint::Joint {
                sides: [input.before, input.after],
                truths: &truths,
                bodies: &seen,
                renames: &renames.items,
                options: !full_list,
            };
            let property = step
                .claims
                .iter()
                .any(|claim| semilla_core::ops::op(&claim.op).is_some_and(|info| info.kind == semilla_core::OpKind::Property));
            // The joint check stays for each step: an equal compare that uses
            // two or more conditions gets the configurations of the joint states.
            // The added configurations are checked configurations. A state that Semilla
            // cannot add gives a note under the fact.
            let kept = raw.borrow().clone();
            let result = joint.settle(plain, &atoms, property, selections, &|mode| run(mode).map(|(bodies, _)| bodies));
            *raw.borrow_mut() = kept;
            result
        });
        let (bodies_now, wanted) = settled?;
        // The new selections, in the order of the bodies and of their states, to the limit.
        let mut next = selections.clone();
        next.extend(wanted.into_iter().take(MOST_SELECTIONS.saturating_sub(selections.len())));
        if !can_add || next.len() == selections.len() {
            return Ok(Some(bodies_now));
        }
        match bodies.set_selections(step, &next) {
            Ok(true) => {
                *selections = next;
                Ok(None)
            }
            Ok(false) => Ok(Some(bodies_now)),
            Err(error) => Err(error),
        }
    }
    fn covered_config(body: &mut BodyComparison) {
        // A call `cfg!(P)` with a covered condition: its value is opaque in each proof, and
        // each checked configuration has a proof.
        // A `cfg!` call has the value of the unit that expands it: the file of the body.
        let _at = body.span.as_ref().map(|(file, _)| cfgcond::at(file));
        body.config.retain(|text| !cfgcond::covered_call(text));
    }
}
