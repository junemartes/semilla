//! [R154-1] The graph changes of a body under the statements of the body. A graph change (a
//! point or an arrow that the graph compare adds, removes, or changes) has places: the span of
//! its MIR statement or terminator on its side, or the outermost macro call when the span is in
//! a macro expansion. An added point has a new place, a removed point has an old place, and a
//! changed or a moved point has the two.
//!
//! [R154-2] The owners of a graph change are the statements that change a token inside its
//! place. The pairs of the body are the changed pairs of code (`PairPlaces::code`) of a
//! statement of the body whose lines share a line with a place of the body. For one place, on
//! its side (the old ranges of the pairs for an old place, the new ranges for a new place) and
//! in its file (the two paths compare as paths):
//!
//! - when a pair of the body holds the whole place, the owners are the statements of the
//!   smallest such pairs (a tie of two pairs of one size gives the statements of each, and a
//!   pair with more than one statement gives each of them);
//! - else the owners are the statements of each pair of the body that lies inside the place;
//! - else the place has no owner.
//!
//! A change with two places has the owners of each place. A place with an empty span is the
//! byte at its start. A change with no owner is outside the changed lines: kept code whose
//! compiled form changes because of a change at a different place.
//!
//! [R154-3] Each line of the diff of a body shows one time in the judgment of the step:
//!
//! - a change with owners shows under its first owner that the judgment prints, and names its
//!   other printed owners on its line (`(with [2])`); each other statement of the body counts it
//!   in its line `N more under [S]`;
//! - the first statement of the body is the first printed statement with a pair of the body;
//!   the result lines and the changes outside the changed lines show under it. A body with no
//!   such statement (no pair of code of a statement of the body is in it) has the first printed
//!   statement of the body as its first statement, and each change of it is outside the changed
//!   lines;
//! - with more than one configuration group (a result line with its graph changes for each
//!   configuration), each group shows under a statement with its head line and its own line
//!   `N more under [S]`, so each count is by configuration;
//! - a line that no printed statement shows (its owners, or each statement of the body, are not
//!   printed) is left over: the judgment prints it under the body in a group of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::places::{Lines, PairPlaces};
use crate::report::ChangePlace;
use crate::treejudge::{StatementJudgment, TreeDifference};

/// The graph changes of one body with a compiled difference and the statements of the body.
pub(crate) struct BodyLines<'a> {
    /// The pairs of the intent file that are not kept.
    pub(crate) pairs: &'a [PairPlaces],
    /// The statements of the body, in the order of the numbers.
    pub(crate) statements: &'a [usize],
    /// The places of the body from the records of the driver.
    pub(crate) places: &'a [Lines],
    /// The statements that the judgment prints.
    pub(crate) shown: &'a BTreeSet<usize>,
    /// The lines of the full diff of the body: a result line, then a line for each graph change,
    /// for each configuration group.
    pub(crate) details: &'a [String],
    /// The places of each line of `details`.
    pub(crate) at: &'a [Vec<ChangePlace>],
}

/// The lines of the diff of one body, given out to the printed statements of the body.
pub(crate) struct Shares {
    /// The lines under each printed statement of the body.
    by: BTreeMap<usize, Vec<String>>,
    /// The lines that no printed statement shows.
    rest: Vec<String>,
}

impl Shares {
    /// The lines under the statement `number`. A second call gives nothing.
    pub(crate) fn take(&mut self, number: usize) -> Vec<String> {
        self.by.remove(&number).unwrap_or_default()
    }

    /// The lines that no statement took: they print under the body in a group of their own.
    pub(crate) fn left(self) -> Vec<String> {
        self.rest.into_iter().chain(self.by.into_values().flatten()).collect()
    }
}

/// Where one line of the diff of a body shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Under {
    /// A result line: under the first statement of the body.
    Result,
    /// A graph change with printed owners, in the order of the numbers: under the first owner.
    Owners(Vec<usize>),
    /// A graph change with no owner: under the first statement of the body.
    Outside,
    /// A line that no printed statement shows.
    Left,
}

/// One part of the lines under a statement: a list of lines of the diff, and the head line that
/// goes first under a statement that is not the first statement of the body.
struct Part<'p> {
    indices: &'p [usize],
    head: Option<usize>,
}

/// The owners of each line of a body and its configuration groups, computed one time for the
/// body.
struct Owned<'b> {
    body: &'b BodyLines<'b>,
    under: Vec<Under>,
    first: Option<usize>,
    groups: Vec<Vec<usize>>,
}

