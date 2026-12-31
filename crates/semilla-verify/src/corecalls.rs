use super::{BTreeMap, BodyOracle, CORE_MIR_FACTS, Category, ItemFacts, StepFacts, StepInput, Workspace, checks, item_facts};

/// The MIR facts of a step and the facts of its build code.
pub(super) struct Calls<'s, 'w, B: BodyOracle> {
    pub(super) input: &'s StepInput<'s, 'w>,
    pub(super) oracle: &'s B,
    pub(super) body_index: &'s checks::BodyIndex,
}

impl<B: BodyOracle> Calls<'_, '_, B> {
    /// The MIR callee lists: the evidence for the call sites and the affected bodies.
    pub(super) fn call_facts(&self, report: &mut StepFacts) -> Option<BTreeMap<String, ItemFacts>> {
        let Self { input, oracle, body_index } = *self;
        let step = input.step;
        if !body_index.available {
            return None;
        }
        match semilla_core::timing::phase(CORE_MIR_FACTS, || oracle.facts(step)) {
            Ok(found) => found.map(|found| item_facts(&found, input.after)),
            Err(error) => {
                report.shown.errors.push(format!("the MIR facts failed: {error:#}"));
                None
            }
        }
    }

    /// The fact of each changed file of a host package.
    pub(super) fn build_code(&self, report: &mut StepFacts) {
        let Self { input, oracle, .. } = *self;
        let step = input.step;
        // A changed file of a host package. The compiler runs this code during
        // each build, as it runs a build script. The file gets a fact with the spotlight "build
        // code". A file fact with a spotlight has the role already.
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
            content: Some(semilla_syntax::datafiles::content_change(old.as_deref(), new.as_deref(), None, None)),
            ..Default::default()
        });
        });
    }
}
