use super::{BTreeSet, StepFacts, owners};

impl owners::Input<'_> {
    /// A file that `include!` reads is Rust code that Semilla does not parse, whatever its name
    /// is. Its fact lists the items that read the file and that a fact of this step shows: the
    /// file is code of them.
    pub(super) fn carried(&self, report: &mut StepFacts) {
        let shown: BTreeSet<String> = report
            .facts
            .iter()
            .flat_map(|fact| fact.affected.iter().cloned().chain(fact.at.as_ref().map(|at| at.item.clone())))
            .collect();
        for fact in report.facts.iter_mut().filter(|fact| fact.at.is_none()) {
            let readers = fact.file.as_deref().and_then(|file| owners::code_readers(self.before, self.after, file));
            for reader in readers.into_iter().flatten().filter(|reader| shown.contains(reader)) {
                if !fact.affected.contains(&reader) {
                    fact.affected.push(reader);
                }
            }
            fact.affected.sort();
        }
    }

    /// The last pass over the facts and the errors of the step.
    pub(super) fn finish(&self, report: &mut StepFacts) {
        // The final assertion: no path removes a changed body from the report.
        report.shown.errors.extend(
            owners::check(self, report)
                .into_iter()
                .map(|name| format!("internal: a changed body has no owner: `{name}`")),
        );

        // A nested function is its own body. The lists get the names for the
        // reader after the last pass that reads them.
        if self.body_index.available {
            for fact in &mut report.facts {
                let shown: BTreeSet<String> = fact.affected.iter().flat_map(|item| self.body_index.shown_bodies(item)).collect();
                fact.affected = shown.into_iter().collect();
            }
        }

        // A failed check build gives the same long error to `compare` and
        // to `facts`. The report shows each distinct error one time, complete.
        let mut seen = BTreeSet::new();
        report.shown.errors.retain(|error| seen.insert(error.clone()));
    }
}