impl BodyLines<'_> {
    /// The lines of the body for each printed statement of the body, and the lines left over.
    pub(crate) fn shares(&self) -> Shares {
        let first = self.first();
        let under = (0..self.details.len()).map(|index| self.under(index, first)).collect();
        let owned = Owned {
            body: self,
            under,
            first,
            groups: self.groups(),
        };
        let by = self
            .statements
            .iter()
            .filter(|number| self.shown.contains(number))
            .map(|&number| (number, owned.lines(number)))
            .collect();
        let rest = owned.pick(&(0..self.details.len()).collect::<Vec<usize>>(), |under| *under == Under::Left);
        Shares { by, rest }
    }

    /// The first statement of the body: the first printed statement with a pair of the body;
    /// with no such statement, the first printed statement of the body.
    fn first(&self) -> Option<usize> {
        let printed = || self.statements.iter().copied().filter(|number| self.shown.contains(number));
        printed()
            .find(|number| self.body_pairs().any(|pair| pair.statements.contains(number)))
            .or_else(|| printed().next())
    }

    /// The changed pairs of code of a statement of the body that share a line with a place of the
    /// body.
    fn body_pairs(&self) -> impl Iterator<Item = &PairPlaces> + '_ {
        self.pairs.iter().filter(|pair| {
            pair.code
                && pair.statements.iter().any(|number| self.statements.contains(number))
                && pair.places.iter().any(|own| self.places.iter().any(|body| own.shared(body) > 0))
        })
    }

    /// Where the line `index` shows: a line with no indent is a result line; a graph change goes
    /// to its printed owners, else (with no owner) outside the changed lines.
    fn under(&self, index: usize, first: Option<usize>) -> Under {
        let places = self.at.get(index).map_or(&[][..], Vec::as_slice);
        let owners: BTreeSet<usize> = places.iter().flat_map(|place| self.owners(place)).collect();
        let printed: Vec<usize> = owners.iter().copied().filter(|number| self.shown.contains(number)).collect();
        match (self.details[index].starts_with("  "), owners.is_empty(), first) {
            (_, _, None) => Under::Left,
            (false, _, Some(_)) => Under::Result,
            (true, true, Some(_)) => Under::Outside,
            (true, false, Some(_)) if printed.is_empty() => Under::Left,
            (true, false, Some(_)) => Under::Owners(printed),
        }
    }

    /// The owners of one place: the statements of the smallest pairs of the body that hold it;
    /// with no such pair, the statements of the pairs of the body inside it.
    fn owners(&self, place: &ChangePlace) -> Vec<usize> {
        let start = place.bytes.0;
        let end = place.bytes.1.max(start + 1);
        let ranges: Vec<(&PairPlaces, (usize, usize))> = self
            .body_pairs()
            .flat_map(|pair| {
                pair.places
                    .iter()
                    .zip(&pair.bytes)
                    .filter(|(lines, _)| lines.old == place.old && Path::new(&lines.file) == Path::new(&place.file))
                    .map(move |(_, bytes)| (pair, *bytes))
            })
            .collect();
        let holders: Vec<&(&PairPlaces, (usize, usize))> = ranges.iter().filter(|(_, (from, to))| *from <= start && end <= *to).collect();
        let smallest = holders.iter().map(|(_, (from, to))| to - from).min();
        let chosen: Vec<&PairPlaces> = match smallest {
            Some(size) => holders
                .iter()
                .filter(|(_, (from, to))| to - from == size)
                .map(|(pair, _)| *pair)
                .collect(),
            None => ranges
                .iter()
                .filter(|(_, (from, to))| from < to && start <= *from && *to <= end)
                .map(|(pair, _)| *pair)
                .collect(),
        };
        chosen
            .into_iter()
            .flat_map(|pair| pair.statements.iter().copied())
            .filter(|number| self.statements.contains(number))
            .collect()
    }

    /// The configuration groups of the diff: a result line and the lines after it up to the next
    /// result line.
    fn groups(&self) -> Vec<Vec<usize>> {
        (0..self.details.len()).fold(Vec::new(), |mut groups: Vec<Vec<usize>>, index| {
            match groups.last_mut() {
                Some(group) if self.details[index].starts_with("  ") => group.push(index),
                _ => groups.push(vec![index]),
            }
            groups
        })
    }
}

