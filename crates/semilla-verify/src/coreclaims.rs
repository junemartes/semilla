use super::{
    BTreeMap, BTreeSet, BodyComparison, BodyOracle, CORE_CLAIMS, CORE_IDENTITY, CORE_MIR_FACTS, Category, ClaimResult, ClaimStatus, ExprOracle,
    ItemFacts, StepInput, StepReport, Workspace, checks, identitycheck, is_identity, item_facts,
};

struct Properties {
    calls: BTreeMap<String, BTreeSet<String>>,
    facts: Option<BTreeMap<String, ItemFacts>>,
}

pub(super) struct Claims {
    pub(super) facts: Option<BTreeMap<String, ItemFacts>>,
    pub(super) identity_derived: BTreeSet<String>,
    pub(super) identity_reason: Option<String>,
    pub(super) identity_status: Option<(ClaimStatus, Option<String>)>,
}

pub(super) struct ClaimInputs<'s, 'w, B: BodyOracle, E: ExprOracle> {
    pub(super) input: &'s StepInput<'s, 'w>,
    pub(super) oracle: &'s B,
    pub(super) exprs: &'s E,
    pub(super) bodies: &'s [BodyComparison],
    pub(super) body_index: &'s checks::BodyIndex,
    pub(super) renames: &'s semilla_syntax::Renames,
}

impl<B: BodyOracle, E: ExprOracle> ClaimInputs<'_, '_, B, E> {
    pub(super) fn check(&self, report: &mut StepReport, derived_identity: bool) -> Claims {
        let Self {
            input,
            exprs,
            bodies,
            body_index,
            renames,
            ..
        } = *self;
        let step = input.step;
        let Properties { calls, facts } = self.properties(report);
        // 3. Each claim.
        let context = checks::Context {
            step,
            before: input.before,
            after: input.after,
            bodies: body_index,
            exprs,
            renames,
            calls: &calls,
            facts: facts.as_ref(),
        };
        let mut results = Vec::new();
        step.claims.iter().for_each(|claim| {
            let outcome = semilla_core::timing::phase(CORE_CLAIMS, || checks::check(&context, claim));
            results.push((claim, outcome));
        });

        // An identity step: a step with a `rename` or a `move-item` claim must be neutral.
        let mut identity_derived: BTreeSet<String> = BTreeSet::new();
        let mut identity_reason = None;
        let identity_status = semilla_core::timing::phase(CORE_IDENTITY, || {
            identitycheck::IdentityInputs {
                step,
                results: &results,
                bodies,
                body_index,
                renames,
                before: input.before,
                after: input.after,
            }
            .identity_step(&mut identity_derived, derived_identity.then_some(&mut identity_reason))
        });

        self.report(&results, identity_status.as_ref(), report);
        Claims {
            facts,
            identity_derived,
            identity_reason,
            identity_status,
        }
    }

    fn properties(&self, report: &mut StepReport) -> Properties {
        let Self { input, oracle, .. } = *self;
        let step = input.step;
        // The data of the property claims: the local calls (syntax), and the MIR facts.
        let properties: Vec<&semilla_core::Claim> = step
            .claims
            .iter()
            .filter(|c| semilla_core::ops::op(&c.op).is_some_and(|i| i.kind == semilla_core::OpKind::Property))
            .collect();
        let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        if !properties.is_empty() {
            let graph = semilla_syntax::graph::workspace_graph(input.after, &BTreeMap::new(), &BTreeMap::new());
            graph
                .edges
                .iter()
                .filter(|e| e.kind == semilla_core::view::GraphEdgeKind::Call)
                .for_each(|edge| {
                    calls.entry(edge.from.clone()).or_default().insert(edge.to.clone());
                });
        }
        let mut facts: Option<BTreeMap<String, ItemFacts>> = None;
        if properties
            .iter()
            .any(|c| matches!(c.op.as_str(), "no-io" | "calls-only" | "no-panic" | "no-unsafe" | "tested-by"))
        {
            match oracle.facts(step) {
                Ok(Some(found)) => facts = Some(item_facts(&found, input.after)),
                Ok(None) => {}
                // The same build serves `compare` and `facts`. A failed build gives both the same
                // error; the report shows it one time.
                Err(error) => {
                    let text = format!("the MIR facts failed: {error:#}");
                    let build_failed = |e: &String| {
                        e.contains("cargo check failed") || e.contains("cargo cannot get a dependency") || e.contains("the body check failed")
                    };
                    if !(build_failed(&text) && report.errors.iter().any(build_failed)) {
                        report.errors.push(text);
                    }
                }
            }
        }

        Properties { calls, facts }
    }

