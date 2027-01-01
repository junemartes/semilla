use super::{BodyOracle, CORE_OTHERS, StepFacts, StepInput, comparefacts, edits, followers, owners, uncompiled};

pub(super) struct Finish<'s, 'w, B: BodyOracle> {
    pub(super) input: &'s StepInput<'s, 'w>,
    pub(super) oracle: &'s B,
    pub(super) renames: &'s semilla_syntax::Renames,
    pub(super) owner_input: &'s owners::Input<'s>,
    pub(super) full_list: bool,
    pub(super) build_failed: bool,
    pub(super) derive_edits: bool,
    pub(super) followers: &'s followers::Followers,
}

impl<B: BodyOracle> Finish<'_, '_, B> {
    pub(super) fn apply(&self, report: &mut StepFacts) {
        let Self {
            input,
            oracle,
            renames,
            owner_input,
            full_list,
            build_failed,
            derive_edits,
            followers,
        } = *self;
        let step = input.step;
        let body_index = owner_input.body_index;
        let truths = if body_index.available {
            oracle.truths(step).unwrap_or_default()
        } else {
            Default::default()
        };
        owner_input.claim_spotlight(report);
        // The compare result of each fact.
        comparefacts::CompareInputs {
            body_index,
            before: input.before,
            after: input.after,
            renames,
            build_failed,
            truths: &truths,
            syntax_only: step.syntax_only,
        }
        .set_compare(report);

        // An edit in code that no checked configuration compiles has no compare.
        if body_index.available {
            let mut dead = uncompiled::dead_edits([input.before, input.after], &truths, body_index, &[]);
            // With a list that is not the full list, each line names what checks the code
            //, and one note of the step gives the options of the command line.
            if !dead.is_empty() && !full_list {
                let others = semilla_core::timing::phase(CORE_OTHERS, || oracle.other_configs(step));
                dead = uncompiled::dead_edits([input.before, input.after], &truths, body_index, &others);
                report.notes.extend(uncompiled::check_note(&dead, &others));
            }
            // A manifest part that only a configuration outside the list uses names the
            // option, and it is not `no code`.
            if !full_list
                && report
                    .facts
                    .iter()
                    .any(|fact| fact.category == semilla_core::Category::Manifest && fact.compare == semilla_core::Compare::NoCode)
                && let Some(table) = oracle.feature_table(step)
            {
                uncompiled::manifest_checks(report, &table, &oracle.other_configs(step));
            }
            uncompiled::apply(&dead, [input.before, input.after], step, renames, report);
        }

        // The final assertion: no path removes a changed body from the report.
        report.shown.errors.extend(
            owners::check(owner_input, report)
                .into_iter()
                .map(|name| format!("internal: a changed body has no owner: `{name}`")),
        );

        // A nested function is its own body. The lists get the names for the
        // reader after the last pass that reads them.
        if body_index.available {
            let lists = report
                .facts
                .iter_mut()
                .map(|fact| &mut fact.affected)
                .chain(report.claims.iter_mut().map(|claim| &mut claim.affected));
            lists.for_each(|list| {
                let mut shown: Vec<String> = list.iter().flat_map(|item| body_index.shown_bodies(item)).collect();
                shown.sort();
                shown.dedup();
                *list = shown;
            });
        }

        if derive_edits {
            edits::fold_macro_renames(&mut report.facts, input.before, input.after);
            edits::fold(&mut report.facts, |_| None);
        }
        followers.notes(&mut report.facts, body_index);
        // A failed check build gives the same long error to `compare` and
        // to `facts`. The report shows each distinct error one time, complete.
        let mut seen = std::collections::BTreeSet::new();
        report.shown.errors.retain(|error| seen.insert(error.clone()));
    }
}
