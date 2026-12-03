//! [R138-6] [R138-7] [R139-1] [R139-2] [R139-3] [R140-2] The judgment of each statement of a tree intent
//! file (design 138, 139). The pairs of the checked mapping are the map of the step; the compiled
//! level (the compare of the compiled code, the graph, the causes) gives the judgment and nothing
//! else:
//!
//! - the places of a body come from the records of the driver: the lines of its definition on
//!   each side, and the lines of the outermost macro call of a body from a macro expansion;
//! - a compiled difference belongs to each statement that has a pair inside a place of its body;
//!   with no such pair, to the statements of the smallest pairs that hold a place of the body;
//! - a compiled difference with no such pair and with the class "indirect" belongs to the
//!   statements at the changed definitions that it names (the walk over the chain of R128-4);
//!   a changed definition with no difference of its own (a type) gives the statements of the
//!   entries that the cause rules name;
//! - each other compiled difference is a mismatch of the map check;
//! - [R140-2] the line of a statement names its bodies: each body with equal compiled code that
//!   a pair of the statement is inside (with its proof), and each body whose compiled difference
//!   belongs to the statement (with its graph line and the lines of its changed graph); a
//!   statement with no pair in Rust code has "no code".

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
    pub(crate) fn shared(&self, other: &Lines) -> usize {
        if self.old != other.old || self.file != other.file {
            return 0;
        }
        (self.last.min(other.last) + 1).saturating_sub(self.first.max(other.first))
    }

    /// The places in the text of a line: `src/a.rs:3-9`, with `old ` before a place of the old
    /// tree, joined by `, `.
    fn text(places: &[Lines]) -> String {
        if places.is_empty() {
            return "no place".to_string();
        }
        let one = |lines: &Lines| format!("{}{}:{}-{}", if lines.old { "old " } else { "" }, lines.file, lines.first, lines.last);
        places.iter().map(one).collect::<Vec<String>>().join(", ")
    }

    /// True if this range is inside `other`.
    #[must_use]
    pub fn inside(&self, other: &Lines) -> bool {
        self.old == other.old && self.file == other.file && other.first <= self.first && self.last <= other.last
    }
}

/// The dependence of a difference with no class whose body names a changed definition.
const NAMES_A_CHANGED_DEFINITION: &str = "the body names a changed definition";

/// The compiled differences of a step with the statements of the pairs at the places of each
/// body, and the statements of the entries that the cause rules name for each indirect
/// difference.
struct Found<'a> {
    differences: &'a [CompiledDifference],
    direct: &'a BTreeMap<&'a str, BTreeSet<usize>>,
    entries: &'a BTreeMap<&'a str, BTreeSet<usize>>,
}

impl<'a> Found<'a> {
    /// [R139-3] [R141-2] The statements of the causes of an indirect difference: its own entries
    /// (a changed definition with no compiled difference, such as a type), and the walk over
    /// the changed definitions that it names. A definition with a pair at a place of its body
    /// gives its statements; a definition with no pair passes on its own causes (its entries and
    /// the definitions that it names). The second value has each definition that the walk
    /// reaches with no pair and no cause of its own.
    fn causes(&self, difference: &'a CompiledDifference) -> (BTreeSet<usize>, Vec<&'a CompiledDifference>) {
        let by_name: BTreeMap<&str, &CompiledDifference> = self.differences.iter().map(|other| (other.body.as_str(), other)).collect();
        let mut seen: BTreeSet<&str> = BTreeSet::from([difference.body.as_str()]);
        let mut work: Vec<&str> = difference.named.iter().map(String::as_str).collect();
        let mut statements = self.entries.get(difference.body.as_str()).cloned().unwrap_or_default();
        let mut open = Vec::new();
        while let Some(name) = work.pop() {
            let Some(cause) = by_name.get(name).filter(|_| seen.insert(name)) else {
                continue;
            };
            if let Some(direct) = self.direct.get(name).filter(|direct| !direct.is_empty()) {
                statements.extend(direct.iter().copied());
                continue;
            }
            let entries = self.entries.get(name).cloned().unwrap_or_default();
            if entries.is_empty() && cause.named.is_empty() {
                open.push(*cause);
            }
            statements.extend(entries);
            work.extend(cause.named.iter().map(String::as_str));
        }
        (statements, open)
    }

