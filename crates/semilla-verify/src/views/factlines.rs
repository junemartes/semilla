//! The lines of one fact of the text report.

use semilla_core::report::Fact;
use semilla_core::{Compare, text};

use super::{
    DOC_TEST_LINES, EQUAL_SITES, Shared, THROUGH_LIMIT, body_list, fit_line, full_text_command, id_list, in_order, is_spotlight_line, shared_text,
};

/// The state of the lines of one fact: the lines under the first line, and the line of each
/// shown line before its cut.
pub(super) struct FactLines<'a> {
    fact: &'a Fact,
    shared: &'a Shared<'a>,
    names: bool,
    /// R71.1-1: the command that shows the full text, when the output has a budget.
    command: Option<String>,
    /// Docs show each changed line.
    keep: bool,
    /// The command of the fact that a cut names (R76.1-1).
    fact_command: String,
    lines: Vec<String>,
    /// The line of each shown line before its cut (R76.1-1): the compare of R71.1-2 reads it, so
    /// that two facts with numbers of a different length share an equal line.
    raws: Vec<String>,
}

impl<'a> FactLines<'a> {
    /// The first line without the mark and the number, and the state with the block lines of
    /// the fact.
    pub(super) fn new(fact: &'a Fact, shared: &'a Shared<'a>, names: bool) -> (String, Self) {
        // The origin of the fact (design 54.5): `derived` (Semilla filled it in) or `stated`.
        let origin = if fact.status.is_empty() { "derived" } else { fact.status.as_str() };
        // Design 54.7: a long text and a text with more than one line are in a block below the
        // fact line. No line of a block has a cut.
        // R71.1-1: a text over the budget shows the changed part, the sizes, and the command that
        // shows the full text. Docs show each changed line.
        let command = shared.step.map(|step| full_text_command(&fact.id, step));
        let keep = fact.category == semilla_core::Category::Docs;
        let budget = command.as_deref().map(|command| semilla_core::text::Budget {
            command: Some(command),
            keep,
        });
        let (text, blocks) = semilla_core::text::fact_layout_with(&fact.description, budget);
        // [R90.5-1] The head of an entry: the kind, the source, and the check (design 90); a record
        // of an earlier version keeps its origin. [R90.5-2] A real edit that no statement names has
        // the mark "not stated".
        // [R106.21-2] A later entry of a statement names the entry with the full check.
        let origin = fact.entry_head_in(&shared.checks).unwrap_or_else(|| origin.to_string());
        let head = format!("{origin}: {text} [{}]{}", fact.label(), fact.mark());
        let mut lines: Vec<String> = blocks.iter().map(|line| format!("        {line}")).collect();
        // [R92.5-1] The line "not stated" with the statement that states the entry (design 92).
        if let Some(line) = shared.report.and_then(|report| report.not_stated_line(fact)) {
            lines.extend(Self::state_lines(fact, &line, names));
        }
        // [R97.8-1] The template of the closure form of `#[rewrite]` (design 97), after the gate.
        if let Some(template) = fact.template.as_ref().filter(|text| !text.is_empty()) {
            lines.push(format!("      {template}"));
        }
        // [R101.6-1] The case table of a statement `#[rewrite]` (design 101).
        // [R107.5-3] A constant string shows as its string (a text of the output only).
        for case in &fact.cases {
            lines.push(format!("      {}", crate::cases::string_constants(case)));
        }
        let raws: Vec<String> = lines.clone();
        let fact_command = full_text_command(&fact.id, shared.index);
        let state = FactLines {
            fact,
            shared,
            names,
            command,
            keep,
            fact_command,
            lines,
            raws,
        };
        (head, state)
    }

    /// [R132-9] The state line of an entry. A printed statement is never cut: when the line with
    /// the statement is longer than the limit of a line (design 38.5), the statement is a line of
    /// its own below the state (the lead `to confirm it:`). The state line keeps each word of its
    /// cause: a cut can hide the reason of a pair.
    fn state_lines(fact: &Fact, line: &str, names: bool) -> Vec<String> {
        let one = format!("      {line}");
        let statement = fact.state.as_ref().map_or("", |state| state.statement.as_str());
        let confirm = format!("; to confirm it: `{statement}`");
        if names || statement.is_empty() || one.chars().count() <= super::LINE_MAX || !one.contains(&confirm) {
            return vec![one];
        }
        vec![one.replacen(&confirm, "", 1), format!("      to confirm it: `{statement}`")]
    }

    /// The lines under the first line, and the line of each before its cut.
    pub(super) fn finish(self) -> (Vec<String>, Vec<String>) {
        (self.lines, self.raws)
    }

    /// A line of a list (`cut`): the cut of design 38.5 first, then the texts over the budget
    /// (R71.1-1). The cut names the command of the fact (R76.1-1).
    fn put(&mut self, line: &str, cut: bool) {
        let shown = if cut && !self.names {
            fit_line(line, &self.fact_command)
        } else {
            line.to_string()
        };
        self.lines.push(match &self.command {
            Some(command) => semilla_core::budget::line(&shown, Some(command.as_str()), self.keep, is_spotlight_line(&shown)),
            None => shown,
        });
        self.raws.push(line.to_string());
    }

