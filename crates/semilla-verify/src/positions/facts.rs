//! Steps 10 to 14a of [`super::assign`]: the positions of the facts, the facts of the cover
//! check, and the changed lines with no fact.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::{Anchor, Category, Compare, Fact, Position};
use semilla_syntax::Item;
use semilla_syntax::cover::TokenClass;

use super::{Assign, Lines, NEW, OLD, Open, count, position_list};

/// A fact of the cover check: a fact that Semilla derives for the lines of a file.
struct CoverFact<'s> {
    file: &'s str,
    part: &'static str,
    category: Category,
    description: String,
    positions: Vec<Position>,
}

impl CoverFact<'_> {
    /// Adds the fact at the end of the list, with the next identity.
    fn push(self, facts: &mut Vec<Fact>, compare: Compare) {
        let id = format!("f{}", facts.len() + 1);
        facts.push(Fact {
            id,
            file: Some(self.file.to_string()),
            part: self.part.to_string(),
            description: self.description,
            status: "derived".into(),
            category: self.category,
            compare,
            positions: self.positions,
            ..Default::default()
        });
    }
}

impl Assign<'_> {
    /// The compare of a fact of the cover check.
    fn compare(&self) -> Compare {
        if self.trees.input.step.syntax_only {
            Compare::Off
        } else {
            Compare::NoCode
        }
    }

    /// Step 10. The positions of the facts of the edits. [R92.4-1] A fact with no edit in the
    /// map keeps the lines that its maker gave (the facts of a pair that does not pass, design
    /// 92).
    pub(super) fn fact_positions(&mut self) {
        let diffs = self.diffs;
        for (index, files) in self.lines_of.iter().enumerate() {
            if files.is_empty() && !self.report.facts[index].positions.is_empty() {
                continue;
            }
            self.report.facts[index].positions = files.iter().flat_map(|(file, lines)| position_list(diffs, file, lines)).collect();
        }
        // [R102.2-1] The lines of each edit, and the lines of each fact with its edits.
        self.edit_lines.lines = self
            .own_lines
            .iter()
            .map(|(edit, files)| (*edit, files.iter().flat_map(|(file, lines)| position_list(diffs, file, lines)).collect()))
            .collect();
        self.edit_lines.facts = (0..self.fact_count)
            .map(|index| (self.scopes.edits_of[index].clone(), self.report.facts[index].positions.clone()))
            .collect();
    }

    /// Step 10a. The fact of each module with a new source place (step 6a). The fact of each
    /// item with a new order to an item that can give a macro (step 9): the category is
    /// `macro`, because a macro call can get a different definition (design 54.2).
    pub(super) fn place_and_scope_facts(&mut self) {
        let (diffs, compare) = (self.diffs, self.compare());
        for place in std::mem::take(&mut self.place_facts) {
            let positions = place.lines.iter().flat_map(|(file, lines)| position_list(diffs, file, lines)).collect();
            CoverFact {
                file: &place.file,
                part: "place",
                category: place.category,
                description: place.description,
                positions,
            }
            .push(&mut self.report.facts, compare);
            if let (Some(item), Some(fact)) = (place.item, self.report.facts.last_mut()) {
                fact.at = Some(Anchor::item(&item));
            }
        }
        for (file, item, description, lines) in std::mem::take(&mut self.scope_facts) {
            CoverFact {
                file: &file,
                part: "macro scope",
                category: Category::Macro,
                description,
                positions: position_list(diffs, &file, &lines),
            }
            .push(&mut self.report.facts, compare);
            if let (Some(item), Some(fact)) = (item, self.report.facts.last_mut()) {
                fact.at = Some(Anchor::item(&item));
            }
        }
    }

    /// Step 11. The layout fact of each file: what Semilla proved for the lines.
    pub(super) fn layout_facts(&mut self) {
        let (diffs, compare) = (self.diffs, self.compare());
        let files: BTreeSet<&String> = self.layout.keys().chain(self.order.keys()).collect();
        for file in files {
            let mut proved = Vec::new();
            let mut lines: [BTreeSet<usize>; 2] = Default::default();
            if let Some(equal) = self.layout.get(file) {
                proved.push(format!(
                    "{} with equal tokens",
                    count(equal[OLD].len() + equal[NEW].len(), "changed line")
                ));
                for side in [OLD, NEW] {
                    lines[side].extend(&equal[side]);
                }
            }
            if let Some(moved_set) = self.order.get(file) {
                let items = self.reordered.get(file).copied().unwrap_or_default();
                proved.push(format!(
                    "{} of {} with equal tokens at a new place",
                    count(moved_set[OLD].len() + moved_set[NEW].len(), "changed line"),
                    count(items, "item")
                ));
                for side in [OLD, NEW] {
                    lines[side].extend(&moved_set[side]);
                }
            }
            CoverFact {
                file,
                part: "layout",
                category: Category::Layout,
                description: format!("layout of `{file}`: {}", proved.join("; ")),
                positions: position_list(diffs, file, &lines),
            }
            .push(&mut self.report.facts, compare);
        }
    }

    /// Step 12. The line-ending fact of each file.
    pub(super) fn ending_facts(&mut self) {
        let (diffs, compare) = (self.diffs, self.compare());
        for (file, pairs) in &self.endings {
            let diff = &diffs[*file];
            let name = |ending: u8| ["no line break", "LF", "CRLF"][ending as usize];
            let mut kinds: BTreeMap<(u8, u8), usize> = BTreeMap::new();
            let mut lines: [BTreeSet<usize>; 2] = Default::default();
            for &(old, new) in pairs {
                *kinds.entry((diff.sides[OLD].endings[old], diff.sides[NEW].endings[new])).or_default() += 1;
                lines[OLD].insert(old + 1);
                lines[NEW].insert(new + 1);
            }
            let text: Vec<String> = kinds
                .iter()
                .map(|((old, new), lines)| format!("{} → {} in {}", name(*old), name(*new), count(*lines, "line")))
                .collect();
            CoverFact {
                file,
                part: "line endings",
                category: Category::Layout,
                description: format!("line endings of `{file}`: {}; the text of each line is equal", text.join(", ")),
                positions: position_list(diffs, file, &lines),
            }
            .push(&mut self.report.facts, compare);
        }
    }

    /// The blocks of open comment lines of each hunk, as pairs of an old block and a new block.
    fn comment_blocks(&self) -> Vec<(String, [BTreeSet<usize>; 2])> {
        let mut comment_facts: Vec<(String, [BTreeSet<usize>; 2])> = Vec::new();
        for (file, hunks) in &self.hunks_of {
            for hunk in hunks {
                let blocks: [Vec<BTreeSet<usize>>; 2] = [OLD, NEW].map(|side| {
                    let mut blocks: Vec<BTreeSet<usize>> = Vec::new();
                    for line in hunk.range[side].0..hunk.range[side].1 {
                        if self.open.get(&(file.to_string(), side, line)) != Some(&Open::Comment) {
                            continue;
                        }
                        match blocks.last_mut() {
                            Some(last) if last.contains(&(line - 1)) => {
                                last.insert(line);
                            }
                            _ => blocks.push(BTreeSet::from([line])),
                        }
                    }
                    blocks
                });
                for index in 0..blocks[OLD].len().max(blocks[NEW].len()) {
                    let lines = [
                        blocks[OLD].get(index).cloned().unwrap_or_default(),
                        blocks[NEW].get(index).cloned().unwrap_or_default(),
                    ];
                    comment_facts.push((file.to_string(), lines));
                }
            }
        }
        comment_facts
    }

    /// Step 13. A comment that is in no item: one fact for each block of comment lines of a
    /// hunk.
    pub(super) fn comment_facts(&mut self) {
        let (diffs, compare) = (self.diffs, self.compare());
        for (file, lines) in self.comment_blocks() {
            let diff = &diffs[&file];
            let text = |side: usize| -> String {
                let tokens = diff.sides[side].tokens();
                let mut indexes: Vec<usize> = lines[side]
                    .iter()
                    .flat_map(|line| diff.sides[side].tokens_at[line - 1].iter().copied())
                    .filter(|index| tokens[*index].class == TokenClass::Comment)
                    .collect();
                indexes.dedup();
                indexes
                    .iter()
                    .map(|index| tokens[*index].text.as_str())
                    .collect::<Vec<_>>()
                    .join(&semilla_core::text::LINE_MARK.to_string())
            };
            let description = match (lines[OLD].is_empty(), lines[NEW].is_empty()) {
                (true, _) => format!("comment in `{file}`: added `{}`", text(NEW)),
                (_, true) => format!("comment in `{file}`: removed `{}`", text(OLD)),
                _ => format!("comment in `{file}`: changed `{}` → `{}`", text(OLD), text(NEW)),
            };
            for side in [OLD, NEW] {
                for line in &lines[side] {
                    self.open.remove(&(file.clone(), side, *line));
                }
            }
            CoverFact {
                file: &file,
                part: "comment",
                category: Category::Docs,
                description,
                positions: position_list(diffs, &file, &lines),
            }
            .push(&mut self.report.facts, compare);
        }
    }

    /// Step 14. Each other open line is a changed line with no fact: a defect of Semilla.
    pub(super) fn no_fact_lines(&mut self) {
        let mut no_fact: Lines = BTreeMap::new();
        for (file, side, line) in self.open.keys() {
            no_fact.entry(file.clone()).or_default()[*side].insert(*line);
        }
        self.report.no_fact = no_fact.iter().flat_map(|(file, lines)| position_list(self.diffs, file, lines)).collect();
    }

    /// Step 14a. The cause of each open line (design 56.4): the smallest item of the tree that
    /// has the line, and the state of its tokens.
    pub(super) fn no_fact_causes(&mut self) {
        let diffs = self.diffs;
        let texts = |side: usize, item: &Item| -> Vec<&str> {
            let Some(diff) = diffs.get(&item.file) else { return Vec::new() };
            diff.sides[side]
                .tokens()
                .iter()
                .filter(|token| {
                    item.line_start <= token.start.0 && token.start.0 <= item.line_end && !token.void && token.class != TokenClass::Comment
                })
                .map(|token| token.text.as_str())
                .collect()
        };
        let mut causes: BTreeMap<(String, String), [BTreeSet<usize>; 2]> = BTreeMap::new();
        for ((file, side, line), state) in &self.open {
            let items = self.trees.indexes[*side].by_file.get(file.as_str()).filter(|items| !items.is_empty());
            let cause = match (diffs.get(file).is_some_and(|diff| diff.parsed), items) {
                (false, _) => "a file that Semilla does not parse".to_string(),
                (true, None) => "a file with no item in the tree (for example a module file with no item)".to_string(),
                (true, Some(items)) => {
                    let line_state = match state {
                        Open::Equal | Open::Pending => "the tokens of the line are equal in the line diff",
                        Open::Comment => "the changed tokens of the line are comments",
                        Open::Token => "a token of the line changes",
                    };
                    match items
                        .iter()
                        .filter(|item| item.line_start <= *line && *line <= item.line_end)
                        .min_by_key(|item| item.line_end - item.line_start)
                    {
                        None => format!("a line in no item of the tree; {line_state}"),
                        Some(item) => {
                            let pair = match self.trees.partner(*side, item) {
                                None => "its tokens are in no pair of the tree compare",
                                Some(other) if texts(*side, item) == texts(1 - *side, other) => "its tokens are in a pair with equal tokens",
                                Some(_) => "its tokens are in a pair with a difference",
                            };
                            format!("in `{}`: {pair}; {line_state}", item.path)
                        }
                    }
                }
            };
            causes.entry((file.clone(), cause)).or_default()[*side].insert(*line);
        }
        let cause_list = |causes: &BTreeMap<(String, String), [BTreeSet<usize>; 2]>| -> Vec<semilla_core::report::NoFactCause> {
            causes
                .iter()
                .map(|((file, cause), lines)| semilla_core::report::NoFactCause {
                    cause: cause.clone(),
                    positions: position_list(diffs, file, lines),
                })
                .collect()
        };
        self.report.equal_token_lines = cause_list(&self.equal_lines);
        self.report.no_fact_causes = cause_list(&causes);
    }
}
