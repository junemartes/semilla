use super::{Step, StepReport, facts};

pub(super) struct UnicodeFacts<'a> {
    pub(super) step: &'a Step,
}

impl UnicodeFacts<'_> {
    pub(super) fn apply(&self, report: &mut StepReport) {
        let mut literals: Vec<Vec<facts::NewLiteral>> = report.facts.iter().map(|_| Vec::new()).collect();
        let mut add_literals = |fact: usize, old: &str, new: &str| {
            for literal in facts::new_literals(old, new) {
                Self::merge_literal(&mut literals[fact], literal);
            }
        };
        report.facts.iter().enumerate().for_each(|(index, fact)| {
            std::iter::once(fact.description.as_str())
                .chain(fact.sites.iter().map(|group| group.edit.as_str()))
                .for_each(|text| {
                    if let Some((old, new)) = facts::change_sides(text) {
                        add_literals(index, old, new);
                    }
                });
            if let Some(content) = &fact.content {
                let side = |mark: char| {
                    content
                        .lines()
                        .filter(|line| line.starts_with(mark) && !line.starts_with("+++") && !line.starts_with("---"))
                        .map(|line| &line[1..])
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                add_literals(index, &side('-'), &side('+'));
            }
        });
        report
            .facts
            .iter_mut()
            .zip(literals)
            .for_each(|(fact, literals)| self.fact(fact, &literals));
    }

    fn fact(&self, fact: &mut semilla_core::Fact, literals: &[facts::NewLiteral]) {
        let step = self.step;
        let added: String = fact
            .content
            .as_deref()
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with('+'))
            .collect::<Vec<_>>()
            .join("\n");
        let mut names: Vec<String> = Vec::new();
        std::iter::once(fact.description.as_str())
            .chain(fact.sites.iter().map(|group| group.edit.as_str()))
            .chain(std::iter::once(added.as_str()))
            .for_each(|text| {
                for (_, name) in facts::non_ascii_names(text) {
                    Self::keep_name(&mut names, name);
                }
            });
        Self::quiet(fact, literals);
        fact.description = facts::with_ascii_forms(&fact.description);
        fact.sites.iter_mut().for_each(|group| {
            group.edit = facts::with_ascii_forms(&group.edit);
        });
        let mut causes = Vec::new();
        if !names.is_empty() {
            let list: Vec<String> = names
                .iter()
                .map(|name| format!("`{name}` (`{}`)", semilla_core::text::ascii_form(name).unwrap_or_default()))
                .collect();
            causes.push(format!("{}: {}", facts::NON_ASCII, list.join(", ")));
        }
        let changed: Vec<String> = literals
            .iter()
            .filter(|literal| !literal.chars.is_empty())
            .map(|literal| {
                format!(
                    "{} in {}",
                    literal.chars.iter().map(|c| Self::form(&c.to_string())).collect::<Vec<_>>().join(", "),
                    Self::form(&literal.text)
                )
            })
            .collect();
        if !changed.is_empty() {
            causes.push(format!("{}: {}", facts::NON_ASCII_LITERAL, changed.join("; ")));
        }
        if causes.is_empty() {
            return;
        }
        let text = causes.join("; ");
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
    }

    fn quiet(fact: &mut semilla_core::Fact, literals: &[facts::NewLiteral]) {
        // The new literals that the fact text does not show get a note with the escape form.
        let shown = |fact: &semilla_core::Fact, literal: &str| {
            std::iter::once(fact.description.as_str())
                .chain(fact.sites.iter().map(|group| group.edit.as_str()))
                .any(|text| facts::marks(text).iter().any(|mark| mark.literal && mark.text == literal))
        };
        let quiet: Vec<String> = literals
            .iter()
            .filter(|literal| literal.chars.is_empty() && !shown(fact, &literal.text))
            .map(|literal| Self::form(&literal.text))
            .collect();
        if !quiet.is_empty() {
            let more = if quiet.len() > 5 {
                format!(", and {} more", quiet.len() - 5)
            } else {
                String::new()
            };
            let note = format!(
                "{} {}{more}",
                facts::NON_ASCII_NOTE,
                quiet.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            );
            fact.note = Some(match fact.note.take() {
                Some(old) => format!("{old}; {note}"),
                None => note,
            });
        }
    }

    fn form(text: &str) -> String {
        // Each output shows a hidden character as its escape, so such a character gets no second form.
        let plain = |text: &str| text.chars().all(|c| c.is_ascii() || semilla_core::text::is_hidden(c));

        if plain(text) {
            format!("`{}`", semilla_syntax::tree::one_line(text))
        } else {
            format!(
                "`{}` (`{}`)",
                semilla_syntax::tree::one_line(text),
                semilla_syntax::tree::one_line(&semilla_core::text::ascii_form(text).unwrap_or_default())
            )
        }
    }
    fn merge_literal(literals: &mut Vec<facts::NewLiteral>, literal: facts::NewLiteral) {
        match literals.iter_mut().find(|other| other.text == literal.text) {
            Some(other) => other
                .chars
                .extend(literal.chars.into_iter().filter(|c| !other.chars.contains(c)).collect::<Vec<_>>()),
            None => literals.push(literal),
        }
    }

    fn keep_name(names: &mut Vec<String>, name: String) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
}
