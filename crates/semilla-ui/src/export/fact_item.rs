//! The fact items of the text report: one line and an optional diff block for each fact.

use std::fmt::Write as _;

use semilla_core::report::FlowReport;
use semilla_core::text;

use super::{Model, without_equal_diffs};
use crate::summary::FactView;

/// The fact items of [`super::fact_items`] that `keep` selects.
pub(super) fn fact_items_where(
    model: &Model,
    steps: Option<&[usize]>,
    full: bool,
    code: Option<bool>,
    keep: &impl Fn(&FactView) -> bool,
) -> Vec<(String, Option<String>)> {
    let mut views: Vec<&FactView> = model
        .summary
        .facts
        .iter()
        .filter(|view| steps.is_none_or(|steps| steps.contains(&view.step)))
        .filter(|view| code.is_none_or(|code| code == view.fact.build_code_change))
        .filter(|view| keep(view))
        .collect();
    // Design 38.9: the order of the text output (a stable sort: the order of the numbers stays
    // inside one place).
    views.sort_by_key(|view| view.fact.text_rank());
    // [R106.21-2] In each step, a later entry of a statement names the entry with the full check.
    let steps: std::collections::BTreeSet<usize> = views.iter().map(|view| view.step).collect();
    let checks: Checks<'_> = steps
        .into_iter()
        .map(|step| {
            let facts = views.iter().filter(|view| view.step == step).map(|view| &view.fact);
            (step, semilla_core::report::Fact::same_checks(facts))
        })
        .collect();
    let checks = &checks;
    let items: Vec<(usize, &str, String, Option<String>)> = views.iter().map(|view| FactItem { model, view, full, checks }.item()).collect();
    without_equal_diffs(items)
}

/// For each step, the id of the entry with the full check, by the id of each later entry.
type Checks<'a> = std::collections::BTreeMap<usize, std::collections::BTreeMap<&'a str, &'a str>>;

/// The item of one fact in the text report.
struct FactItem<'m, 'v, 'c> {
    model: &'m Model<'m>,
    view: &'v FactView,
    full: bool,
    /// [R106.21-2] For each step, the entry with the full check of each later entry.
    checks: &'c Checks<'v>,
}

impl<'v> FactItem<'_, 'v, '_> {
    /// The step, the fact id, the fact line, and the diff block of the fact.
    fn item(&self) -> (usize, &'v str, String, Option<String>) {
        let (view, fact) = (self.view, &self.view.fact);
        // [R92.5-1] The line "not stated" of an entry, with the statement that states it.
        let open = self
            .model
            .report()
            .steps
            .iter()
            .find(|step| step.step == view.step)
            .and_then(|step| step.not_stated_line(fact))
            .map_or_default(|line| format!(" · {line}"));
        let (mut text, blocks) = self.head();
        self.push_sites(&mut text);
        self.push_bodies(&mut text);
        // The branch mark (design 40.4). With the graph data of the step (design 60, C1),
        // the lines `control flow:` of the fact replace it, at the end of the item.
        let flow = self
            .model
            .report()
            .steps
            .iter()
            .find(|step| step.step == view.step)
            .and_then(|step| step.flow.as_ref());
        self.push_marks(&mut text, flow.is_none());
        self.push_flow(&mut text, flow);
        // [R92.5-1] The line "not stated" is the last part of the item.
        text.push_str(&open.replacen(" · ", "; ", 1));
        let diff = if self.full {
            fact.content.clone()
        } else {
            self.model
                .fact_diff(view)
                .or_else(|| fact.content.clone().filter(|_| fact.build_code_change))
        };
        // The blocks of the fact text have the full text of each side: no second diff.
        (
            view.step,
            fact.id.as_str(),
            text,
            if blocks.is_empty() { diff } else { Some(blocks.join("\n")) },
        )
    }

    /// The start of the fact line (the step, the id, the origin, the text, the label, and the
    /// mark), and the blocks of a long text.
    fn head(&self) -> (String, Vec<String>) {
        let (view, fact) = (self.view, &self.view.fact);
        // The origin of the fact (design 54.5): `derived` or `stated`.
        let origin = if fact.status.is_empty() { "derived" } else { fact.status.as_str() };
        // [R90.5-1] The head of an entry of the map of the diff (design 90).
        let origin = self
            .checks
            .get(&view.step)
            .and_then(|first| fact.entry_head_in(first))
            .unwrap_or_else(|| origin.to_string());
        // Design 54.7: a long text and a text with more than one line are in a block
        // below the fact line.
        // R71.1-1: a text over the budget shows the changed part, the sizes, and the command.
        let command = semilla_core::budget::full_text_command(&fact.id, view.step);
        let budget = text::Budget {
            command: Some(&command),
            keep: fact.category == semilla_core::Category::Docs,
        };
        let (line, blocks) = text::fact_layout_with(&fact.description, Some(budget));
        let text = format!("step {}: {} {origin}: {line} [{}]{}", view.step, fact.id, fact.label(), fact.mark());
        (text, blocks)
    }