impl Owned<'_> {
    /// The lines under the statement `number`, with no indent. With more than one group with a
    /// graph change, each group is a part with its head; else the whole diff is one part.
    fn lines(&self, number: usize) -> Vec<String> {
        let changed = self
            .groups
            .iter()
            .filter(|group| group.iter().any(|index| self.body.details[*index].starts_with("  ")))
            .count();
        let all: Vec<usize> = (0..self.body.details.len()).collect();
        let parts: Vec<Part> = if changed > 1 {
            self.groups
                .iter()
                .map(|group| Part {
                    indices: group,
                    head: group.first().copied(),
                })
                .collect()
        } else {
            vec![Part { indices: &all, head: None }]
        };
        parts.iter().flat_map(|part| self.part(number, part)).collect()
    }

    /// The lines of one part under the statement `number`: the result lines (under the first
    /// statement) and the changes that it shows, the changes outside the changed lines (under the
    /// first statement), and the count of the changes under the other statements. Under a
    /// statement that is not the first one, the head of the part goes first when the part has a
    /// line for it.
    fn part(&self, number: usize, part: &Part) -> Vec<String> {
        let first = self.first == Some(number);
        let own = self.pick(part.indices, |under| match under {
            Under::Result => first,
            Under::Owners(owners) => owners.first() == Some(&number),
            Under::Outside | Under::Left => false,
        });
        let outside = self.pick(part.indices, |under| first && *under == Under::Outside);
        let head = (!outside.is_empty()).then(|| format!("{} outside the changed lines:", outside.len()));
        let lines: Vec<String> = own
            .into_iter()
            .chain(head)
            .chain(outside)
            .chain(self.more(number, part.indices))
            .collect();
        let lead = part
            .head
            .filter(|_| !first && !lines.is_empty())
            .map(|index| self.body.details[index].clone());
        lead.into_iter().chain(lines).collect()
    }

    /// The lines of `indices` whose place of showing passes `keep`, each with the other printed
    /// owners of its change.
    fn pick(&self, indices: &[usize], keep: impl Fn(&Under) -> bool) -> Vec<String> {
        indices
            .iter()
            .filter(|index| keep(&self.under[**index]))
            .map(|index| {
                let line = &self.body.details[*index];
                match &self.under[*index] {
                    Under::Owners(owners) if owners.len() > 1 => {
                        let others: Vec<String> = owners[1..].iter().map(|other| format!("[{other}]")).collect();
                        format!("{line} (with {})", others.join(", "))
                    }
                    _ => line.clone(),
                }
            })
            .collect()
    }

    /// `3 more under [7], [9]`: the count of the graph changes of `indices` under the other
    /// statements, and those statements. None when no other statement shows a change.
    fn more(&self, number: usize, indices: &[usize]) -> Option<String> {
        let others: Vec<usize> = indices
            .iter()
            .filter_map(|index| match &self.under[*index] {
                Under::Owners(owners) => owners.first().copied(),
                Under::Outside => self.first,
                Under::Result | Under::Left => None,
            })
            .filter(|other| *other != number)
            .collect();
        let under: BTreeSet<usize> = others.iter().copied().collect();
        let list: Vec<String> = under.iter().map(|other| format!("[{other}]")).collect();
        (!others.is_empty()).then(|| format!("{} more under {}", others.len(), list.join(", ")))
    }
}

/// [R154-1] The parts of the judgment of each statement, and the lines of the graph changes of
/// each body with a compiled difference in a statement.
pub(crate) struct Rows<'r> {
    /// The statements with a pair in Rust code.
    pub(crate) coded: BTreeSet<usize>,
    pub(crate) equal: &'r [(BTreeSet<usize>, String)],
    pub(crate) notes: &'r [(BTreeSet<usize>, String)],
    pub(crate) shares: Vec<(&'r TreeDifference, Shares)>,
}

impl Rows<'_> {
    /// The judgment of the statement `number`: it takes the lines of each body of the statement.
    pub(crate) fn statement(&mut self, number: usize) -> StatementJudgment {
        let of = |list: &[(BTreeSet<usize>, String)]| -> Vec<String> {
            list.iter()
                .filter(|(statements, _)| statements.contains(&number))
                .map(|(_, line)| line.clone())
                .collect()
        };
        StatementJudgment {
            number,
            code: self.coded.contains(&number),
            equal: of(self.equal),
            bodies: self
                .shares
                .iter_mut()
                .filter(|(difference, _)| difference.statements.contains(&number))
                .map(|(difference, shares)| difference.block(shares.take(number)))
                .collect(),
            notes: of(self.notes),
        }
    }
}

impl TreeDifference {
    /// The text of the body under a statement: its graph line, then the lines of its diff that
    /// the statement shows. The first line of the diff repeats the head of the graph line.
    pub(crate) fn block(&self, lines: Vec<String>) -> String {
        let more = lines.into_iter().filter(|detail| !self.line.starts_with(detail.as_str()));
        std::iter::once(format!("`{}` ({}): {}", self.shown(), self.place, self.line))
            .chain(more.map(|detail| format!("    {detail}")))
            .collect::<Vec<String>>()
            .join("\n")
    }

    /// [R154-1] The group of the lines of the diff of the body that no printed statement shows:
    /// none when each line shows.
    pub(crate) fn left(&self, lines: &[String]) -> Option<String> {
        (!lines.is_empty()).then(|| {
            let head = format!(
                "under no printed statement: `{}` ({}): {} line(s) of its diff",
                self.shown(),
                self.place,
                lines.len()
            );
            std::iter::once(head)
                .chain(lines.iter().map(|line| format!("    {line}")))
                .collect::<Vec<String>>()
                .join("\n")
        })
    }
}

#[cfg(test)]
#[path = "treegraph_tests.rs"]
mod tests;