    /// One compiled difference with its statements.
    fn difference(&self, difference: &CompiledDifference) -> TreeDifference {
        let direct = self.direct.get(difference.body.as_str()).cloned().unwrap_or_default();
        // [R139-3] A difference with no class whose body names a changed definition is indirect
        // by that definition.
        let (causes, open) = match difference.class {
            CauseClass::Indirect | CauseClass::Unknown => self.causes(difference),
            CauseClass::Direct | CauseClass::Build => (BTreeSet::new(), Vec::new()),
        };
        let (class, statements, by) = match (direct.is_empty(), difference.class, causes.is_empty()) {
            (false, _, _) => (CauseClass::Direct, direct, String::new()),
            (true, CauseClass::Build, _) => (CauseClass::Build, BTreeSet::new(), difference.by.clone()),
            (true, CauseClass::Indirect, false) => (CauseClass::Indirect, causes, difference.by.clone()),
            (true, CauseClass::Unknown, false) => (CauseClass::Indirect, causes, NAMES_A_CHANGED_DEFINITION.to_string()),
            (true, class, _) => (CauseClass::Unknown, BTreeSet::new(), Judge::mismatch_cause(class, difference, &open)),
        };
        TreeDifference {
            body: difference.body.clone(),
            place: difference.place.clone(),
            class,
            statements: statements.into_iter().collect(),
            by,
            line: String::new(),
        }
    }
}

/// One pair of the mapping that is not kept: its statements and the places of its two sides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairPlaces {
    pub statements: Vec<usize>,
    pub places: Vec<Lines>,
    /// True for the pair of a `copy` statement: its old side is the source of the copy.
    pub copy: bool,
}

impl PairPlaces {
    /// True when a place of the pair is inside one of the places.
    #[must_use]
    pub fn inside(&self, places: &[Lines]) -> bool {
        self.places.iter().any(|place| places.iter().any(|lines| place.inside(lines)))
    }
}

/// [R140-2] The judgment of one statement, in bodies and compiled differences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementJudgment {
    pub number: usize,
    /// True when a pair of the statement is in Rust code.
    pub code: bool,
    /// The bodies with equal compiled code at the pairs of the statement, each with its proof.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equal: Vec<String>,
    /// The bodies whose compiled difference belongs to the statement, each with its graph line
    /// and the lines of its changed graph.
    pub bodies: Vec<String>,
    /// [R141-4] The spotlights and the changed macro expansions at the pairs of the statement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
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
    /// The graph line of the body.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
}

/// The judgment of the compiled level of a step with a tree intent file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judgment {
    pub statements: Vec<StatementJudgment>,
    pub differences: Vec<TreeDifference>,
    /// [R141-1] Each pair of bodies that the compare of the step compares, with its verdict and
    /// its graph changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pairs: Vec<crate::causes::BodyPair>,
    /// [R141-4] The spotlights and the changed macro expansions at no pair of a statement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// The data of the judgment: the result of the compiled level of the step (computed as for a
/// step with no intent file) and the pairs that are not kept. Each compiled difference has the
/// places of its body from the records of the driver.
pub struct Judge<'a> {
    pub report: &'a StepReport,
    pub pairs: &'a [PairPlaces],
    /// The number of each statement of the file.
    pub statements: &'a [usize],
}

