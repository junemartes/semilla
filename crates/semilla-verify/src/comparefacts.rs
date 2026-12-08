use super::{Category, Compare, ConfigTruth, StepReport, Workspace, cfgcond, checks, facts, files, hints, records, twin_compiled, uncompiled};

/// The inputs of the compare results of the facts of a step.
pub(crate) struct CompareInputs<'a> {
    pub(crate) body_index: &'a checks::BodyIndex,
    pub(crate) before: &'a Workspace,
    pub(crate) after: &'a Workspace,
    pub(crate) renames: &'a semilla_syntax::Renames,
    pub(crate) build_failed: bool,
    pub(crate) truths: &'a [Vec<ConfigTruth>; 2],
    pub(crate) syntax_only: bool,
}

impl CompareInputs<'_> {
    /// Sets the compare result of each fact.
    ///
    /// 1. A fact with the result `not checked` keeps it.
    /// 2. A doc test: `no compare`. The build check of the step does not compile a doc test.
    /// 3. A failed build: `no compare`, with the cause.
    /// 4. A syntax check has no MIR: `pending`. A doc text, a comment, and a format change of a manifest
    ///    have no code: `no code`.
    /// 5. A fact with a changed body (`affected`): `code different`.
    /// 6. A fact in a function that no checked configuration compiles: `no compare`.
    /// 7. A doc text, a comment, a manifest key, and a file with no changed body: `no code`.
    /// 8. Each other fact: `code equal`.
    pub(crate) fn set_compare(&self, report: &mut StepReport) {
        self.set_unsafe(report);
        Self::set_other_edits(report);
        report.facts.iter_mut().for_each(|fact| self.set_fact(fact));
    }

    fn set_unsafe(&self, report: &mut StepReport) {
        // A changed body with `unsafe` code: the body of the edit, and each body
        // with changed compiled code. An edit of the signature only is not an edit of the body.
        // the record of the compiler decides; a tree with no record of the item reads the
        // tokens of the item (a comment, a doc comment, and a string are no tokens).
        let has_unsafe = |item: &str| {
            [self.after, self.before].iter().any(|ws| {
                ws.items.get(item).is_some_and(|found| {
                    found.kind == semilla_syntax::ItemKind::Fn
                        && found.body.is_some()
                        && records::item_unsafe(ws, item).unwrap_or_else(|| {
                            cfgcond::has_keyword(&found.text, "unsafe").unwrap_or_else(|| hints::words(&found.text).contains(&"unsafe"))
                        })
                })
            })
        };
        report.facts.iter_mut().for_each(|fact| {
            let in_body = fact
                .at
                .as_ref()
                .filter(|at| at.path.first().is_some_and(|first| first.to_string() != "sig"))
                .is_some_and(|at| has_unsafe(&at.item));
            fact.unsafe_code = in_body || fact.affected.iter().any(|item| has_unsafe(item));
        });
    }

    fn set_other_edits(report: &mut StepReport) {
        // Two or more edits in one body with changed compiled code: the compare is
        // a result of the edits together, and each fact says so.
        let body_of = |fact: &semilla_core::Fact| {
            fact.at
                .as_ref()
                .filter(|at| !at.path.is_empty() && fact.affected.contains(&at.item))
                .map(|at| at.item.clone())
        };
        let edited: Vec<Option<String>> = report.facts.iter().map(body_of).collect();
        report.facts.iter_mut().enumerate().for_each(|(index, fact)| {
            fact.other_edits = match &edited[index] {
                Some(body) => edited
                    .iter()
                    .enumerate()
                    .filter(|(other, item)| *other != index && item.as_ref() == Some(body))
                    .count(),
                None => 0,
            };
        });
    }

    fn set_fact(&self, fact: &mut semilla_core::Fact) {
        // A syntax-only check: no fact has a compare result, and no note gives a cause
        // for a compare that Semilla did not make.
        if self.syntax_only {
            fact.compare = Compare::Off;
            return;
        }
        if fact.compare == Compare::NotChecked {
            return;
        }
        let no_code = match fact.category {
            Category::Docs => fact.part != "doc test",
            Category::Manifest | Category::File | Category::BuildCode => true,
            _ => false,
        };
        // A doc test, and a `doc(test(…))` attribute that changes each doc test of the crate.
        let doc_test = fact.part == "doc test"
            || fact
                .spotlight_why
                .as_deref()
                .is_some_and(|why| why.starts_with(facts::DOC_TEST_SPOTLIGHT));
        if doc_test {
            fact.compare = Compare::NoCompare;
            Self::note(fact, format!("{} {}", uncompiled::NO_COMPARE, facts::DOC_TEST_COMPARE));
            return;
        }
        if !self.body_index.available {
            if self.build_failed {
                fact.compare = Compare::NoCompare;
                Self::note(fact, format!("{} the build failed", uncompiled::NO_COMPARE));
            } else {
                // A manifest key and a file can change a body: only the compiled check knows.
                let format_only = fact.category == Category::Manifest && fact.description.ends_with(": format only");
                fact.compare = if fact.category == Category::Docs || format_only {
                    Compare::NoCode
                } else {
                    Compare::Pending
                };
            }
            return;
        }
        if !fact.affected.is_empty() {
            fact.compare = Compare::CodeDifferent;
            return;
        }
        // A member order has effects that no MIR body shows: the drop order, the
        // output order of a derive, the discriminant values. Equal bodies are not a result.
        if fact.part == "member order" {
            fact.compare = Compare::NoCompare;
            Self::note(
                fact,
                format!("{} the MIR bodies do not show each effect of a member order", uncompiled::NO_COMPARE),
            );
            return;
        }
        self.set_compiled(fact, no_code);
    }

    fn set_compiled(&self, fact: &mut semilla_core::Fact, no_code: bool) {
        // A fact in a function that no checked configuration compiles. The functions of a fact:
        // the item of the fact, and each function in the lines of the item (an impl, a module).
        // Rustdoc does not document code that no checked configuration compiles: the
        // doc text of such a function has no doc test record, so it has no compare too. A plain
        // comment, and a doc text of an item that holds such a function, keep `no code`.
        let own_doc = fact.is_doc();
        let inactive = fact.at.as_ref().filter(|_| !no_code || own_doc).and_then(|at| {
            let mut found = Self::functions(self.after, &at.item);
            // A function with a new name or a new module has its body at the new path.
            found.extend(
                Self::functions(self.before, &at.item)
                    .into_iter()
                    .map(|function| self.renames.items.get(&function).cloned().unwrap_or(function)),
            );
            found
                .into_iter()
                .find(|function| !self.body_index.has_body(function) && (!own_doc || *function == at.item))
        });
        if let Some(item) = inactive {
            if matches!(fact.category, Category::Added | Category::Removed) && twin_compiled(self.before, self.after, self.truths, &item) {
                fact.compare = Compare::CodeDifferent;
                fact.affected = vec![item];
                return;
            }
            fact.compare = Compare::NoCompare;
            Self::note(fact, format!("{} {} `{item}`", uncompiled::NO_COMPARE, uncompiled::NO_CONFIGURATION));
            return;
        }
        // An added or a removed item with no body (a type, a trait) has no compiled code. An
        // item with a body that is here has a compiled body with an equal result : a different definition of the name gives the same code.
        // A new version of a dependency: Semilla does not compare its code.
        if fact.category == Category::Manifest && fact.at.is_none() && files::is_dependency_version(&fact.part) {
            fact.compare = Compare::NoCompare;
            Self::note(
                fact,
                format!("{} Semilla does not compare the code of a dependency", uncompiled::NO_COMPARE),
            );
            return;
        }
        let bodies = fact
            .at
            .as_ref()
            .is_some_and(|at| !Self::functions(self.after, &at.item).is_empty() || !Self::functions(self.before, &at.item).is_empty());
        let no_body = matches!(fact.category, Category::Added | Category::Removed) && !bodies;
        fact.compare = if no_code || no_body { Compare::NoCode } else { Compare::CodeEqual };
        // Rust code that Semilla does not parse and that no compiled body reads is
        // no file with no code.
        if fact.compare == Compare::NoCode
            && let Some(reason) = files::not_parsed(fact, [self.before, self.after])
        {
            fact.compare = Compare::NoCompare;
            Self::note(fact, format!("{} not parsed: {reason}", uncompiled::NO_COMPARE));
        }
    }

    fn functions(ws: &Workspace, item: &str) -> Vec<String> {
        let Some(outer) = ws.items.get(item) else { return Vec::new() };
        let inside = |inner: &&semilla_syntax::Item| {
            inner.kind == semilla_syntax::ItemKind::Fn
                && inner.body.is_some()
                && inner.file == outer.file
                && inner.line_start >= outer.line_start
                && inner.line_end <= outer.line_end
        };
        ws.items.values().filter(inside).map(|inner| inner.path.clone()).collect()
    }

    fn note(fact: &mut semilla_core::Fact, text: String) {
        fact.note = Some(match fact.note.take() {
            Some(old) if old.contains(&text) => old,
            Some(old) => format!("{old}; {text}"),
            None => text,
        });
    }
}
