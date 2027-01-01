use super::{BTreeMap, BTreeSet, BodyComparison, BodyOracle, StepFacts, StepInput, checks, followers};

pub(super) struct Compilation {
    pub(super) renames: semilla_syntax::Renames,
    pub(super) bodies: Vec<BodyComparison>,
    pub(super) facts_span: Option<semilla_core::tasks::Span>,
}

pub(super) struct CompileInputs<'s, 'w, B: BodyOracle> {
    pub(super) input: &'s StepInput<'s, 'w>,
    pub(super) bodies: &'s B,
}

impl<B: BodyOracle> CompileInputs<'_, '_, B> {
    pub(super) fn compile(&self, report: &mut StepFacts) -> Compilation {
        let Self { input, bodies: oracle } = *self;
        let step = input.step;
        // Each part of the main chain is a task on the time line.
        let compare_span = semilla_core::tasks::span("the compare of the bodies of the step");

        // 1. The rename map of the step: the pairs of its tree intent file fill it.
        // The MIR names the members of a type by their paths (`k::Pair.a`, `k::Kind::Small`), so the
        // rename map of the items also maps the renamed fields and variants.
        let mut renames = semilla_syntax::Renames::default();
        // The rename map of a tree step comes from the pairs of its file: each reader of the
        // map (the compare, the graphs, the equal-MIR checks) pairs the bodies by them.
        let tree_renames = step.agent.tree_intent.as_ref().and_then(|_| oracle.tree_renames(step));
        report.tree_pairs = step.agent.tree_intent.as_ref().and_then(|_| oracle.tree_pairs(step));
        if let Some(map) = &tree_renames {
            let kept = map.iter().filter(|(_, to)| !to.ends_with(semilla_core::treebodies::REMOVED));
            renames.items.extend(kept.map(|(from, to)| (from.clone(), to.clone())));
        }

        // 2. The MIR bodies, in each checked configuration.
        let compared = oracle.compare(step, &tree_renames.unwrap_or_else(|| self.item_renames(&renames)));
        drop(compare_span);
        let facts_span = semilla_core::tasks::span("the facts of the core check");
        let bodies = compared.unwrap_or_else(|error| {
            report.shown.errors.push(format!("the body check failed: {error:#}"));
            Vec::new()
        });
        // A made body that follows its item is no compared body of its own.
        // A made body of an item whose attributes a statement changes is a body of its own.
        let tree_map = oracle.tree_map(step);
        let attributes = followers::Attributes {
            trees: [input.before, input.after],
            map: tree_map.as_ref(),
        };
        Compilation {
            renames,
            bodies: followers::Followers::split(bodies, &attributes),
            facts_span,
        }
    }

    /// The rename map of the bodies of a step with no tree intent file.
    ///
    /// The name of a compiled body has no twin number. A twin in a file that no checked unit
    /// reads gives no compiled body.
    fn item_renames(&self, renames: &semilla_syntax::Renames) -> BTreeMap<String, String> {
        let input = self.input;
        let read = self.bodies.truths(input.step).unwrap_or_default().map(|side| -> BTreeSet<String> {
            let units = side.into_iter().filter(|config| config.known).flat_map(|config| config.units);
            units.flat_map(|unit| unit.files).collect()
        });
        let read = [0, 1].map(|side| Some(&read[side]).filter(|files| !files.is_empty()));
        checks::body_renames(&renames.items, input.before, input.after, read)
    }
}
