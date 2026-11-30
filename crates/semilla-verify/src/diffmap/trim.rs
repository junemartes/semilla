//! [R120.5-1] A fact that a split leaves with fewer nodes keeps only what its own nodes give:
//! the changed lines, the sites, the bodies, and the lines of the bodies. So the head line of a
//! statement whose site leaves for a different entry does not name that site.

use std::collections::{BTreeMap, BTreeSet};

use semilla_core::Position;

use crate::StepOutcome;

/// The fact of each moved edit before a split.
pub(super) struct Left {
    before: BTreeMap<usize, usize>,
}

/// The edits that one fact keeps after a split, and the edits that left it.
struct Kept<'a> {
    fact: usize,
    own: Vec<usize>,
    gone: &'a [usize],
}

impl Left {
    /// Records the fact of each edit of `moved`.
    pub(super) fn before(outcome: &StepOutcome, moved: &BTreeSet<usize>) -> Self {
        let before = moved
            .iter()
            .filter_map(|edit| Some((*edit, outcome.fact_of.get(*edit).copied().flatten()?)))
            .collect();
        Left { before }
    }

    /// After the split: each fact that lost an edit and keeps one gets the parts of the edits
    /// that it keeps.
    pub(super) fn trim(&self, outcome: &mut StepOutcome) {
        let mut lost: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (edit, fact) in self
            .before
            .iter()
            .filter(|(edit, fact)| outcome.fact_of.get(**edit).copied().flatten() != Some(**fact))
        {
            lost.entry(*fact).or_default().push(*edit);
        }
        let count = outcome.report.facts.len();
        lost.iter()
            .filter(|(fact, _)| **fact < count)
            .for_each(|(fact, gone)| Kept::of(outcome, *fact, gone).apply(outcome));
    }
}

impl<'a> Kept<'a> {
    fn of(outcome: &StepOutcome, fact: usize, gone: &'a [usize]) -> Self {
        let kept = (0..outcome.edits.len())
            .filter(|edit| outcome.fact_of.get(*edit).copied().flatten() == Some(fact))
            .collect();
        Kept { fact, own: kept, gone }
    }

    /// The items of a list of edits, on the two sides.
    fn items(outcome: &StepOutcome, edits: &[usize]) -> BTreeSet<String> {
        edits
            .iter()
            .flat_map(|edit| [&outcome.edits[*edit].before, &outcome.edits[*edit].after])
            .flatten()
            .map(|anchor| anchor.item.clone())
            .collect()
    }

    /// The single changed lines of a list of edits.
    fn lines(outcome: &StepOutcome, edits: &[usize]) -> BTreeSet<Position> {
        edits
            .iter()
            .filter_map(|edit| outcome.edit_lines.lines.get(edit))
            .flatten()
            .flat_map(single_lines)
            .collect()
    }

    fn apply(&self, outcome: &mut StepOutcome) {
        if self.own.is_empty() {
            return;
        }
        let kept_items = Self::items(outcome, &self.own);
        let gone_items: BTreeSet<String> = Self::items(outcome, self.gone).difference(&kept_items).cloned().collect();
        let kept_lines = Self::lines(outcome, &self.own);
        let gone_lines: BTreeSet<Position> = Self::lines(outcome, self.gone).difference(&kept_lines).cloned().collect();
        let of_gone = |body: &String| gone_items.iter().any(|item| body == item || body.starts_with(&format!("{item}::{{")));
        let fact = &mut outcome.report.facts[self.fact];
        let positions: Vec<Position> = fact
            .positions
            .iter()
            .flat_map(single_lines)
            .filter(|line| !gone_lines.contains(line))
            .collect();
        fact.positions = Position::normal(positions);
        let affected: Vec<String> = fact.affected.iter().filter(|body| of_gone(body)).cloned().collect();
        let equal: Vec<String> = fact.equal_sites.iter().filter(|body| of_gone(body)).cloned().collect();
        fact.affected.retain(|body| !of_gone(body));
        fact.equal_sites.retain(|body| !of_gone(body));
        for group in &mut fact.sites {
            group.sites.retain(|anchor| !gone_items.contains(&anchor.item));
        }
        fact.sites.retain(|group| !group.sites.is_empty());
        fold_text(fact);
        let id = fact.id.clone();
        let gone_lines: Vec<String> = outcome
            .report
            .flow
            .as_mut()
            .and_then(|flow| flow.equivalence.get_mut(&id))
            .map_or_else(Vec::new, |lines| {
                lines
                    .extract_if(.., |line| {
                        affected.iter().chain(&equal).any(|body| line.starts_with(&format!("`{body}`:")))
                    })
                    .collect()
            });
        let moved = Moved {
            affected,
            equal,
            lines: gone_lines,
        };
        self.gone.iter().for_each(|edit| moved.give(outcome, *edit));
    }
}

/// The bodies and the lines of the bodies that leave a fact with its edits.
struct Moved {
    affected: Vec<String>,
    equal: Vec<String>,
    lines: Vec<String>,
}

impl Moved {
    /// The fact that holds the edit now gets each body of the item of the edit.
    fn give(&self, outcome: &mut StepOutcome, edit: usize) {
        let Some(into) = outcome
            .fact_of
            .get(edit)
            .copied()
            .flatten()
            .filter(|fact| *fact < outcome.report.facts.len())
        else {
            return;
        };
        let items = Kept::items(outcome, &[edit]);
        let of_edit = |body: &&String| items.iter().any(|item| *body == item || body.starts_with(&format!("{item}::{{")));
        let fact = &mut outcome.report.facts[into];
        let affected: Vec<String> = self
            .affected
            .iter()
            .filter(of_edit)
            .filter(|body| !fact.affected.contains(body))
            .cloned()
            .collect();
        fact.affected.extend(affected);
        let equal: Vec<String> = self
            .equal
            .iter()
            .filter(of_edit)
            .filter(|body| !fact.equal_sites.contains(body))
            .cloned()
            .collect();
        fact.equal_sites.extend(equal);
        let bodies: Vec<&String> = self.affected.iter().chain(&self.equal).filter(of_edit).collect();
        let id = fact.id.clone();
        let Some(flow) = outcome.report.flow.as_mut() else { return };
        let known = flow.equivalence.entry(id).or_default();
        let lines: Vec<String> = self
            .lines
            .iter()
            .filter(|line| bodies.iter().any(|body| line.starts_with(&format!("`{body}`:"))) && !known.contains(line))
            .cloned()
            .collect();
        known.extend(lines);
    }
}

/// Each line of a range as a range of one line.
fn single_lines(range: &Position) -> Vec<Position> {
    (range.start..=range.end)
        .map(|line| Position {
            file: range.file.clone(),
            old: range.old,
            start: line,
            end: line,
        })
        .collect()
}

/// The text of a fold of equal edits ("3 site(s): TEXT") with the count of the sites that the
/// fact keeps; one site gives the text of one edit at its place.
fn fold_text(fact: &mut semilla_core::Fact) {
    let [group] = fact.sites.as_slice() else { return };
    let Some((count, text)) = fact.description.split_once(' ') else { return };
    let Some(rest) = text.strip_prefix("site(s): ") else { return };
    if count.parse::<usize>().is_err() || rest != group.edit {
        return;
    }
    fact.description = match group.sites.as_slice() {
        [anchor] => format!("{} at `{anchor}`", group.edit),
        sites => format!("{} site(s): {}", sites.len(), group.edit),
    };
    if group.sites.len() == 1 {
        fact.sites.clear();
    }
}
