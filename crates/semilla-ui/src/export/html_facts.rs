//! The facts of the steps as HTML.

use std::fmt::Write as _;

use semilla_core::report::{AgentFact, StepReport};

use super::{Model, capitalized, esc, esc_block, fact_groups, fact_items_where, fact_place, html_fact_list, no_fact_lines, sectioned};

/// The facts of the steps in the order of design 54.5, as HTML (see [`super::md_facts`]).
pub(super) fn html_facts(out: &mut String, model: &Model, steps: &[usize]) {
    let reports: Vec<&StepReport> = model.report().steps.iter().filter(|step| steps.contains(&step.step)).collect();
    let mut facts = HtmlFacts { out, model, steps, reports };
    let count = facts.agent_facts();
    facts.gaps(count);
    facts.tags();
    // Design 55.4: a changed line with no fact is a defect of Semilla.
    for line in no_fact_lines(&facts.reports) {
        let _ = writeln!(facts.out, "<p class=\"warn\">{}</p>", esc(&line));
    }
    facts.derived_facts();
    facts.comments();
}

/// The output and the steps of the HTML facts.
struct HtmlFacts<'o, 'm> {
    out: &'o mut String,
    model: &'m Model<'m>,
    steps: &'m [usize],
    reports: Vec<&'m StepReport>,
}

impl HtmlFacts<'_, '_> {
    /// The list of the facts of the agent. Gives the count of the facts of the agent.
    fn agent_facts(&mut self) -> usize {
        let count: usize = self.reports.iter().map(|step| step.agent_facts.len()).sum();
        if count == 0 {
            return count;
        }
        let _ = writeln!(
            self.out,
            "<h4>Facts of the agent ({count})</h4>\n<p class=\"muted\">{}.</p>\n<ul class=\"agent-facts\">",
            esc(semilla_core::report::AGENT_FACTS_NOTE)
        );
        let reports = self.reports.clone();
        for step in reports {
            for (index, agent) in step.agent_facts.iter().enumerate() {
                self.agent_fact(step, index, agent);
            }
        }
        self.out.push_str("</ul>\n");
        count
    }

    /// The list item of one fact of the agent, with the derived facts below it.
    fn agent_fact(&mut self, step: &StepReport, index: usize, agent: &AgentFact) {
        let out = &mut *self.out;
        let _ = write!(
            out,
            "<li>step {}: {} {}",
            step.step,
            if agent.holds { "✓" } else { "✗" },
            esc(&agent.line())
        );
        for line in agent.lines() {
            let _ = write!(out, "<br>{}", esc(&line));
        }
        // [R92.8-1] The entries are in the sections of the one list: the fact names them.
        if sectioned(&[step]) {
            if !agent.facts.is_empty() {
                let _ = write!(out, "<br>entries, in the list below: {}", esc(&agent.facts.join(", ")));
            }
            out.push_str("</li>\n");
            return;
        }
        let model = self.model;
        let below = fact_items_where(model, Some(&[step.step]), true, Some(false), &|view| fact_place(model, view) == Ok(index));
        if !below.is_empty() {
            html_fact_list(out, &below);
        }
        out.push_str("</li>\n");
    }

    /// The list of the changes that no statement states, or its count line.
    fn gaps(&mut self, count: usize) {
        let (out, reports) = (&mut *self.out, &self.reports);
        let gaps: usize = reports.iter().filter(|step| !sectioned(&[**step])).map(|step| step.gaps.len()).sum();
        if gaps > 0 {
            let items: usize = reports
                .iter()
                .filter(|step| !sectioned(&[**step]))
                .map(|step| step.gap_items().len())
                .sum();
            let places: usize = reports
                .iter()
                .filter(|step| !sectioned(&[**step]))
                .flat_map(|step| &step.gaps)
                .map(|gap| gap.places.len())
                .sum();
            let _ = writeln!(
                out,
                "<h4>Not stated ({items})</h4>\n<p class=\"muted\">{}</p>\n<ul class=\"gaps\">",
                esc(&semilla_core::report::gap_count_line(items, places).unwrap_or_default())
            );
            for (step, gap) in reports
                .iter()
                .filter(|step| !sectioned(&[**step]))
                .flat_map(|step| step.gaps.iter().map(move |gap| (step, gap)))
            {
                let _ = writeln!(
                    out,
                    "<li>step {}: {}; in: {}</li>",
                    step.step,
                    esc(&gap.line()),
                    esc(&gap.items.join(", "))
                );
            }
            out.push_str("</ul>\n");
        } else if let Some(line) = reports
            .iter()
            .any(|step| sectioned(&[*step]) && !step.gaps.is_empty())
            .then(|| {
                semilla_core::report::gap_count_line(
                    reports.iter().map(|step| step.gap_items().len()).sum(),
                    reports.iter().flat_map(|step| &step.gaps).map(|gap| gap.places.len()).sum(),
                )
            })
            .flatten()
        {
            // [R92.5-1] The count line stays; each line of the list is below its entries.
            let _ = writeln!(out, "<p class=\"muted\">{}</p>", esc(&line));
        } else if count > 0 {
            let _ = writeln!(out, "<p class=\"muted\">{}</p>", esc(semilla_core::report::NO_GAP_LINE));
        }
    }

