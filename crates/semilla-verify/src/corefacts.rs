use super::{BTreeSet, StepReport, checks, facts, is_identity, is_public, owners, records};

impl owners::Input<'_> {
    pub(super) fn build_inputs(&self, report: &mut StepReport) {
        let input = self;
        let step = self.step;
        let body_index = self.body_index;
        // A file that a crate reads at build time is a build input, also when its name is on the file
        // allow list. With a changed body, the fact has its affected bodies. With no changed body, the effect is outside the bodies that Semilla
        // compares (docs, doc tests, attributes, code that no checked configuration compiles), so the
        // fact needs a reason.
        if body_index.available {
            // The items with a changed body that a fact or a claim owns: the report shows them.
            let shown: BTreeSet<String> = report
                .facts
                .iter()
                .flat_map(|fact| fact.affected.iter().cloned())
                .chain(report.claims.iter().flat_map(|claim| claim.affected.iter().cloned()))
                .collect();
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
                    fact.reason = step.reasons.get(&fact.part).cloned();
                }
            });
        }
    }

    pub(super) fn carried(&self, report: &mut StepReport) -> BTreeSet<String> {
        let input = self;
        // A file that `include!` reads is Rust code that Semilla does not parse, whatever its name
        // is. Its fact has a spotlight (the file rule). The fact lists the items that
        // read the file and that a fact or a claim of this step shows: the file is code of them.
        let mut carried: BTreeSet<String> = BTreeSet::new();
        {
            let shown: BTreeSet<String> = report
                .facts
                .iter()
                .flat_map(|fact| fact.affected.iter().cloned().chain(fact.at.as_ref().map(|at| at.item.clone())))
                .chain(report.claims.iter().flat_map(|claim| claim.affected.iter().cloned()))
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

    pub(super) fn file_notes(&self, report: &mut StepReport, carried: &BTreeSet<String>) {
        let step = self.step;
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
            if fact.reason.is_none() {
                fact.reason = match &fact.at {
                    Some(at) => step.reasons.get(&at.to_string()).or_else(|| step.reasons.get(&at.item)).cloned(),
                    None => step.reasons.get(&fact.part).cloned(),
                };
            }
        });
    }

    pub(super) fn config_notes(&self, report: &mut StepReport, carried: &BTreeSet<String>) {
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

    pub(super) fn config_spotlight(&self, report: &mut StepReport, carried: &BTreeSet<String>) {
        let body_index = self.body_index;
        // Each body that reads a file at build time. A use of the build
        // configuration gives no line.
        let config_items: BTreeSet<String> = body_index
            .config_names()
            .map(|name| body_index.item_of_name(name).unwrap_or_else(|| name.clone()))
            .collect();
        // The name of a body is not always the key of a reason: the body of an
        // associated constant of a trait impl has the MIR name `<T as Trait>::C`, and the fact is
        // at the impl. The line gives each key that is not the name.
        let config_keys = |item: &String| -> Vec<String> {
            let mut keys: Vec<String> = Vec::new();
            report
                .facts
                .iter()
                .filter(|fact| fact.spotlight_why.as_deref().is_some_and(|why| why.contains(facts::INCLUDE_SPOTLIGHT)))
                .for_each(|fact| {
                    let own = fact.at.as_ref().map(|at| &at.item);
                    let names = |name: &String| name == item || body_index.item_of_name(name).as_ref() == Some(item);
                    if own == Some(item) || fact.affected.iter().any(names) {
                        let key = fact.at.as_ref().map_or_else(|| fact.part.clone(), std::string::ToString::to_string);
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                });
            keys
        };
        let config_lines: Vec<String> = config_items
            .iter()
            .filter(|item| !carried.contains(*item) && facts::reads_files(body_index, item))
            .map(|item| match config_keys(item) {
                keys if keys.is_empty() || keys == [item.clone()] => format!("a file that the code reads at build time: {item}"),
                keys => format!(
                    "a file that the code reads at build time: {item} (the key of the reason: {})",
                    keys.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", ")
                ),
            })
            .collect();
        report.spotlight.extend(config_lines);
        // The line of a features change prints the name of the manifest. The name is
        // not the key of a reason, so the line gives the keys of the facts of the features table.
        report.spotlight.iter_mut().for_each(|line| {
            let Some(file) = line.strip_prefix("features: ") else { return };
            let prefix = format!("{file}:features.");
            let keys: Vec<String> = report
                .facts
                .iter()
                .filter(|fact| fact.spotlight && fact.at.is_none() && fact.part.starts_with(&prefix))
                .map(|fact| format!("`{}`", fact.part))
                .collect();
            if !keys.is_empty() {
                *line = format!("{line} (the key of the reason: {})", keys.join(", "));
            }
        });
        report.spotlight.sort();
    }

    pub(super) fn claim_spotlight(&self, report: &mut StepReport) {
        let input = self;
        let step = self.step;
        step.claims.iter().filter(|claim| claim.op == "replace-macro-input").for_each(|claim| {
            if let Some(at) = &claim.at {
                report.spotlight.push(format!("macro input: {at}"));
            }
        });
        // `tested-by` proves that the test calls the function, not that it checks a result. A test
        // body with no assertion (no `assert!`, `unwrap`, `expect`, `panic!`, or indexing) is in the
        // spotlight.
        step.claims.iter().filter(|claim| claim.op == "tested-by").for_each(|claim| {
            let Some(test) = claim.arg_str("test") else { return };
            let found = input.after.items.get(test).or_else(|| {
                input
                    .after
                    .items
                    .values()
                    .find(|item| item.path.rsplit("::").next() == Some(test) && records::test_code(input.after, &item.path) == Ok(true))
            });
            if let Some(item) = found.filter(|item| checks::item_panic_sites(item).is_empty()) {
                report.spotlight.push(format!(
                    "test without an assertion: `{}` (claim {}) calls the function but checks nothing in its body",
                    item.path, claim.id
                ));
            }
        });
        step.claims.iter().filter(|claim| claim.op == "rewrite-item").for_each(|claim| {
            if let Some(at) = &claim.at {
                report
                    .spotlight
                    .push(format!("rewritten item: {at} ({})", claim.arg_str("note").unwrap_or("")));
            }
        });
        let (mut level, mut api_changes): (&str, Vec<String>) = ("patch", Vec::new());
        // A rename or a move of a public item changes the public API too: the diff applies the name
        // map first, so it gives no edit for it.
        step.claims.iter().filter(|c| is_identity(c)).for_each(|claim| {
            let Some(at) = &claim.at else { return };
            if is_public(input.before, &at.item) {
                let new = self.renames.get(&at.item).cloned().unwrap_or_default();
                api_changes.insert(
                    0,
                    format!("{} `{}` → `{new}`", if claim.op == "rename" { "renamed" } else { "moved" }, at.item),
                );
                level = "major";
            }
        });
        // The level comes from the effective visibility of the compiler: with no record of
        // a tree, it waits for the build.
        report.api_level = (input.before.names.get().is_some() && input.after.names.get().is_some()).then(|| level.to_string());
        report.api_changes = api_changes;
    }
}