    /// The lines of the sites of each group of edits that the fact text does not name.
    pub(super) fn sites(&mut self) {
        let fact = self.fact;
        for group in fact.sites.iter().filter(|group| !fact.names_sites(group)) {
            if matches!(fact.part.as_str(), "edit" | "body") {
                // A fold of equal facts: the bodies, with the count of sites in each.
                let mut items: Vec<(String, usize)> = Vec::new();
                for site in &group.sites {
                    match items.iter_mut().find(|(item, _)| *item == site.item) {
                        Some((_, count)) => *count += 1,
                        None => items.push((site.item.clone(), 1)),
                    }
                }
                let shown: Vec<String> = items
                    .iter()
                    .take(6)
                    .map(|(item, count)| if *count > 1 { format!("{item} ({count})") } else { item.clone() })
                    .collect();
                let more = if items.len() > 6 {
                    format!(", and {} more", items.len() - 6)
                } else {
                    String::new()
                };
                self.put(&format!("      in: {}{more}", shown.join(", ")), false);
            } else {
                // The bodies of the sites (D15): a body with a site can be proved equal, so it
                // is not always in the affected bodies.
                let mut items: Vec<&str> = group.sites.iter().map(|s| s.item.as_str()).collect();
                items.dedup();
                let more = if items.len() > 4 {
                    format!(", and {} more", items.len() - 4)
                } else {
                    String::new()
                };
                items.truncate(4);
                self.put(
                    &format!(
                        "      {} site(s): {} (in {}{more})",
                        group.sites.len(),
                        semilla_core::text::flat_text(&group.edit),
                        items.join(", ")
                    ),
                    false,
                );
            }
        }
    }

    /// The lists of the bodies: the affected bodies, the equal sites, and the symbol links.
    pub(super) fn bodies(&mut self) {
        let fact = self.fact;
        if !fact.affected.is_empty() {
            // The mismatch mark (design 35.2) replaces the list name. It asks for no reason.
            // A step with no compiled check has no body list from a compare (design 50). Its list
            // comes from the syntax tree: the items with a use of the changed item or file.
            let name = if fact.mismatch() {
                semilla_core::report::MISMATCH
            } else if fact.compare == Compare::Off {
                "items with a use:"
            } else {
                "affected bodies:"
            };
            let list = self.shared.bodies(fact, self.names);
            self.put(&format!("      {name} {list}"), false);
        }
        if !fact.equal_sites.is_empty() {
            let list = body_list(&fact.equal_sites, self.names, &self.fact_command);
            self.put(&format!("      {EQUAL_SITES}{}: {list}", fact.part_mark()), false);
        }
        // The symbol links (design 44): the line asks for no reason.
        if !fact.through.is_empty() {
            let list: Vec<String> = fact
                .through
                .iter()
                .take(THROUGH_LIMIT)
                .map(|(symbol, bodies)| format!("`{symbol}` ({} {})", bodies.len(), if bodies.len() == 1 { "body" } else { "bodies" }))
                .collect();
            let more = if fact.through.len() > THROUGH_LIMIT {
                format!(", and {} more", fact.through.len() - THROUGH_LIMIT)
            } else {
                String::new()
            };
            self.put(&format!("      through: {}{more}", list.join(", ")), false);
        }
    }

    /// The branch mark (design 40.4): the line asks for no reason. With the graph of each body
    /// (design 60, C1), the `control flow:` lines replace it.
    pub(super) fn flow(&mut self) {
        let fact = self.fact;
        match self.shared.flow {
            Some(flow) => {
                // [R98.8-1] The graph part of the entry (design 98): the words of design 60 for the
                // graph changes of the entry, then the lines of the changes.
                if let Some(graph) = flow.entries.get(&fact.id) {
                    // [R101.7-1] The graph changes of the sites of a statement: the case table says
                    // how the meaning converts.
                    let see = if fact.cases.iter().any(|case| case.starts_with("case ")) && graph.changes > 0 {
                        "; see the case table"
                    } else {
                        ""
                    };
                    self.put(&format!("      {}{see}", graph.line()), true);
                }
                // Design 38.5: a long line has a cut; `status --verbose` shows the full line.
                for line in flow.facts.get(&fact.id).into_iter().flatten() {
                    self.put(&format!("      control flow: {line}"), true);
                }
                // The equivalence of the body (design 61, E1).
                for line in flow.equivalence.get(&fact.id).into_iter().flatten() {
                    self.put(&format!("      equivalence: {line}"), true);
                }
                // The changed expansions that the fact owns (design 63, R63.3-3).
                for line in flow.expansion_lines.get(&fact.id).into_iter().flatten() {
                    self.put(&format!("      expansion: {line}"), true);
                }
                // The callers that the change of the body reaches (design 61.10, A5).
                if let Some((line, _)) = flow.reaches.get(&fact.id) {
                    self.put(&format!("      reaches: {line}"), true);
                }
            }
            None => {
                if let Some(branches) = &fact.branches {
                    self.put(&format!("      branches: {branches}"), false);
                }
            }
        }
    }

