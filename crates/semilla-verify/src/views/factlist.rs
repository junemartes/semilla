//! The facts of one step of the text report (design 37.13 to 37.18).

use std::collections::BTreeMap;

use semilla_core::report::{Fact, TagGroup};
use semilla_core::{StepReport, text};

use super::{
    Block, SAME_LINE_AS, SHARE_MIN, Shared, command_key, entry_item, fact_lines, fit_line, full_text_command, id_list, in_order, is_spotlight_line,
    is_state_line, rank, spotlight_runs,
};

/// One fact line of the output: one fact, or equal facts with the count, the numbers, and the
/// places.
struct Line<'a> {
    ids: Vec<&'a str>,
    places: Vec<String>,
    rank: u8,
    head: String,
    lines: Vec<String>,
    /// The full texts (design 38.1): facts with a different content stay apart.
    content: Option<&'a str>,
    /// The fact of the agent that the facts are below. Facts below two facts stay apart.
    agent: Option<usize>,
    place: Result<usize, usize>,
    /// The first tag of the facts (design 55.3). Facts of different tags stay apart.
    tag: TagGroup,
    /// The positions of the facts (design 55.2).
    positions: Vec<semilla_core::Position>,
    /// The head and the lines with the full-text command of the fact as a mark, for the
    /// compare of two facts (`command_key`).
    keys: Vec<String>,
    /// Each line before its cut (R76.1-1), for the lines shown one time (R71.1-2).
    raws: Vec<String>,
}

/// The state of the fact list of one step.
pub(super) struct FactList<'s> {
    step: &'s StepReport,
    names: bool,
    full: bool,
    /// The facts in the order of [`rank`], grouped by place.
    order: Vec<&'s Fact>,
    /// Design 38.4: for each fact of a run with an equal spotlight line, the run.
    runs: Vec<Option<(usize, usize)>>,
    shown: Vec<Line<'s>>,
    /// The build code section (it comes before the claims).
    first: String,
}

impl<'s> FactList<'s> {
    /// The place of a fact: below the fact of the agent that states it, or in a group.
    /// [R90.5-1] An entry of the map has its section in the one list (design 90), grouped by
    /// item. A record of an earlier version keeps the groups of today.
    fn place_of(step: &StepReport, fact: &Fact) -> Result<usize, usize> {
        match (fact.section(), step.agent_facts.iter().position(|agent| agent.facts.contains(&fact.id))) {
            (Some(section), _) => Err(section),
            (None, Some(agent)) => Ok(agent),
            (None, None) => Err(fact.filled_group()),
        }
    }

    /// The order of the facts and the runs of equal spotlight lines.
    pub(super) fn new(step: &'s StepReport, names: bool, full: bool) -> Self {
        // A step with tags has the same order in each tag (property 4 of the case set: a tag
        // changes no fact line).
        let mut order: Vec<&Fact> = step.facts.iter().collect();
        order.sort_by_key(|fact| {
            (
                Self::place_of(step, fact).err().unwrap_or(0),
                fact.section().map(|_| entry_item(fact)),
                rank(fact),
            )
        });
        // Design 38.4: a spotlight line that is equal for a run of facts shows one time, after the
        // last fact of the run, with the fact numbers. The texts of such a run do not share.
        let runs = spotlight_runs(&order, names, &|fact| Self::place_of(step, fact));
        FactList {
            step,
            names,
            full,
            order,
            runs,
            shown: Vec::new(),
            first: String::new(),
        }
    }

