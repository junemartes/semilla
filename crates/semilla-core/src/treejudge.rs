//! [R138-6] [R138-7] The judgment of each statement of a tree intent file (design 138). The
//! pairs of the checked mapping are the map of the step; the compiled level (the compare of the
//! compiled code, the graph, the causes) gives the judgment and nothing else:
//!
//! - a compiled difference belongs to each statement that has a pair inside the lines of its
//!   body (a pair with a wider place holds more than the body, so it does not count);
//! - a compiled difference with no such pair and with the class "indirect" belongs to the
//!   statements whose pairs hold the places of its causes (the changed definitions that it
//!   uses);
//! - a compiled difference with no statement and no cause is a mismatch of the map check;
//! - each fact of the compiled level whose lines meet a pair of a statement gives that
//!   statement its compare result (`code equal`, `code different`, `no code`, …).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::causes::{CauseClass, CompiledDifference};
use crate::report::{Fact, StepReport};

/// A range of lines of one file of one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Lines {
    /// True for the old tree.
    pub old: bool,
    pub file: String,
    pub first: usize,
    pub last: usize,
}

impl Lines {
    /// The lines of a position of a fact.
    fn of(position: &crate::report::Position) -> Lines {
        Lines {
            old: position.old,
            file: position.file.clone(),
            first: position.start,
            last: position.end,
        }
    }

    /// The count of the lines that the two ranges share.
    fn shared(&self, other: &Lines) -> usize {
        if self.old != other.old || self.file != other.file {
            return 0;
        }
        (self.last.min(other.last) + 1).saturating_sub(self.first.max(other.first))
    }

    /// True if this range is inside `other`.
    fn inside(&self, other: &Lines) -> bool {
        self.old == other.old && self.file == other.file && other.first <= self.first && self.last <= other.last
    }
}

/// One pair of the mapping that is not kept: its statements and the places of its two sides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairPlaces {
    pub statements: Vec<usize>,
    pub places: Vec<Lines>,
}

/// The judgment of one statement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementJudgment {
    pub number: usize,
    /// The compare results of the facts whose lines meet a pair of the statement, with their
    /// counts (`code equal`: 1).
    pub compare: BTreeMap<String, usize>,
    /// The bodies whose compiled difference belongs to the statement, each with its graph line.
    pub bodies: Vec<String>,
}

/// One compiled difference with the statements that it belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeDifference {
    pub body: String,
    pub place: String,
    /// `Direct`: a pair of a statement is in the body; `Indirect`: a pair holds a cause;
    /// `Build`: a build input changes; `Unknown`: a mismatch of the map check.
    pub class: CauseClass,
    pub statements: Vec<usize>,
    /// The dependence that names the causes, the build input, or the cause of a mismatch.
    pub by: String,
}

/// The judgment of the compiled level of a step with a tree intent file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judgment {
    pub statements: Vec<StatementJudgment>,
    pub differences: Vec<TreeDifference>,
    /// Each body with a result of the graph compare: the name, the place, and the line.
    pub bodies: Vec<(String, String, String)>,
}

/// The data of the judgment: the result of the compiled level of the step (computed as for a
/// step with no intent file), the pairs that are not kept, and the lines of each body by its
/// place (`FILE:LINE`).
pub struct Judge<'a> {
    pub report: &'a StepReport,
    pub pairs: &'a [PairPlaces],
    pub bodies: &'a BTreeMap<String, Lines>,
}

