use super::{
    BTreeMap, BTreeSet, BodyOracle, CORE_LINKS, CORE_OWNERS, CORE_RUNS, StepFacts, StepInput, StepOutcome, checks, corecalls, corecompile,
    corefinish, coreunicode, expand, files, joint, owners,
};

pub(crate) fn verify_core<'a, B: BodyOracle>(input: &StepInput<'_, 'a>, oracle: &B, shared: &joint::OpaqueBases<'a, B::Store>) -> StepOutcome {
    let step = input.step;
    // The count of the core checks of a step (a test reads it).
    semilla_core::timing::count(CORE_RUNS, "runs", 1);
    let mut report = StepFacts {
        shown: semilla_core::StepReport {
            step: step.index,
            intent: step.intent.clone(),
            ..Default::default()
        },
        ..Default::default()
    };

    let corecompile::Compilation {
        renames,
        bodies,
        followers,
        unit_files,
        selections,
        full_list,
        build_failed,
        scope: _scope,
        facts_span: _facts_span,
    } = corecompile::CompileInputs {
        input,
        bodies: oracle,
        shared,
    }
    .compile(&mut report);
    let body_index = checks::BodyIndex::new(&bodies, input.after, input.before);

    let calls = corecalls::Calls {
        input,
        oracle,
        body_index: &body_index,
    };
    let call_facts = calls.call_facts(&mut report);
    calls.build_code(&mut report);
    // The owner of each changed body: the evidence gives a fact. Else a new fact with the
    // spotlight owns the body: "indirect change, cause not known".
    // The definitions of the two sides, for the symbol links.
    let defs = if body_index.available {
        oracle.defs(step).unwrap_or_default()
    } else {
        Default::default()
    };
    // The changed expansions of the compiled mode.
    let expansion_links = semilla_core::timing::phase(CORE_LINKS, || expand::links(step, [input.before, input.after], oracle, &renames.items));
    let owner_input = owners::Input {
        expansions: &expansion_links,
        defs: &defs,
        renames: &renames.items,
        step,
        bodies: &bodies,
        body_index: &body_index,
        before: input.before,
        after: input.after,
        callees: call_facts.as_ref(),
    };
    semilla_core::timing::phase(CORE_OWNERS, || owners::assign(&owner_input, &mut report));
    owners::source_files(&owner_input, &mut report);
    files::compiled_files(&mut report.facts, input.before, input.after, &unit_files);
    owner_input.build_inputs(&mut report);
    let carried = owner_input.carried(&mut report);
    owner_input.file_notes(&mut report, &carried);
    owner_input.config_notes(&mut report, &carried);
    coreunicode::UnicodeFacts::apply(&mut report);
    corefinish::Finish {
        input,
        oracle,
        renames: &renames,
        owner_input: &owner_input,
        full_list,
        build_failed,
        followers: &followers,
    }
    .apply(&mut report);
    StepOutcome::from_core(report, renames, bodies, selections)
}

impl StepOutcome {
    fn from_core(report: StepFacts, renames: semilla_syntax::Renames, bodies: Vec<super::BodyComparison>, selections: Vec<super::Selection>) -> Self {
        Self {
            macros: None,
            report,
            renames,
            bodies,
            selections,
            verdicts: BTreeMap::new(),
            explained: BTreeSet::new(),
            not_mapped: BTreeSet::new(),
            transforms: crate::transforms::Plan::default(),
            flow_changes: Vec::new(),
        }
    }
}