    /// The texts that the report prints one time for the facts that are in no run.
    pub(super) fn shared(&self) -> Shared<'s> {
        let step = self.step;
        let alone: Vec<&Fact> = self
            .order
            .iter()
            .enumerate()
            .filter(|(index, _)| self.runs[*index].is_none())
            .map(|(_, fact)| *fact)
            .collect();
        let mut shared = Shared::new(&alone, self.names, step.step);
        shared.flow = step.flow.as_ref();
        shared.report = Some(step);
        shared.after_commit = step.after_commit;
        shared.step = (!self.full).then_some(step.step);
        shared
    }

    /// Design 28.3: the build code changes of the step come first, with the diff. The manifest
    /// facts of the change are with the other manifest facts: one line names them here.
    pub(super) fn build_code(&mut self) {
        if !self.step.facts.iter().any(|fact| fact.build_code_change) {
            return;
        }
        text::put_line(&mut self.first, &format!("  ! {}", semilla_core::report::BUILD_CODE_SECTION));
        let mut files: Vec<(&str, Vec<&str>)> = Vec::new();
        for fact in self.order.iter().filter(|fact| fact.build_code_change && rank(fact) != 0) {
            let file = fact.file.as_deref().unwrap_or("");
            match files.iter_mut().find(|(name, _)| *name == file) {
                Some((_, ids)) => ids.push(&fact.id),
                None => files.push((file, vec![&fact.id])),
            }
        }
        for (file, ids) in files {
            text::put_line(
                &mut self.first,
                &format!(
                    "      `{file}`: the manifest facts {} below, with the diff of the file",
                    id_list(&in_order(&ids))
                ),
            );
        }
    }

    /// The fact lines: facts with the same text, the same category, the same compare result,
    /// and the same lines below are one line.
    pub(super) fn merge(&mut self, shared: &Shared<'s>) {
        let (step, names) = (self.step, self.names);
        for (index, fact) in self.order.iter().enumerate() {
            let fact = *fact;
            let (head, mut lines, mut raws) = fact_lines(fact, shared, names);
            // R76.1-1 (design 38.1): the merge compares the full lines of the two facts (each list in
            // full, no cut), with the full-text command of the fact as a mark: a cut or a count of a
            // list never makes two different facts look equal, and the command does not keep two
            // equal facts apart.
            let (_, mut full_lines, _) = if names {
                (String::new(), lines.clone(), Vec::new())
            } else {
                fact_lines(fact, shared, true)
            };
            if let Some((start, end)) = self.runs[index] {
                let ids: Vec<&str> = self.order[start..=end].iter().map(|fact| fact.id.as_str()).collect();
                if index == end {
                    for lines in [&mut lines, &mut raws, &mut full_lines] {
                        for line in lines.iter_mut().filter(|line| is_spotlight_line(line)) {
                            *line = line.replacen("spotlight: ", &format!("spotlight of {}: ", id_list(&ids)), 1);
                        }
                    }
                } else {
                    let keep = |line: &String| !is_spotlight_line(line) && !line.starts_with("      each cause: ");
                    let kept: Vec<bool> = raws.iter().map(keep).collect();
                    let mut at = kept.iter();
                    lines.retain(|_| *at.next().unwrap_or(&true));
                    raws.retain(keep);
                    full_lines.retain(keep);
                }
            }
            let place = fact
                .at
                .as_ref()
                .map(std::string::ToString::to_string)
                .or_else(|| fact.file.clone())
                .unwrap_or_else(|| fact.part.clone());
            let agent = Self::place_of(step, fact).ok();
            // Design 55.3: the group of a fact in a step with tags is its first tag.
            let tag = step.tag_group(fact);
            let own = full_text_command(&fact.id, step.step);
            let keys: Vec<String> = std::iter::once(&head)
                .chain(full_lines.iter())
                .map(|text| command_key(text, &own))
                .collect();
            match self.shown.iter_mut().find(|line| {
                line.rank == rank(fact) && line.keys == keys && line.content == fact.content.as_deref() && line.agent == agent && line.tag == tag
            }) {
                Some(line) => {
                    line.ids.push(&fact.id);
                    line.places.push(place);
                    line.positions.extend(fact.positions.iter().cloned());
                }
                None => self.shown.push(Line {
                    ids: vec![&fact.id],
                    places: vec![place],
                    rank: rank(fact),
                    head,
                    lines,
                    content: fact.content.as_deref(),
                    agent,
                    place: Self::place_of(step, fact),
                    tag,
                    positions: fact.positions.clone(),
                    keys,
                    raws,
                }),
            }
        }
    }

    /// The order of the output: the build code section, the facts below each fact of the agent,
    /// then the groups (in a step with tags: the tags).
    pub(super) fn output(&self) -> Vec<usize> {
        let tagged = !self.step.tags.is_empty();
        let output_key = |line: &Line| match (line.rank, tagged, line.tag, line.place) {
            (0, ..) => (0, 0),
            (_, true, TagGroup::Tag(tag), _) => (1, tag),
            (_, true, TagGroup::Outside, _) => (2, 0),
            (_, true, TagGroup::NoPosition, _) => (3, 0),
            (_, false, _, Ok(agent)) => (1, agent),
            (_, false, _, Err(group)) => (2, group),
        };
        let mut output: Vec<usize> = (0..self.shown.len()).collect();
        output.sort_by_key(|index| output_key(&self.shown[*index]));
        output
    }

    /// R71.1-2: a line below a fact (not a line of a block, not a spotlight line, at least
    /// `SHARE_MIN` characters) that two fact lines or more have shows one time, at the first
    /// fact line in the order of the output, with the numbers of the other facts. Each other fact
    /// line names that fact. A full text (`semilla expand fN`) keeps each line.
    pub(super) fn share_lines(&mut self, output: &[usize]) {
        if self.full {
            return;
        }
        let step = self.step;
        let shareable = |line: &str| {
            line.starts_with("      ")
                && !line.starts_with("        ")
                && line.chars().count() >= SHARE_MIN
                && !is_spotlight_line(line)
                && !line.contains(SAME_LINE_AS)
                && !is_state_line(line)
        };
        let shown = &mut self.shown;
        // The key of a line: the line before its cut, with the command of its fact as a mark
        // (R76.1-1). Two facts with numbers of a different length cut one line at other places.
        let mut holders: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for index in output {
            let own = full_text_command(shown[*index].ids[0], step.step);
            for (_, raw) in shown[*index].lines.iter().zip(&shown[*index].raws).filter(|(line, _)| shareable(line)) {
                let list = holders.entry(command_key(raw, &own)).or_default();
                if !list.contains(index) {
                    list.push(*index);
                }
            }
        }
        holders.retain(|_, list| list.len() > 1);
        for (text, list) in &holders {
            let first = shown[list[0]].ids[0].to_string();
            let others: Vec<&str> = list[1..].iter().flat_map(|index| shown[*index].ids.iter().copied()).collect();
            let kind = text.trim_start().split(": ").next().unwrap_or("").to_string();
            for (place, index) in list.iter().enumerate() {
                let own = full_text_command(shown[*index].ids[0], step.step);
                let entry = &mut shown[*index];
                for (line, raw) in entry.lines.iter_mut().zip(&entry.raws) {
                    if command_key(raw, &own) == *text && shareable(line) {
                        *line = if place == 0 {
                            format!("{line} (the same line for {})", id_list(&in_order(&others)))
                        } else {
                            format!("      {kind}: {SAME_LINE_AS}{first}")
                        };
                    }
                }
            }
        }
    }

    /// Design 58.6: a comment of a changed item shows one time, with the first fact in the
    /// order of the output that has it. The lines of the comments are not a part of the compare
    /// of two fact lines. Returns the comment lines of each fact line.
    pub(super) fn comments(&self, output: &[usize], noted: &mut bool) -> Vec<Vec<String>> {
        let (step, shown) = (self.step, &self.shown);
        let in_output: Vec<&Fact> = output
            .iter()
            .flat_map(|index| shown[*index].ids.iter())
            .filter_map(|id| step.facts.iter().find(|fact| fact.id == *id))
            .collect();
        let mut of_fact = semilla_core::report::comments_shown(&in_output).into_iter();
        let mut comment_lines: Vec<Vec<String>> = vec![Vec::new(); shown.len()];
        for index in output {
            let mut no_edit = false;
            for _ in &shown[*index].ids {
                for comment in of_fact.next().unwrap_or_default() {
                    // R71.1-1: a comment text over the budget with no edit shows its first lines.
                    let command = (!self.full).then(|| full_text_command(shown[*index].ids[0], step.step));
                    comment_lines[*index].extend(comment.lines_with(command.as_deref()).into_iter().map(|line| format!("      {line}")));
                    no_edit |= comment.state == semilla_core::report::CommentState::NoEdit;
                }
            }
            // Design 58.4: the note shows one time, below the comments of the first fact line
            // that has a comment with no edit.
            if no_edit && !*noted {
                *noted = true;
                comment_lines[*index].push(format!("      note: {}", semilla_core::report::COMMENT_NOTE));
            }
        }
        comment_lines
    }

    /// The build code section and the block of each other fact line, in the order of the list.
    pub(super) fn blocks(self, comment_lines: Vec<Vec<String>>) -> (String, Vec<Block>) {
        use text::put_line as put;
        let (step, names) = (self.step, self.names);
        let mut first = self.first;
        let mut rest: Vec<Block> = Vec::new();
        // Design 38.5: no line of the text output is longer than `LINE_MAX` characters. The merge
        // above compares the full lines, so a cut never makes two different facts look equal.
        // Design 54.7: the cut applies only to a list of places. A fact line and the lines below
        // it show the full text.
        let fit = |line: String, id: &str| {
            if names {
                line
            } else {
                fit_line(&line, &full_text_command(id, step.step))
            }
        };
        for (line, comment_lines) in self.shown.into_iter().zip(comment_lines) {
            let mut block = String::new();
            let out = if line.rank == 0 { &mut first } else { &mut block };
            if line.ids.len() == 1 {
                put(out, &format!("  ◆ {} {}", line.ids[0], line.head));
            } else {
                put(
                    out,
                    &format!(
                        "  ◆ {} {} × {} (also {})",
                        line.ids[0],
                        line.head,
                        line.ids.len(),
                        id_list(&line.ids[1..])
                    ),
                );
                put(out, &fit(format!("      places: {}", line.places.join(", ")), line.ids[0]));
            }
            for text in &line.lines {
                put(out, text);
            }
            for text in &comment_lines {
                put(out, text);
            }
            // Design 55.2: `status --verbose` shows the lines of each fact, in the form of a
            // position of a tag. It is the last line of the fact: each other line keeps its place.
            if names && !line.positions.is_empty() {
                put(
                    out,
                    &format!(
                        "      lines: {}",
                        semilla_core::Position::list(&semilla_core::Position::normal(line.positions.clone()))
                    ),
                );
            }
            if line.rank != 0 {
                let item = step.facts.iter().find(|fact| fact.id == line.ids[0]).map_or_default(entry_item);
                rest.push(Block {
                    place: line.place,
                    tag: line.tag,
                    text: block,
                    item,
                });
            }
        }
        (first, rest)
    }
}