impl Judge<'_> {
    /// The judgment, or `None` when the step has no compiled level (phase 1).
    #[must_use]
    pub fn judgment(&self) -> Option<Judgment> {
        let compiled = self.report.compiled.as_ref()?;
        let differences: Vec<TreeDifference> = compiled.differences.iter().map(|difference| self.difference(difference)).collect();
        let lines: BTreeMap<&str, &str> = self
            .report
            .flow
            .iter()
            .flat_map(|flow| &flow.bodies)
            .map(|body| (body.name.as_str(), body.line.as_str()))
            .collect();
        let numbers: BTreeSet<usize> = self.pairs.iter().flat_map(|pair| pair.statements.iter().copied()).collect();
        let statements = numbers
            .into_iter()
            .map(|number| StatementJudgment {
                number,
                compare: self.compare(number),
                bodies: differences
                    .iter()
                    .filter(|difference| difference.class == CauseClass::Direct && difference.statements.contains(&number))
                    .map(|difference| {
                        let line = lines.get(difference.body.as_str()).map(|line| format!(": {line}")).unwrap_or_default();
                        format!("`{}` ({}){line}", difference.body, difference.place)
                    })
                    .collect(),
            })
            .collect();
        let bodies = self
            .report
            .flow
            .iter()
            .flat_map(|flow| &flow.bodies)
            .map(|body| (body.name.clone(), body.place.clone(), body.line.clone()))
            .collect();
        Some(Judgment {
            statements,
            differences,
            bodies,
        })
    }

    /// The statements of the pairs whose places are inside the lines of a body; with no such
    /// pair, the statements of the smallest pairs whose places hold the body (the body is a
    /// part of a node that a statement adds, removes, moves, or changes).
    fn statements_inside(&self, lines: &Lines) -> BTreeSet<usize> {
        let inside: BTreeSet<usize> = self
            .pairs
            .iter()
            .filter(|pair| pair.places.iter().any(|place| place.inside(lines)))
            .flat_map(|pair| pair.statements.iter().copied())
            .collect();
        if !inside.is_empty() {
            return inside;
        }
        let size = |pair: &PairPlaces| {
            pair.places
                .iter()
                .filter(|place| lines.inside(place))
                .map(|place| place.last - place.first)
                .min()
        };
        let smallest = self.pairs.iter().filter_map(size).min();
        self.pairs
            .iter()
            .filter(|pair| smallest.is_some() && size(pair) == smallest)
            .flat_map(|pair| pair.statements.iter().copied())
            .collect()
    }

    /// The statements of a fact: the statements of the pairs that share the most lines with
    /// the positions of the fact (none when no pair shares a line).
    fn statements_of(&self, fact: &Fact) -> BTreeSet<usize> {
        let shared = |pair: &PairPlaces| -> usize {
            fact.positions
                .iter()
                .map(|position| pair.places.iter().map(|place| place.shared(&Lines::of(position))).sum::<usize>())
                .sum()
        };
        let most = self.pairs.iter().map(shared).max().unwrap_or(0);
        self.pairs
            .iter()
            .filter(|pair| most > 0 && shared(pair) == most)
            .flat_map(|pair| pair.statements.iter().copied())
            .collect()
    }

    /// One compiled difference with its statements.
    fn difference(&self, difference: &CompiledDifference) -> TreeDifference {
        let direct = self
            .bodies
            .get(&difference.place)
            .map(|lines| self.statements_inside(lines))
            .unwrap_or_default();
        let causes: BTreeSet<usize> = match difference.class {
            CauseClass::Indirect => self.facts(&difference.causes).flat_map(|fact| self.statements_of(fact)).collect(),
            _ => BTreeSet::new(),
        };
        let (class, statements, by) = match (direct.is_empty(), difference.class, causes.is_empty()) {
            (false, _, _) => (CauseClass::Direct, direct, String::new()),
            (true, CauseClass::Build, _) => (CauseClass::Build, BTreeSet::new(), difference.by.clone()),
            (true, CauseClass::Indirect, false) => (CauseClass::Indirect, causes, difference.by.clone()),
            (true, class, _) => (CauseClass::Unknown, BTreeSet::new(), Judge::mismatch_cause(class).to_string()),
        };
        TreeDifference {
            body: difference.body.clone(),
            place: difference.place.clone(),
            class,
            statements: statements.into_iter().collect(),
            by,
        }
    }

    /// The cause of a mismatch, by the class that the compiled level gives the difference.
    fn mismatch_cause(class: CauseClass) -> &'static str {
        match class {
            CauseClass::Direct => "the compiled level finds an edit in the body, and no pair of the intent file is inside the body or holds it",
            CauseClass::Indirect => "no pair of the intent file holds a cause that the dependence data names",
            CauseClass::Build | CauseClass::Unknown => "no edit in the body, and the dependence data names no entry and no build input",
        }
    }

    /// The facts of the compiled level with the ids.
    fn facts<'f>(&'f self, ids: &'f [String]) -> impl Iterator<Item = &'f Fact> + 'f {
        self.report.facts.iter().filter(move |fact| ids.contains(&fact.id))
    }

    /// The compare results of the facts of the statement.
    fn compare(&self, number: usize) -> BTreeMap<String, usize> {
        self.report
            .facts
            .iter()
            .filter(|fact| self.statements_of(fact).contains(&number))
            .map(|fact| fact.compare.name())
            .filter(|name| !name.is_empty())
            .fold(BTreeMap::new(), |mut counts, name| {
                *counts.entry(name.to_string()).or_default() += 1;
                counts
            })
    }
}

