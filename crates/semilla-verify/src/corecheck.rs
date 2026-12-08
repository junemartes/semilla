use super::{
    BTreeMap, BTreeSet, BodyOracle, CORE_LINKS, CORE_OWNERS, CORE_RUNS, ExprOracle, StepInput, StepOutcome, StepReport, checks, coreclaims,
    corecompile, corefinish, coreunicode, expand, files, hints, is_identity, joint, owners, panic_sites,
};

pub(crate) fn verify_core<'a, B: BodyOracle, E: ExprOracle>(
    input: &StepInput<'_, 'a>,
    oracle: &B,
    exprs: &E,
    derive_edits: bool,
    derived_identity: bool,
    shared: &joint::OpaqueBases<'a, B::Store>,
) -> StepOutcome {
    let step = input.step;
    // the count of the core checks of a step (a test reads it).
    semilla_core::timing::count(CORE_RUNS, "runs", 1);
    let mut report = StepReport {
        step: step.index,
        intent: step.intent.clone(),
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

    let claim_input = coreclaims::ClaimInputs {
        input,
        oracle,
        exprs,
        bodies: &bodies,
        body_index: &body_index,
        renames: &renames,
    };
    let coreclaims::Claims {
        facts,
        identity_derived,
        identity_reason,
        identity_status,
    } = claim_input.check(&mut report, derived_identity);
    let call_facts = claim_input.call_facts(facts.as_ref(), &mut report);
    claim_input.build_code(&mut report);
    // 5. The owner of each changed body. An edit of the item gives the
    // owner of that edit. Else the evidence gives a fact or a claim. Else a new fact with the
    // spotlight owns the body: "indirect change, cause not known".
    let identity_verified = identity_status.as_ref().is_some_and(|(status, _)| status.is_verified());
    let identity_owned: BTreeSet<String> = if identity_verified { identity_derived.clone() } else { BTreeSet::new() };
    let rename_targets: BTreeSet<String> = renames.items.values().cloned().collect();
    let identity_claim = step.claims.iter().position(is_identity);
    let identity_pairs = claim_input.identity_pairs(identity_claim);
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
        identity_owned: &identity_owned,
        identity_derived: &identity_derived,
        rename_targets: &rename_targets,
        identity_claim,
        identity_pairs: &identity_pairs,
        callees: call_facts.as_ref(),
    };
    semilla_core::timing::phase(CORE_OWNERS, || owners::assign(&owner_input, &mut report));
    owners::source_files(&owner_input, &mut report);
    files::compiled_files(&mut report.facts, input.before, input.after, &unit_files);
    owner_input.build_inputs(&mut report);
    let carried = owner_input.carried(&mut report);
    owner_input.file_notes(&mut report, &carried);
    owner_input.config_notes(&mut report, &carried);
    coreunicode::UnicodeFacts { step }.apply(&mut report);
    report.panic_delta = panic_sites(input.after) - panic_sites(input.before);
    owner_input.config_spotlight(&mut report, &carried);
    corefinish::Finish {
        input,
        oracle,
        renames: &renames,
        owner_input: &owner_input,
        full_list,
        build_failed,
        derive_edits,
        followers: &followers,
    }
    .apply(&mut report);
    StepOutcome::from_core(report, renames, bodies, identity_reason, selections)
}

impl<B: BodyOracle, E: ExprOracle> coreclaims::ClaimInputs<'_, '_, B, E> {
    fn identity_pairs(&self, identity_claim: Option<usize>) -> Vec<(usize, String, String)> {
        let step = self.input.step;
        let renames = self.renames;
        // Each entry of the rename map with its identity claim. An `impl` block and
        // its methods follow the move of their type (`checks::moved_impls`).
        renames
            .items
            .iter()
            .filter_map(|(old, new)| {
                let owns = |claim: &semilla_core::Claim| {
                    let Some(at) = claim.at.as_ref().filter(|_| is_identity(claim)) else {
                        return false;
                    };
                    let (module, name) = at.item.rsplit_once("::").unwrap_or(("", at.item.as_str()));
                    let with_type = old
                        .strip_prefix(module)
                        .and_then(|rest| rest.strip_prefix("::"))
                        .is_some_and(|rest| (rest.starts_with("impl ") || rest.starts_with('<')) && hints::words(rest).contains(&name));
                    at.item == *old || checks::is_child(old, &at.item) || with_type
                };
                Some((step.claims.iter().position(owns).or(identity_claim)?, old.clone(), new.clone()))
            })
            .collect()
    }
}

impl StepOutcome {
    fn from_core(
        report: StepReport,
        renames: semilla_syntax::Renames,
        bodies: Vec<super::BodyComparison>,
        identity_reason: Option<String>,
        selections: Vec<super::Selection>,
    ) -> Self {
        Self {
            macros: None,
            report,
            renames,
            bodies,
            identity_reason,
            stated_causes: BTreeMap::new(),
            selections,
            verdicts: BTreeMap::new(),
            explained: BTreeSet::new(),
            not_mapped: BTreeSet::new(),
            transforms: crate::transforms::Plan::default(),
            flow_changes: Vec::new(),
            sentence_templates: BTreeMap::new(),
            pair_gates: Vec::new(),
            doc_test_facts: BTreeSet::new(),
        }
    }
}