    /// Design 55.3, the smallest change of the local UI: one line for each tag, with its
    /// counts and the numbers of its facts. The lists of the facts stay as they are.
    fn tags(&mut self) {
        let (out, reports) = (&mut *self.out, &self.reports);
        let tags: usize = reports.iter().map(|step| step.tags.len()).sum();
        if tags == 0 {
            return;
        }
        let _ = writeln!(
            out,
            "<h4>Tags of the agent ({tags})</h4>\n<p class=\"muted\">A tag is a name of the agent for a part of a step. It is not a fact.</p>\n<ul class=\"tags\">"
        );
        for (step, tag) in reports.iter().flat_map(|step| step.tags.iter().map(move |tag| (step, tag))) {
            let _ = writeln!(
                out,
                "<li>step {}: {}; facts: {}</li>",
                step.step,
                esc(&step.tag_head(tag)),
                esc(&tag.facts.iter().chain(&tag.partial).cloned().collect::<Vec<_>>().join(", "))
            );
        }
        out.push_str("</ul>\n");
    }

    /// The derived facts that no fact of the agent holds, in their groups.
    fn derived_facts(&mut self) {
        let (model, steps) = (self.model, self.steps);
        let total = fact_items_where(model, Some(steps), true, Some(false), &|view| fact_place(model, view).is_err()).len();
        let (groups, title) = fact_groups(&self.reports);
        if total > 0 {
            let _ = writeln!(self.out, "<h4>{title} ({total})</h4>");
        }
        for (group, name) in groups.iter().enumerate() {
            let facts = fact_items_where(model, Some(steps), true, Some(false), &|view| fact_place(model, view) == Err(group));
            if facts.is_empty() {
                continue;
            }
            if sectioned(&self.reports) {
                let _ = writeln!(self.out, "<p class=\"muted\">{} ({}):</p>", esc(&capitalized(name)), facts.len());
            } else {
                let _ = writeln!(self.out, "<p class=\"muted\">Filled in by Semilla, {name} ({}):</p>", facts.len());
            }
            html_fact_list(self.out, &facts);
        }
    }

    /// Design 58.9: the comments of the changed items, each one with its first fact.
    fn comments(&mut self) {
        let (out, reports) = (&mut *self.out, &self.reports);
        let comments: Vec<(usize, &semilla_core::Fact, &semilla_core::RelatedComment)> = reports
            .iter()
            .flat_map(|step| step.comment_list().into_iter().map(|(fact, comment)| (step.step, fact, comment)))
            .collect();
        if comments.is_empty() {
            return;
        }
        let _ = writeln!(out, "<h4>Comments of the changed items ({})</h4>", comments.len());
        if let Some(line) = semilla_core::report::comment_count_line(reports.iter().map(|step| step.comments_no_edit()).sum()) {
            let _ = writeln!(out, "<p class=\"muted\">{}. {}</p>", esc(&line), esc(semilla_core::report::COMMENT_NOTE));
        }
        out.push_str("<ul class=\"derived-facts\">\n");
        for (step, fact, comment) in comments {
            let (head, body) = comment.head_and_text(Some(&semilla_core::budget::full_text_command(&fact.id, step)));
            let _ = write!(out, "<li>step {step}, with {}: {}", fact.id, esc(&head));
            if comment.shows_text() && !body.is_empty() {
                let _ = write!(out, "<pre class=\"diff\">{}</pre>", esc_block(&body));
            }
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n");
    }
}