impl Judgment {
    /// The lines of the judgment in the output of a reader, with no indent.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let count = |class: CauseClass| self.differences.iter().filter(|difference| difference.class == class).count();
        let mut out = vec![
            "judgment of each statement (the compiled level; a compiled difference belongs to the statement with a pair in its body):".to_string(),
        ];
        out.extend(self.statements.iter().flat_map(StatementJudgment::lines));
        out.push(format!(
            "map check: {} compiled difference(s): {} in a statement, {} indirect, {} with no cause in the source; {} mismatch(es)",
            self.differences.len(),
            count(CauseClass::Direct),
            count(CauseClass::Indirect),
            count(CauseClass::Build),
            count(CauseClass::Unknown)
        ));
        out.extend(
            self.differences
                .iter()
                .filter(|difference| difference.class != CauseClass::Direct)
                .map(TreeDifference::line),
        );
        out
    }
}

impl StatementJudgment {
    /// `[2] code equal (1 fact); no compiled difference in its bodies`, or the compare results
    /// and then one line for each body with a compiled difference.
    fn lines(&self) -> Vec<String> {
        let compare: Vec<String> = self
            .compare
            .iter()
            .map(|(name, count)| format!("{name} ({count} fact{})", if *count == 1 { "" } else { "s" }))
            .collect();
        let compare = if compare.is_empty() {
            "no fact of the compiled level".to_string()
        } else {
            compare.join(", ")
        };
        let head = if self.bodies.is_empty() {
            format!("  [{}] {compare}; no compiled difference in its bodies", self.number)
        } else {
            format!(
                "  [{}] {compare}; compiled differences in {} bod{}:",
                self.number,
                self.bodies.len(),
                if self.bodies.len() == 1 { "y" } else { "ies" }
            )
        };
        std::iter::once(head)
            .chain(self.bodies.iter().map(|body| format!("      {body}")))
            .collect()
    }
}

