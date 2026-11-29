//! The facts of the steps as Markdown.

use std::fmt::Write as _;

use semilla_core::report::{AgentFact, Gap, StepReport, Tag};
use semilla_core::text;

use super::{
    GAP_POSITIONS_MAX, Model, capitalized, code, fact_groups, fact_items_where, fact_place, fence, in_tagged_step, md, md_fact_items, md_fact_list,
    md_with_code, no_fact_lines, sectioned,
};

/// The facts of the steps in the order of design 54.5 (48.3): the facts of the agent with
/// the check results, the places, and the facts that each one states; the items that are not
/// stated; then the facts that Semilla filled in, in groups. The text is Markdown.
pub(super) fn md_facts(out: &mut String, model: &Model, steps: &[usize], full: bool) {
    let reports: Vec<&StepReport> = model.report().steps.iter().filter(|step| steps.contains(&step.step)).collect();
    let mut facts = MdFacts {
        out,
        model,
        steps,
        full,
        reports,
    };
    let count = facts.agent_facts();
    facts.gaps(count);
    facts.tags();
    // Design 55.4: a changed line with no fact is a defect of Semilla. The review shows it.
    for line in no_fact_lines(&facts.reports) {
        let _ = writeln!(facts.out, "{}\n", md_with_code(&line));
    }
    facts.derived_facts();
    facts.comments();
    // Design 54.7: the note of the child mark, one time in the report.
    if facts.out.contains(text::CHILD_MARK) && !facts.out.contains(text::CHILD_NOTE) {
        let _ = writeln!(facts.out, "Note: {}\n", text::CHILD_NOTE);
    }
}

/// The output and the steps of the Markdown facts.
struct MdFacts<'o, 'm> {
    out: &'o mut String,
    model: &'m Model<'m>,
    steps: &'m [usize],
    full: bool,
    reports: Vec<&'m StepReport>,
}

impl MdFacts<'_, '_> {
    /// The list of the facts of the agent. Gives the count of the facts of the agent.
    fn agent_facts(&mut self) -> usize {
        let count: usize = self.reports.iter().map(|step| step.agent_facts.len()).sum();
        if count == 0 {
            return count;
        }
        let _ = writeln!(self.out, "#### Facts of the agent ({count})\n");
        let _ = writeln!(self.out, "{}.\n", md(semilla_core::report::AGENT_FACTS_NOTE));
        let reports = self.reports.clone();
        for step in reports {
            for (index, agent) in step.agent_facts.iter().enumerate() {
                self.agent_fact(step, index, agent);
            }
        }
        self.out.push('\n');
        count
    }

    /// The list item of one fact of the agent, with the derived facts below it.
    fn agent_fact(&mut self, step: &StepReport, index: usize, agent: &AgentFact) {
        let out = &mut *self.out;
        let _ = writeln!(
            out,
            "- step {}: {} {}",
            step.step,
            if agent.holds { "✓" } else { "✗" },
            md_with_code(&agent.line())
        );
        for line in agent.lines() {
            let _ = writeln!(out, "  - {}", md_with_code(&line));
        }
        // Design 55.3: in a step with tags, each fact shows in the group of its tag.
        if !step.tags.is_empty() {
            if !agent.facts.is_empty() {
                let _ = writeln!(out, "  - facts, in the groups of the tags below: {}", agent.facts.join(", "));
            }
            return;
        }
        // [R92.8-1] The entries are in the sections of the one list: the fact names them.
        if sectioned(&[step]) {
            if !agent.facts.is_empty() {
                let _ = writeln!(out, "  - entries, in the list below: {}", agent.facts.join(", "));
            }
            return;
        }
        let model = self.model;
        let below = fact_items_where(model, Some(&[step.step]), self.full, Some(false), &|view| {
            fact_place(model, view) == Ok(index)
        });
        md_fact_items(out, &below, "  ");
    }