    /// The site groups that the fact text does not name.
    fn push_sites(&self, text: &mut String) {
        let fact = &self.view.fact;
        for group in fact.sites.iter().filter(|group| !fact.names_sites(group)) {
            let anchors = group.sites.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join(", ");
            // A folded fact has the count and the text in its description: only the anchors
            // follow (batch 5x, part E).
            if fact.folds(group) {
                let _ = write!(text, " (at {anchors})");
            } else {
                let _ = write!(text, "; {} site(s): {} ({anchors})", group.sites.len(), text::flat_text(&group.edit));
            }
        }
    }

    /// The short report shows the count and the scope of a long list (batch 5x, part E).
    /// The full report has each body (brief 5h, C6).
    fn list(&self, bodies: &[String]) -> String {
        if self.full || bodies.len() <= semilla_core::report::LIST_LIMIT {
            format!(": {}", bodies.iter().map(|b| format!("`{b}`")).collect::<Vec<_>>().join(", "))
        } else {
            format!(" of {} (the names: `--full`)", semilla_core::report::list_scope(bodies))
        }
    }

    /// The mismatch mark or the affected bodies, the other edits, and the equal sites.
    fn push_bodies(&self, text: &mut String) {
        let fact = &self.view.fact;
        // Design 35.2: the mismatch mark. The text of the change gives no cause for
        // different compiled code.
        if fact.mismatch() {
            let _ = write!(
                text,
                "; {}{}",
                semilla_core::report::MISMATCH.trim_end_matches(':'),
                if fact.affected.is_empty() {
                    String::new()
                } else {
                    self.list(&fact.affected)
                }
            );
        } else if !fact.affected.is_empty() {
            let _ = write!(
                text,
                "; {} affected bod{}{}",
                fact.affected.len(),
                if fact.affected.len() == 1 { "y" } else { "ies" },
                self.list(&fact.affected)
            );
        }
        // Two or more edits in one body (design 36.5).
        text.push_str(&fact.other_edits_text());
        if !fact.equal_sites.is_empty() {
            let count = if self.full || fact.equal_sites.len() <= semilla_core::report::LIST_LIMIT {
                String::new()
            } else {
                format!("{} ", fact.equal_sites.len())
            };
            let _ = write!(
                text,
                "; {count}{}{}{}",
                semilla_core::report::EQUAL_SITES,
                fact.part_mark(),
                self.list(&fact.equal_sites)
            );
        }
    }

    /// The branch mark (only with no graph data), the public API line, the `unsafe` line, the
    /// note, the reason, and the spotlight.
    fn push_marks(&self, text: &mut String, no_flow: bool) {
        let fact = &self.view.fact;
        if no_flow && let Some(branches) = &fact.branches {
            let _ = write!(text, "; branches: {branches}");
        }
        // A public API change (design 36.3). No line for a fact with no compare (design 50).
        if fact.api_change() && !fact.compare.is_off() {
            let _ = write!(text, "; {}", semilla_core::report::API_LINE);
        }
        // A changed body with `unsafe` code (design 36.5).
        if fact.unsafe_code {
            let _ = write!(text, "; {}", semilla_core::report::UNSAFE_LINE);
        }
        if let Some(note) = &fact.note {
            let _ = write!(text, "; note: {note}{}", fact.part_mark());
        }
        // A stored reason of a fact with no spotlight is a note (batch 5x, part E).
        if let Some(reason) = fact.reason.as_deref().filter(|_| fact.spotlight_why.is_none()) {
            let _ = write!(text, "; note: no spotlight; the agent gave a reason: {}", text::quoted(reason));
        }
        if let Some(why) = &fact.spotlight_why {
            let _ = write!(
                text,
                "; spotlight: {why}; {}: {}",
                fact.reason_label(),
                fact.reason.as_deref().map_or_else(|| "MISSING".into(), text::quoted)
            );
        }
    }

    /// The parts of the fact from the graph data of the step.
    fn push_flow(&self, text: &mut String, flow: Option<&FlowReport>) {
        let fact = &self.view.fact;
        // [R98.8-1] The graph part of the entry (design 98), then the lines of its changes.
        if let Some(graph) = flow.and_then(|flow| flow.entries.get(&fact.id)) {
            let _ = write!(text, "; {}", graph.line());
        }
        for line in flow.and_then(|flow| flow.facts.get(&fact.id)).into_iter().flatten() {
            let _ = write!(text, "; control flow: {line}");
        }
        for line in flow.and_then(|flow| flow.equivalence.get(&fact.id)).into_iter().flatten() {
            let _ = write!(text, "; equivalence: {line}");
        }
        // The changed expansions that the fact owns (design 63); the section "Macro
        // expansions" has the diff of each one.
        for line in flow.and_then(|flow| flow.expansion_lines.get(&fact.id)).into_iter().flatten() {
            let _ = write!(text, "; expansion: {line}");
        }
        // The callers that the change reaches (design 61.10, A5); the section "Reached
        // callers" has the links.
        if let Some((line, _)) = flow.and_then(|flow| flow.reaches.get(&fact.id)) {
            let _ = write!(text, "; reaches: {line}");
        }
    }
}