impl TreeDifference {
    /// The line of a difference that is not in a statement.
    fn line(&self) -> String {
        let statements: Vec<String> = self.statements.iter().map(|number| format!("[{number}]")).collect();
        match self.class {
            CauseClass::Indirect => format!(
                "  indirect: `{}` ({}): possible cause {} ({})",
                self.body,
                self.place,
                statements.join(", "),
                self.by
            ),
            CauseClass::Build => format!("  no cause in the source: `{}` ({}): {}", self.body, self.place, self.by),
            CauseClass::Direct | CauseClass::Unknown => format!("  ! map check mismatch: `{}` ({}): {}", self.body, self.place, self.by),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Compare;
    use crate::causes::CompiledCauses;
    use crate::report::Position;

    fn lines(old: bool, first: usize, last: usize) -> Lines {
        Lines {
            old,
            file: "src/lib.rs".into(),
            first,
            last,
        }
    }

    fn difference(body: &str, place: &str, class: CauseClass, causes: &[&str]) -> CompiledDifference {
        CompiledDifference {
            body: body.into(),
            place: place.into(),
            class,
            causes: causes.iter().map(|cause| (*cause).to_string()).collect(),
            by: "it calls a changed body".into(),
            indirect_parts: Vec::new(),
        }
    }

    fn fact(id: &str, compare: Compare, start: usize, end: usize) -> Fact {
        Fact {
            id: id.into(),
            compare,
            positions: vec![Position {
                file: "src/lib.rs".into(),
                old: false,
                start,
                end,
            }],
            ..Fact::default()
        }
    }

    #[test]
    fn each_compiled_difference_goes_to_the_statement_with_a_pair_in_its_body() {
        let report = StepReport {
            facts: vec![fact("f1", Compare::CodeDifferent, 4, 4), fact("f2", Compare::CodeEqual, 9, 11)],
            compiled: Some(CompiledCauses {
                differences: vec![
                    difference("shop::price", "src/lib.rs:3", CauseClass::Direct, &["f1"]),
                    difference("shop::bill", "src/lib.rs:20", CauseClass::Indirect, &["f1"]),
                    difference("shop::wide", "src/lib.rs:30", CauseClass::Direct, &["f3"]),
                    difference("shop::held", "src/lib.rs:52", CauseClass::Direct, &["f4"]),
                ],
                ..CompiledCauses::default()
            }),
            ..StepReport::default()
        };
        let pairs = [
            PairPlaces {
                statements: vec![1],
                places: vec![lines(true, 4, 4), lines(false, 4, 4)],
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 9, 11)],
            },
            // A pair that shares lines with the body of `shop::wide`, and neither holds it nor
            // is inside it.
            PairPlaces {
                statements: vec![3],
                places: vec![lines(false, 31, 40)],
            },
            // A pair that holds the body of `shop::held` (an added impl with the body).
            PairPlaces {
                statements: vec![4],
                places: vec![lines(false, 50, 60)],
            },
        ];
        let bodies = BTreeMap::from([
            ("src/lib.rs:3".to_string(), lines(false, 3, 5)),
            ("src/lib.rs:20".to_string(), lines(false, 20, 22)),
            ("src/lib.rs:30".to_string(), lines(false, 30, 32)),
            ("src/lib.rs:52".to_string(), lines(false, 52, 54)),
        ]);
        let judgment = Judge {
            report: &report,
            pairs: &pairs,
            bodies: &bodies,
        }
        .judgment()
        .unwrap_or_default();
        let classes: Vec<(CauseClass, Vec<usize>)> = judgment.differences.iter().map(|d| (d.class, d.statements.clone())).collect();
        assert_eq!(
            classes,
            [
                (CauseClass::Direct, vec![1]),
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Unknown, vec![]),
                (CauseClass::Direct, vec![4])
            ]
        );
        assert_eq!(judgment.statements[0].compare, BTreeMap::from([("code different".to_string(), 1)]));
        assert_eq!(judgment.statements[1].compare, BTreeMap::from([("code equal".to_string(), 1)]));
        let text = judgment.lines();
        assert!(
            text.iter()
                .any(|line| line == "  [2] code equal (1 fact); no compiled difference in its bodies"),
            "{text:?}"
        );
        assert!(
            text.iter()
                .any(|line| line.starts_with("  indirect: `shop::bill` (src/lib.rs:20): possible cause [1]"))
        );
        assert!(text.iter().any(|line| line.contains("1 mismatch(es)")));
        assert!(
            text.iter()
                .any(|line| line.starts_with("  ! map check mismatch: `shop::wide`") && line.contains("inside the body or holds it"))
        );
        // Negative: a result with no compiled level has no judgment.
        let phase1 = StepReport::default();
        assert!(
            Judge {
                report: &phase1,
                pairs: &pairs,
                bodies: &bodies
            }
            .judgment()
            .is_none()
        );
    }
}