    fn report(
        &self,
        results: &[(&semilla_core::Claim, checks::Outcome)],
        identity_status: Option<&(ClaimStatus, Option<String>)>,
        report: &mut StepReport,
    ) {
        report
            .claims
            .extend(results.iter().map(|(claim, outcome)| self.claim_result(claim, outcome, identity_status)));
    }
    pub(super) fn call_facts(&self, facts: Option<&BTreeMap<String, ItemFacts>>, report: &mut StepReport) -> Option<BTreeMap<String, ItemFacts>> {
        let Self {
            input, oracle, body_index, ..
        } = *self;
        let step = input.step;
        // The facts: the type-level changes that no claim explains.
        // The MIR callee lists are the evidence for the call sites and the affected bodies.
        let mut call_facts = facts.cloned();
        if call_facts.is_none() && body_index.available {
            match semilla_core::timing::phase(CORE_MIR_FACTS, || oracle.facts(step)) {
                Ok(Some(found)) => call_facts = Some(item_facts(&found, input.after)),
                Ok(None) => {}
                Err(error) => report.errors.push(format!("the MIR facts failed: {error:#}")),
            }
        }

        call_facts
    }
    pub(super) fn build_code(&self, report: &mut StepReport) {
        let Self { input, oracle, .. } = *self;
        let step = input.step;
        // A changed file of a host package. The compiler runs this code during
        // each build, as it runs a build script. The file gets a fact with the spotlight "build
        // code", so it needs a reason. A file fact with a spotlight has the role already.
        oracle.build_code_files(step).into_iter().for_each(|(file, why)| {
            let place = format!("{file}:");
            if report.facts.iter().any(|fact| fact.spotlight && fact.part.starts_with(&place)) {
                return;
            }
            let text = |ws: &Workspace| ws.other_files.get(&file).or_else(|| ws.rust_files.get(&file)).cloned();
            let (old, new) = (text(input.before), text(input.after));
            // The oracle gives the files against the base tree. Only a file that this step changes
            // gets the fact.
            let entry = |ws: &Workspace| ws.files.get(&file).map(|entry| entry.hash.clone());
            if entry(input.before) == entry(input.after) && old == new {
                return;
            }
            let what = match (&old, &new) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "changed",
            };
            report.facts.push(semilla_core::report::Fact {
            id: format!("f{}", report.facts.len() + 1),
            file: Some(file.clone()),
            part: place.clone(),
            description: format!("{file}: {what}"),
            status: "derived".into(),
            category: Category::BuildCode,
            spotlight: true,
            spotlight_why: Some(format!("build code: this file is {why}. The compiler runs this code during each build, and it can change the code and the result of the build")),
            reason: step.reasons.get(&place).cloned(),
            content: Some(semilla_syntax::datafiles::content_change(old.as_deref(), new.as_deref(), None, None)),
            ..Default::default()
        });
        });
    }
    fn claim_result(
        &self,
        claim: &semilla_core::Claim,
        outcome: &checks::Outcome,
        identity_status: Option<&(ClaimStatus, Option<String>)>,
    ) -> ClaimResult {
        let step = self.input.step;
        let mut status = outcome.status.clone();
        let mut hint = outcome.hint.clone();
        if let Some((identity, identity_hint)) = identity_status.filter(|_| is_identity(claim) && outcome.status.is_verified()) {
            status = identity.clone();
            hint.clone_from(identity_hint);
        }
        if status.is_verified() && !outcome.self_evident {
            status = ClaimStatus::Empty;
        }
        ClaimResult {
            build_code: None,
            claim: claim.id.clone(),
            step: step.index,
            status,
            category: outcome.category,
            effect: outcome.effect,
            witness: outcome.witness.clone(),
            hint,
            before: outcome.before.clone(),
            after: outcome.after.clone(),
            affected: Vec::new(),
            complete_calls: outcome.complete_calls.clone(),
        }
    }
}