    /// [R92.5-1] The entries have the line "not stated": the separate list is only for a record
    /// of an earlier version.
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
            let _ = writeln!(out, "#### Not stated ({items})\n");
            let _ = writeln!(out, "{}\n", md(&semilla_core::report::gap_count_line(items, places).unwrap_or_default()));
            for (step, gap) in reports
                .iter()
                .filter(|step| !sectioned(&[**step]))
                .flat_map(|step| step.gaps.iter().map(move |gap| (step, gap)))
            {
                gap_line(out, step, gap);
            }
            out.push('\n');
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
            let _ = writeln!(out, "{}\n", md(&line));
        } else if count > 0 {
            // Design 54.14: a change set with a fact of the agent always has the count line.
            let _ = writeln!(out, "{}\n", md(semilla_core::report::NO_GAP_LINE));
        }
    }

    /// Design 55.3: the facts of a step with tags, in the groups of the tags, in the order of
    /// the agent. Then the facts of the step that are in no tag. A tag is not a fact.
    fn tags(&mut self) {
        let tags: usize = self.reports.iter().map(|step| step.tags.len()).sum();
        if tags == 0 {
            return;
        }
        let _ = writeln!(self.out, "#### Tags of the agent ({tags})\n");
        let _ = writeln!(
            self.out,
            "A tag is a name of the agent for a part of a step. It is not a fact, and Semilla does not check the name.\n"
        );
        let reports = self.reports.clone();
        for step in reports.into_iter().filter(|step| !step.tags.is_empty()) {
            self.step_tags(step);
        }
    }

    /// The groups of the tags of one step, the facts in no tag, and the facts with no position.
    fn step_tags(&mut self, step: &StepReport) {
        for (index, tag) in step.tags.iter().enumerate() {
            self.tag(step, index, tag);
        }
        let (out, model, full) = (&mut *self.out, self.model, self.full);
        let outside = step.not_in_a_tag();
        if !outside.is_empty() {
            let _ = writeln!(
                out,
                "Step {}, not in a tag: {}; {} changed line(s):\n",
                step.step,
                step.count_text(&outside),
                step.line_count(&outside)
            );
            let facts = fact_items_where(model, Some(&[step.step]), full, Some(false), &|view| outside.contains(&view.fact.id));
            md_fact_list(out, &facts);
        }
        // Design 55.3, rule 6: a fact with no position is not a part of the count above.
        let unplaced = step.no_position();
        if !unplaced.is_empty() {
            let _ = writeln!(
                out,
                "Step {}, facts with no position (a tag selects changed lines; these facts have none): {}:\n",
                step.step,
                step.count_text(&unplaced)
            );
            let facts = fact_items_where(model, Some(&[step.step]), full, Some(false), &|view| unplaced.contains(&view.fact.id));
            md_fact_list(out, &facts);
        }
    }

    /// The group of one tag: its head, its facts, and its notes.
    fn tag(&mut self, step: &StepReport, index: usize, tag: &Tag) {
        let (out, model) = (&mut *self.out, self.model);
        let _ = writeln!(out, "Step {}, {}:\n", step.step, md_with_code(&step.tag_head(tag)));
        let group = semilla_core::report::TagGroup::Tag(index);
        let facts = fact_items_where(model, Some(&[step.step]), self.full, Some(false), &|view| {
            step.tag_group(&view.fact) == group
        });
        md_fact_items(out, &facts, "");
        for (ids, place) in step
            .shown_in_other_tag(index)
            .iter()
            .zip(["above", "below"])
            .filter(|(ids, _)| !ids.is_empty())
        {
            let _ = writeln!(out, "- also in this tag, shown in a tag {place}: {}", ids.join(", "));
        }
        // Design 55.3, rule 5: a fact that is in the tag in part, with its other lines.
        for note in &tag.notes {
            let _ = writeln!(out, "- {}", md_with_code(note));
        }
        out.push('\n');
    }

    /// The facts that Semilla filled in, in groups, with the coverage line of each step.
    fn derived_facts(&mut self) {
        let (model, steps, full) = (self.model, self.steps, self.full);
        let total = fact_items_where(model, Some(steps), full, Some(false), &|view| {
            fact_place(model, view).is_err() && !in_tagged_step(model, view)
        })
        .len();
        let (groups, title) = fact_groups(&self.reports);
        if total > 0 {
            let _ = writeln!(self.out, "#### {title} ({total})\n");
            self.coverage_lines();
        }
        // [R98.4-1] The graph changes of a body with no entry are lines of the section "compiled
        // code that changes with no edit" (design 98).
        let no_entry: Vec<(usize, &semilla_core::report::NoEntryGraph)> = self
            .reports
            .iter()
            .filter(|step| step.tags.is_empty())
            .flat_map(|step| step.flow.iter().flat_map(|flow| flow.no_entry.iter()).map(|body| (step.step, body)))
            .collect();
        let out = &mut *self.out;
        for (group, name) in groups.iter().enumerate() {
            let facts = fact_items_where(model, Some(steps), full, Some(false), &|view| {
                fact_place(model, view) == Err(group) && !in_tagged_step(model, view)
            });
            let alone = sectioned(&self.reports) && *name == semilla_core::report::NO_EDIT_SECTION && !no_entry.is_empty();
            if facts.is_empty() && !alone {
                continue;
            }
            if sectioned(&self.reports) {
                let _ = writeln!(out, "{} ({}):\n", capitalized(name), facts.len());
            } else {
                let _ = writeln!(out, "Filled in by Semilla, {name} ({}):\n", facts.len());
            }
            md_fact_list(out, &facts);
            if alone {
                for (step, body) in &no_entry {
                    let _ = writeln!(out, "- step {step}: {}", md_with_code(&body.line()));
                }
                out.push('\n');
            }
        }
    }

    /// [R92.8-1] The coverage line of the map of each step (R90.5-3).
    fn coverage_lines(&mut self) {
        for step in self.reports.iter().filter(|step| sectioned(&[**step]) && step.tags.is_empty()) {
            if let Some(map) = &step.ast {
                // [R102.8-1] The one count of design 102, then the counts of the map.
                let line = if step.has_states() {
                    format!(
                        "{}; {}",
                        semilla_core::explain::coverage_line(step, &semilla_core::explain::explain(step)),
                        semilla_core::report::map_node_line(map, &step.facts, step.flow.as_ref())
                    )
                } else {
                    semilla_core::report::map_coverage_line(map, &step.facts, step.flow.as_ref())
                };
                let _ = writeln!(self.out, "Step {}: {}\n", step.step, md(&line));
            }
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
        let _ = writeln!(out, "#### Comments of the changed items ({})\n", comments.len());
        if let Some(line) = semilla_core::report::comment_count_line(reports.iter().map(|step| step.comments_no_edit()).sum()) {
            let _ = writeln!(out, "{}. {}\n", md(&line), md(semilla_core::report::COMMENT_NOTE));
        }
        for (step, fact, comment) in comments {
            // R71.1-1: a comment text over the budget shows its first lines and the command.
            let (head, body) = comment.head_and_text(Some(&semilla_core::budget::full_text_command(&fact.id, step)));
            let _ = writeln!(out, "- step {step}, with {}: {}", fact.id, md_with_code(&head));
            if comment.shows_text() && !body.is_empty() {
                out.push('\n');
                out.push_str(&fence("rust", &body, "  "));
            }
        }
        out.push('\n');
    }
}

/// The list item of one change that no statement states.
fn gap_line(out: &mut String, step: &StepReport, gap: &Gap) {
    let tags = step.tags_of(&gap.facts).map_or_default(|tags| format!("; {}", md_with_code(&tags)));
    // The lines of the edits (design 55.2), if the list is short.
    let positions = step.positions_of(&gap.facts);
    let lines = if positions.is_empty() || positions.len() > GAP_POSITIONS_MAX {
        String::new()
    } else {
        format!("; lines: {}", md(&semilla_core::Position::list(&positions)))
    };
    let _ = writeln!(
        out,
        "- step {}: {}; in: {}{lines}{tags}",
        step.step,
        md_with_code(&gap.line()),
        gap.items.iter().map(|item| code(item)).collect::<Vec<_>>().join(", ")
    );
}
