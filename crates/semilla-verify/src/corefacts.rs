use super::{BTreeSet, StepFacts, facts, owners};

impl owners::Input<'_> {
    pub(super) fn build_inputs(&self, report: &mut StepFacts) {
        let input = self;
        let body_index = self.body_index;
        // A file that a crate reads at build time is a build input, also when its name is on the file
        // allow list. With a changed body, the fact has its affected bodies. With no changed body, the effect is outside the bodies that Semilla
        // compares (docs, doc tests, attributes, code that no checked configuration compiles), so the
        // fact needs a reason.
        if body_index.available {
            // The items with a changed body that a fact owns: the report shows them.
            let shown: BTreeSet<String> = report.facts.iter().flat_map(|fact| fact.affected.iter().cloned()).collect();
            report.facts.iter_mut().for_each(|fact| {
                let Some(file) = fact.file.clone().filter(|file| {
                    fact.at.is_none()
                        && !fact.spotlight
                        && fact.affected.is_empty()
                        && !(input.before.is_rust_file(file) || input.after.is_rust_file(file))
                        && !semilla_syntax::datafiles::is_manifest(file)
                }) else {
                    return;
                };
                if let Some((reader, _)) =
                    owners::build_reader(input.before, input.after, &file).filter(|(_, items)| !items.iter().any(|item| shown.contains(item)))
                {
                    fact.spotlight = true;
                    fact.spotlight_why = Some(format!(
                        "`{reader}` reads this file at build time (`include_str!`, `include_bytes!`, or `include!`), and no body changed. The effect is outside the bodies that Semilla compares: docs and doc tests, attributes, or code that no checked configuration compiles"
                    ));
                }
            });
        }
    }

    pub(super) fn carried(&self, report: &mut StepFacts) -> BTreeSet<String> {
        let input = self;
        // A file that `include!` reads is Rust code that Semilla does not parse, whatever its name
        // is. Its fact has a spotlight (the file rule). The fact lists the items that
        // read the file and that a fact of this step shows: the file is code of them.
        let mut carried: BTreeSet<String> = BTreeSet::new();
        {
            let shown: BTreeSet<String> = report
                .facts
                .iter()
                .flat_map(|fact| fact.affected.iter().cloned().chain(fact.at.as_ref().map(|at| at.item.clone())))
                .collect();
            report
                .facts
                .iter_mut()
                .filter(|fact| fact.at.is_none() && fact.spotlight)
                .for_each(|fact| {
                    let Some(readers) = fact
                        .file
                        .as_deref()
                        .and_then(|file| owners::code_readers(input.before, input.after, file))
                    else {
                        return;
                    };
                    readers.iter().filter(|reader| shown.contains(*reader)).for_each(|reader| {
                        if !fact.affected.contains(reader) {
                            fact.affected.push(reader.clone());
                        }
                    });
                    fact.affected.sort();
                    carried.extend(readers);
                });
        }

        carried
    }

    pub(super) fn file_notes(&self, report: &mut StepFacts, carried: &BTreeSet<String>) {
        let body_index = self.body_index;
        // A fact whose bodies read a file at build time: the fact needs a reason.
        // A use of the build configuration gives no spotlight: see the note below.
        report.facts.iter_mut().for_each(|fact| {
            let own = fact.at.as_ref().map(|at| at.item.clone());
            let Some(text) = facts::file_spotlight(fact.affected.iter().chain(own.iter()).filter(|item| !carried.contains(*item)), body_index) else {
                return;
            };
            fact.spotlight_why = Some(match fact.spotlight_why.take() {
                Some(why) => format!("{why}; {text}"),
                None => text,
            });
            fact.spotlight = true;
        });
    }

    pub(super) fn config_notes(&self, report: &mut StepFacts, carried: &BTreeSet<String>) {
        let body_index = self.body_index;
        // A fact whose bodies have equal compiled code in only some of the checked configurations. The fact gets a note, and it needs no reason.
        report.facts.iter_mut().for_each(|fact| {
            let own = fact.at.as_ref().map(|at| at.item.clone());
            let Some(note) = facts::config_note(fact.affected.iter().chain(own.iter()), body_index) else {
                return;
            };
            fact.note = Some(note);
        });

        // A fact with a body that has code under a build condition that Semilla did not check:
        // `cfg!`, a `cfg` attribute, `option_env!`, or a macro that Semilla cannot
        // see into. The fact gets a note. The note asks for no reason, and it changes no result.
        report.facts.iter_mut().for_each(|fact| {
            let own = fact.at.as_ref().map(|at| at.item.clone());
            let Some(note) = facts::stop_note(fact.affected.iter().chain(own.iter()), body_index, carried) else {
                return;
            };
            fact.note = Some(match fact.note.take() {
                Some(old) => format!("{old}; {note}"),
                None => note,
            });
        });
    }
}