    /// [R119-10] The differences of expanded code that the edits of the entry give: pass A
    /// data, also with no compiled check.
    pub(super) fn expanded(&mut self) {
        let fact = self.fact;
        for line in &fact.expanded {
            self.put(&format!("      expanded code: {line}"), true);
        }
    }

    /// The marks of the fact: the public API, `unsafe` code, the note, and a stored reason with
    /// no spotlight.
    pub(super) fn marks(&mut self) {
        let fact = self.fact;
        // A public API change (design 36.3): the line asks for no reason. The line is about the
        // compare, so a fact with no compare result (design 50) does not have it: the fact text
        // tells the API change.
        if fact.api_change() && !fact.compare.is_off() {
            self.put(&format!("      {}", semilla_core::report::API_LINE), false);
        }
        // A changed body with `unsafe` code (design 36.5): the line asks for no reason.
        if fact.unsafe_code {
            self.put(&format!("      {}", semilla_core::report::UNSAFE_LINE), false);
        }
        // The note asks for no reason (batch 5u, part A).
        if let Some(note) = &fact.note {
            self.put(&format!("      note: {note}{}", fact.part_mark()), false);
        }
        // A stored reason of a fact with no spotlight is a note (batch 5x, part E).
        if let Some(reason) = fact.reason.as_ref().filter(|_| fact.spotlight_why.is_none()) {
            self.put(
                &format!("      note: no spotlight; the agent gave a reason: {}", text::quoted(reason)),
                false,
            );
        }
    }

    /// The spotlight of the fact, and the full list of its causes.
    pub(super) fn spotlight(&mut self) {
        let (fact, shared) = (self.fact, self.shared);
        let Some(why) = &fact.spotlight_why else {
            return;
        };
        let why = shared.spotlight(fact, why);
        match &fact.reason {
            Some(reason) => self.put(
                &format!("      spotlight: {why}; {}: {}", fact.reason_label(), text::quoted(reason)),
                false,
            ),
            // [R130-18] A spotlight of Rust code takes no reason: the form of its edit (on the line
            // of its proposal) confirms it, and with no changed line it needs no answer.
            None if fact.rust_code && fact.positions.is_empty() => self.put(&format!("      ! spotlight: {why}"), false),
            None if fact.rust_code => self.put(&format!("      ! spotlight: {why}; {}", semilla_core::report::RUST_SPOTLIGHT), false),
            // Design 62: in a tag after the commit, the spotlight is an open item.
            None if shared.after_commit => self.put(&format!("      ! spotlight: {why}; {}", semilla_core::report::OPEN_SPOTLIGHT), false),
            // [R106.4-3] An open spotlight is a proposal of Semilla: no mark of a failure.
            None => self.put(
                &format!("      ! spotlight: {why}; it needs a reason: --reason '{}=…'", fact.reason_place()),
                false,
            ),
        }
        // The full list of the causes (design 37.14), one time for each shared text.
        let first = shared_text(fact.spotlight_why.as_deref().unwrap_or("")).2;
        if self.names
            && !fact.causes.is_empty()
            && shared
                .spotlights
                .get(&(first, fact.causes.join(", ")))
                .is_none_or(|ids| ids[0] == fact.id)
        {
            self.put(&format!("      each cause: {}", fact.causes.join(", ")), false);
        }
    }

    /// `diff` adds the content change of the fact (a build code change, design 28.3): a change
    /// of a file with many facts shows one time, after the last fact. Design 55.5, class 4: a
    /// doc test fact shows the changed doc lines.
    pub(super) fn content(&mut self) {
        let fact = self.fact;
        if let Some(content) = fact.content.as_deref().filter(|_| fact.build_code_change) {
            let ids = self
                .shared
                .diffs
                .get(&(fact.file.as_deref().unwrap_or(""), content))
                .map_or(&[][..], Vec::as_slice);
            if ids.last().is_none_or(|last| *last == fact.id) {
                if ids.len() > 1 {
                    self.put(
                        &format!(
                            "      diff of `{}` (one time, for {}):",
                            fact.file.as_deref().unwrap_or(""),
                            id_list(&in_order(ids))
                        ),
                        false,
                    );
                } else {
                    self.put("      diff:", false);
                }
                for line in content.lines() {
                    self.put(&format!("        {line}"), false);
                }
            }
        }
        // A code block of the docs is code: `cargo test` compiles and runs it.
        if let Some(content) = fact.content.as_deref().filter(|_| fact.part == "doc test" && !fact.build_code_change) {
            self.put(&format!("      {DOC_TEST_LINES}"), false);
            for line in content.lines() {
                self.put(&format!("        {line}"), false);
            }
        }
    }
}