impl Judge<'_> {
    /// The judgment, or `None` when the step has no compiled level (phase 1).
    #[must_use]
    pub fn judgment(&self) -> Option<Judgment> {
        let compiled = self.report.compiled.as_ref()?;
        let direct: BTreeMap<&str, BTreeSet<usize>> = compiled
            .differences
            .iter()
            .map(|difference| (difference.body.as_str(), self.statements_at(&difference.places)))
            .collect();
        // [R141-2] The entries of the cause rules of an indirect difference: a changed definition
        // with no compiled difference of its own (a type, a field) is a reason of its own.
        let entries: BTreeMap<&str, BTreeSet<usize>> = compiled
            .differences
            .iter()
            .filter(|difference| difference.class == CauseClass::Indirect)
            .map(|difference| {
                let statements = self.facts(&difference.causes).flat_map(|fact| self.statements_of(fact)).collect();
                (difference.body.as_str(), statements)
            })
            .collect();
        let found = Found {
            differences: &compiled.differences,
            direct: &direct,
            entries: &entries,
        };
        let differences: Vec<TreeDifference> = compiled.differences.iter().map(|difference| found.difference(difference)).collect();
        let flow: BTreeMap<&str, &crate::report::FlowBody> = self
            .report
            .flow
            .iter()
            .flat_map(|flow| &flow.bodies)
            .map(|body| (body.name.as_str(), body))
            .collect();
        let differences: Vec<TreeDifference> = differences
            .into_iter()
            .map(|difference| TreeDifference {
                line: flow.get(difference.body.as_str()).map_or_default(|body| body.line.clone()),
                ..difference
            })
            .collect();
        let equal: Vec<(BTreeSet<usize>, String)> = compiled
            .equal
            .iter()
            .map(|body| {
                (
                    self.statements_inside(&body.places),
                    format!("`{}` ({}): {}", body.body, body.place, body.proof),
                )
            })
            .collect();
        let notes = self.notes(&compiled.pairs);
        let coded: BTreeSet<usize> = self.pairs.iter().flat_map(|pair| pair.statements.iter().copied()).collect();
        let statements = self
            .statements
            .iter()
            .map(|&number| StatementJudgment {
                number,
                code: coded.contains(&number),
                equal: equal
                    .iter()
                    .filter(|(statements, _)| statements.contains(&number))
                    .map(|(_, line)| line.clone())
                    .collect(),
                bodies: differences
                    .iter()
                    .filter(|difference| difference.class == CauseClass::Direct && difference.statements.contains(&number))
                    .map(|difference| {
                        let details = flow.get(difference.body.as_str()).map_or(&[][..], |body| body.details.as_slice());
                        // The first detail line repeats the head of the graph line.
                        let more = details.iter().filter(|detail| !difference.line.starts_with(detail.as_str()));
                        std::iter::once(format!("`{}` ({}): {}", difference.body, difference.place, difference.line))
                            .chain(more.map(|detail| format!("    {detail}")))
                            .collect::<Vec<String>>()
                            .join("\n")
                    })
                    .collect(),
                notes: notes
                    .iter()
                    .filter(|(statements, _)| statements.contains(&number))
                    .map(|(_, note)| note.clone())
                    .collect(),
            })
            .collect();
        Some(Judgment {
            statements,
            differences,
            pairs: compiled.pairs.clone(),
            notes: notes
                .iter()
                .filter(|(statements, _)| statements.is_empty())
                .map(|(_, note)| note.clone())
                .collect(),
        })
    }

    /// [R141-4] The spotlights and the changed macro expansions of the compiled level, each with
    /// the statements of its place. A spotlight names the body that holds its place; an
    /// expansion is at the line of its macro call.
    fn notes(&self, bodies: &[crate::causes::BodyPair]) -> Vec<(BTreeSet<usize>, String)> {
        // A spotlight with no position is a note on the map of Semilla, not on the code.
        let spotlights = self
            .report
            .facts
            .iter()
            .filter(|fact| fact.spotlight && !fact.positions.is_empty())
            .map(|fact| {
                let places: Vec<Lines> = fact.positions.iter().map(Lines::of).collect();
                let holders: BTreeSet<&str> = bodies
                    .iter()
                    .filter(|body| places.iter().any(|place| body.places.iter().any(|own| place.inside(own))))
                    .map(|body| body.name.as_str())
                    .collect();
                let held = holders.iter().map(|name| format!("`{name}`")).collect::<Vec<String>>().join(", ");
                let why = fact.spotlight_why.clone().unwrap_or_default();
                let text = if held.is_empty() {
                    format!("spotlight: {why} ({})", Lines::text(&places))
                } else {
                    format!("spotlight: {why} (in {held})")
                };
                (self.statements_of(fact), text)
            });
        let expansions = self
            .report
            .flow
            .iter()
            .flat_map(|flow| &flow.expansions)
            .filter(|site| site.result != "expansion equal")
            .map(|site| {
                let (file, line) = site.place.rsplit_once(':').unwrap_or((site.place.as_str(), "0"));
                let at = Lines {
                    old: line.starts_with('-'),
                    file: file.to_string(),
                    first: line.trim_start_matches('-').parse().unwrap_or(0),
                    last: line.trim_start_matches('-').parse().unwrap_or(0),
                };
                let facts = if site.facts.is_empty() {
                    String::new()
                } else {
                    format!(": {}", site.facts.join("; "))
                };
                (
                    self.statements_at(&[at]),
                    format!("{} `{}` ({}){facts}", site.result, site.call, site.place),
                )
            });
        spotlights.chain(expansions).collect()
    }

    /// [R139-1] [R139-2] The statements of the pairs whose places are inside a place of a body;
    /// with no such pair, the statements of the smallest pairs whose places hold a place of the
    /// body (the body is a part of a node that a statement adds, removes, moves, or changes).
    fn statements_at(&self, places: &[Lines]) -> BTreeSet<usize> {
        let inside = self.statements_inside(places);
        if !inside.is_empty() {
            return inside;
        }
        let size = |pair: &PairPlaces| {
            pair.places
                .iter()
                .filter(|place| places.iter().any(|lines| lines.inside(place)))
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

    /// [R140-2] The statements of the pairs whose places are inside a place of a body. A body
    /// with equal compiled code belongs only to these statements.
    fn statements_inside(&self, places: &[Lines]) -> BTreeSet<usize> {
        self.pairs
            .iter()
            .filter(|pair| pair.places.iter().any(|place| places.iter().any(|lines| place.inside(lines))))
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

    /// The cause of a mismatch, by the class that the compiled level gives the difference.
    fn mismatch_cause(class: CauseClass, difference: &CompiledDifference, open: &[&CompiledDifference]) -> String {
        if difference.places.is_empty() && class != CauseClass::Indirect {
            return "the records of the driver give no place for the body".to_string();
        }
        if !open.is_empty() {
            let names: Vec<String> = open
                .iter()
                .map(|cause| format!("`{}` ({})", cause.body, Lines::text(&cause.places)))
                .collect();
            return format!(
                "no pair of the intent file is in a changed definition that the body names: {}",
                names.join(", ")
            );
        }
        match class {
            CauseClass::Direct => "the compiled level finds an edit in the body, and no pair of the intent file is inside the body or holds it",
            CauseClass::Indirect => "no pair of the intent file holds a cause that the dependence data names",
            CauseClass::Build | CauseClass::Unknown => "no edit in the body, and the dependence data names no entry and no build input",
        }
        .to_string()
    }

    /// The facts of the compiled level with the ids.
    fn facts<'f>(&'f self, ids: &'f [String]) -> impl Iterator<Item = &'f Fact> + 'f {
        self.report.facts.iter().filter(move |fact| ids.contains(&fact.id))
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
        out.extend(self.notes.iter().map(|note| format!("  {note}; no pair of a statement is at its place")));
        out
    }
}

impl StatementJudgment {
    /// `[2] 3 bodies: 2 with equal compiled code, 1 with a compiled difference:` and one line
    /// for each body; `[2] no code: …` for a statement with no pair in Rust code.
    fn lines(&self) -> Vec<String> {
        let count = self.equal.len() + self.bodies.len();
        let head = match (self.code, count) {
            (false, _) => format!("  [{}] no code: no pair of the statement is in Rust code", self.number),
            (true, 0) => format!("  [{}] no body: no pair of the statement is in a body or holds one", self.number),
            (true, _) => format!(
                "  [{}] {count} bod{}: {} with equal compiled code, {} with a compiled difference",
                self.number,
                if count == 1 { "y" } else { "ies" },
                self.equal.len(),
                self.bodies.len()
            ),
        };
        let equal = self.equal.iter().map(|body| format!("      equal: {body}"));
        let differs = self.bodies.iter().flat_map(|body| {
            let mut lines = body.lines();
            let first = lines.next().map(|line| format!("      differs: {line}"));
            first
                .into_iter()
                .chain(lines.map(|line| format!("      {line}")))
                .collect::<Vec<String>>()
        });
        let notes = self.notes.iter().map(|note| format!("      {note}"));
        std::iter::once(head).chain(equal).chain(differs).chain(notes).collect()
    }
}

impl TreeDifference {
    /// The line of a difference that is not in a statement.
    fn line(&self) -> String {
        let statements: Vec<String> = self.statements.iter().map(|number| format!("[{number}]")).collect();
        match self.class {
            CauseClass::Indirect => format!(
                "  indirect: `{}` ({}): possible cause {} ({}){}",
                self.body,
                self.place,
                statements.join(", "),
                self.by,
                if self.line.is_empty() {
                    String::new()
                } else {
                    format!("; {}", self.line)
                }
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

    fn difference(body: &str, place: Lines, class: CauseClass, causes: &[&str]) -> CompiledDifference {
        CompiledDifference {
            body: body.into(),
            place: format!("{}:{}", place.file, place.first),
            class,
            causes: causes.iter().map(|cause| (*cause).to_string()).collect(),
            by: "it calls a changed body".into(),
            places: vec![place],
            ..CompiledDifference::default()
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
                    difference("shop::price", lines(false, 3, 5), CauseClass::Direct, &["f1"]),
                    difference("shop::bill", lines(false, 20, 22), CauseClass::Indirect, &["f1"]),
                    difference("shop::wide", lines(false, 30, 32), CauseClass::Direct, &["f3"]),
                    difference("shop::held", lines(false, 52, 54), CauseClass::Direct, &["f4"]),
                ],
                // A body with equal compiled code that the pair of statement 2 is inside.
                equal: vec![crate::causes::EqualBody {
                    body: "shop::kept".into(),
                    place: "src/lib.rs:8".into(),
                    places: vec![lines(false, 8, 12)],
                    proof: "equal MIR text at n1 after rename-map".into(),
                }],
                ..CompiledCauses::default()
            }),
            ..StepReport::default()
        };
        let pairs = [
            PairPlaces {
                statements: vec![1],
                places: vec![lines(true, 4, 4), lines(false, 4, 4)],
                copy: false,
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 9, 11)],
                copy: false,
            },
            // A pair that shares lines with the body of `shop::wide`, and neither holds it nor
            // is inside it.
            PairPlaces {
                statements: vec![3],
                places: vec![lines(false, 31, 40)],
                copy: false,
            },
            // A pair that holds the body of `shop::held` (an added impl with the body).
            PairPlaces {
                statements: vec![4],
                places: vec![lines(false, 50, 60)],
                copy: false,
            },
        ];
        let judgment = Judge {
            report: &report,
            pairs: &pairs,
            statements: &[1, 2, 3, 4, 5],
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
        let text = judgment.lines();
        let wanted = [
            "  [1] 1 body: 0 with equal compiled code, 1 with a compiled difference",
            "  [2] 1 body: 1 with equal compiled code, 0 with a compiled difference",
            "      equal: `shop::kept` (src/lib.rs:8): equal MIR text at n1 after rename-map",
            "  [3] no body: no pair of the statement is in a body or holds one",
            "  [5] no code: no pair of the statement is in Rust code",
        ];
        assert!(wanted.iter().all(|line| text.iter().any(|found| found == line)), "{text:?}");
        // Negative: no line counts facts.
        assert!(!text.iter().any(|line| line.contains(" fact")), "{text:?}");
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
                statements: &[1],
            }
            .judgment()
            .is_none()
        );
    }

    /// The judgment of the differences with the pairs of one statement each.
    fn judge(differences: Vec<CompiledDifference>, pairs: &[PairPlaces]) -> Judgment {
        let report = StepReport {
            compiled: Some(CompiledCauses {
                differences,
                ..CompiledCauses::default()
            }),
            ..StepReport::default()
        };
        Judge {
            report: &report,
            pairs,
            statements: &[1, 2],
        }
        .judgment()
        .unwrap_or_default()
    }

    #[test]
    fn a_body_has_the_places_of_its_records_on_each_side_and_at_its_macro_call() {
        let pairs = [
            // A removed impl on the old side, and an added call on the new side.
            PairPlaces {
                statements: vec![1],
                places: vec![lines(true, 10, 20)],
                copy: false,
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 30, 30)],
                copy: false,
            },
        ];
        let removed = difference("shop::b::<impl shop::a::Cart>::make", lines(true, 11, 13), CauseClass::Direct, &[]);
        // A body that a macro makes: the span of the definition and the lines of the call.
        let made = CompiledDifference {
            places: vec![lines(false, 2, 6), lines(false, 30, 30)],
            ..difference("shop::apple", lines(false, 2, 6), CauseClass::Indirect, &[])
        };
        // Negative: a body with no place in the records is a mismatch, also inside a pair.
        let no_place = CompiledDifference {
            places: Vec::new(),
            ..difference("shop::lost", lines(true, 11, 13), CauseClass::Direct, &[])
        };
        let judgment = judge(vec![removed, made, no_place], &pairs);
        let classes: Vec<(CauseClass, Vec<usize>)> = judgment.differences.iter().map(|d| (d.class, d.statements.clone())).collect();
        assert_eq!(
            classes,
            [
                (CauseClass::Direct, vec![1]),
                (CauseClass::Direct, vec![2]),
                (CauseClass::Unknown, vec![])
            ]
        );
        assert!(judgment.differences[2].by.contains("give no place"), "{:?}", judgment.differences[2]);
    }

    #[test]
    fn the_cause_of_an_indirect_difference_is_the_statement_at_a_changed_definition_that_it_names() {
        let pairs = [PairPlaces {
            statements: vec![1],
            places: vec![lines(false, 3, 3)],
            copy: false,
        }];
        let size = difference("shop::size", lines(false, 2, 4), CauseClass::Direct, &[]);
        // `total` names `step`, which names `size`: the walk goes through `step`.
        let step = CompiledDifference {
            named: vec!["shop::size".into()],
            ..difference("shop::step", lines(false, 10, 12), CauseClass::Indirect, &[])
        };
        let total = CompiledDifference {
            named: vec!["shop::step".into()],
            ..difference("shop::total", lines(false, 20, 22), CauseClass::Indirect, &[])
        };
        // Negative: a changed definition with no pair is a mismatch that names it and its lines.
        let other = difference("shop::other", lines(false, 40, 42), CauseClass::Direct, &[]);
        let reader = CompiledDifference {
            named: vec!["shop::other".into()],
            ..difference("shop::reader", lines(false, 50, 52), CauseClass::Indirect, &[])
        };
        let judgment = judge(vec![size, step, total, other, reader], &pairs);
        let classes: Vec<(CauseClass, Vec<usize>)> = judgment.differences.iter().map(|d| (d.class, d.statements.clone())).collect();
        assert_eq!(
            classes,
            [
                (CauseClass::Direct, vec![1]),
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Unknown, vec![]),
                (CauseClass::Unknown, vec![])
            ]
        );
        assert!(
            judgment.differences[4].by.ends_with("`shop::other` (src/lib.rs:40-42)"),
            "{:?}",
            judgment.differences[4]
        );
    }

    #[test]
    fn each_reason_of_an_indirect_difference_gives_its_statement_and_a_link_with_no_pair_passes_on_its_causes() {
        let pairs = [
            // Statement 1 adds a field at line 2; statement 2 adds a value in the constructor.
            PairPlaces {
                statements: vec![1],
                places: vec![lines(false, 2, 2)],
                copy: false,
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 11, 11)],
                copy: false,
            },
        ];
        let make = difference("shop::make", lines(false, 10, 12), CauseClass::Direct, &[]);
        // `user` calls the changed `make` and drops the type with the new field (entry f1).
        let user = CompiledDifference {
            named: vec!["shop::make".into()],
            ..difference("shop::user", lines(false, 20, 22), CauseClass::Indirect, &["f1"])
        };
        // `count` reads the type (entry f1); `top` only calls `count`, which has no pair.
        let count = difference("shop::count", lines(false, 30, 32), CauseClass::Indirect, &["f1"]);
        let top = CompiledDifference {
            named: vec!["shop::count".into()],
            ..difference("shop::top", lines(false, 40, 42), CauseClass::Indirect, &[])
        };
        // Negative: a link with no pair and no cause of its own is still a mismatch.
        let lost = difference("shop::lost", lines(false, 50, 52), CauseClass::Indirect, &[]);
        let reader = CompiledDifference {
            named: vec!["shop::lost".into()],
            ..difference("shop::reader", lines(false, 60, 62), CauseClass::Indirect, &[])
        };
        let report = StepReport {
            facts: vec![fact("f1", Compare::CodeDifferent, 2, 2)],
            compiled: Some(CompiledCauses {
                differences: vec![make, user, count, top, lost, reader],
                ..CompiledCauses::default()
            }),
            ..StepReport::default()
        };
        let judgment = Judge {
            report: &report,
            pairs: &pairs,
            statements: &[1, 2],
        }
        .judgment()
        .unwrap_or_default();
        let classes: Vec<(&str, CauseClass, Vec<usize>)> = judgment
            .differences
            .iter()
            .map(|d| (d.body.as_str(), d.class, d.statements.clone()))
            .collect();
        assert_eq!(
            classes,
            [
                ("shop::make", CauseClass::Direct, vec![2]),
                ("shop::user", CauseClass::Indirect, vec![1, 2]),
                ("shop::count", CauseClass::Indirect, vec![1]),
                ("shop::top", CauseClass::Indirect, vec![1]),
                ("shop::lost", CauseClass::Unknown, vec![]),
                ("shop::reader", CauseClass::Unknown, vec![])
            ]
        );
    }

    #[test]
    fn a_spotlight_and_a_changed_expansion_show_under_the_statement_at_their_place() {
        let pairs = [PairPlaces {
            statements: vec![1],
            places: vec![lines(false, 4, 4)],
            copy: false,
        }];
        let spotlight = Fact {
            spotlight: true,
            spotlight_why: Some("unsafe block".into()),
            ..fact("f1", Compare::CodeDifferent, 4, 4)
        };
        let site = |place: &str| crate::report::ExpansionSite {
            call: "twice!(x)".into(),
            place: place.into(),
            result: "expansion changed".into(),
            ..crate::report::ExpansionSite::default()
        };
        let report = StepReport {
            facts: vec![spotlight],
            flow: Some(crate::report::FlowReport {
                // Negative: a call at no pair of a statement shows in the section of the step.
                expansions: vec![site("src/lib.rs:4"), site("src/lib.rs:40")],
                ..crate::report::FlowReport::default()
            }),
            compiled: Some(CompiledCauses {
                pairs: vec![crate::causes::BodyPair {
                    name: "shop::price".into(),
                    places: vec![lines(false, 3, 5)],
                    ..crate::causes::BodyPair::default()
                }],
                ..CompiledCauses::default()
            }),
            ..StepReport::default()
        };
        let judgment = Judge {
            report: &report,
            pairs: &pairs,
            statements: &[1],
        }
        .judgment()
        .unwrap_or_default();
        assert_eq!(
            judgment.statements[0].notes,
            [
                "spotlight: unsafe block (in `shop::price`)",
                "expansion changed `twice!(x)` (src/lib.rs:4)"
            ]
        );
        assert_eq!(judgment.notes, ["expansion changed `twice!(x)` (src/lib.rs:40)"]);
    }
}
