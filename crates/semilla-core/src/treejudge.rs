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
//!   statement with no pair in Rust code has "no code";
//! - [R154-1] the lines of the changed graph of a body show under the statements that change a
//!   token at the place of each change (`treegraph`): each change shows one time in the judgment
//!   of the step, and a line that no printed statement shows prints after the map check.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::causes::{CauseClass, ChangedCall, CompiledDifference, MadeBy};
use crate::report::{Fact, StepReport};
use crate::treegraph::{BodyLines, Rows, Shares};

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

    /// The first line of the range: `src/a.rs:3`, with `old ` before a place of the old tree.
    fn at(&self) -> String {
        format!("{}{}:{}", if self.old { "old " } else { "" }, self.file, self.first)
    }

    /// True if this range is inside `other`.
    #[must_use]
    pub fn inside(&self, other: &Lines) -> bool {
        self.old == other.old && self.file == other.file && other.first <= self.first && self.last <= other.last
    }
}

/// The dependence of a difference with no class whose body names a changed definition.
const NAMES_A_CHANGED_DEFINITION: &str = "the body names a changed definition";

/// [R147-4] The dependence of a difference whose body holds a macro call with a changed expansion.
const HELD_CALL: &str = "the expansion of a macro call in the body changes";

/// The compiled differences of a step with the statements of the pairs at the places of each
/// body, and the statements of the entries that the cause rules name for each indirect
/// difference.
struct Found<'a> {
    differences: &'a [CompiledDifference],
    direct: &'a BTreeMap<&'a str, BTreeSet<usize>>,
    entries: &'a BTreeMap<&'a str, BTreeSet<usize>>,
    /// [R142-7] The statements of the pairs inside the places of each changed definition with
    /// no compiled difference of its own, the text of its places, and the names in its places.
    defined: &'a BTreeMap<&'a str, (BTreeSet<usize>, String, &'a [String])>,
    /// [R147-4] The changed pairs of macro calls of the step.
    calls: &'a [ChangedCall],
    /// [R151-2] The pairs of the intent file that are not kept.
    pairs: &'a [PairPlaces],
}

/// [R151-2] The start of the reason of a body whose compiled code differs only in values that the
/// compiler takes from the place of the code.
pub const ONLY_POSITION: &str = "only the position changes";

/// The state of the walk over the causes of one compiled difference.
struct Walk<'a> {
    by_name: BTreeMap<&'a str, &'a CompiledDifference>,
    seen: BTreeSet<&'a str>,
    work: Vec<&'a str>,
    statements: BTreeSet<usize>,
    open: Vec<String>,
}

impl<'a> Found<'a> {
    /// [R139-3] [R141-2] The statements of the causes of an indirect difference: its own entries
    /// (a changed definition with no compiled difference, such as a type), and the walk over
    /// the changed definitions that it names. A definition with a pair at a place of its body
    /// gives its statements; a definition with no pair passes on its own causes (its entries and
    /// the definitions that it names). The second value has each definition that the walk
    /// reaches with no pair and no cause of its own.
    fn causes(&self, difference: &'a CompiledDifference) -> (BTreeSet<usize>, Vec<String>) {
        let mut walk = Walk {
            by_name: self.differences.iter().map(|other| (other.body.as_str(), other)).collect(),
            seen: BTreeSet::from([difference.body.as_str()]),
            work: difference.named.iter().map(String::as_str).collect(),
            statements: self.entries.get(difference.body.as_str()).cloned().unwrap_or_default(),
            open: Vec::new(),
        };
        while let Some(name) = walk.work.pop() {
            self.visit(&mut walk, name);
        }
        (walk.statements, walk.open)
    }

    /// One definition of the walk of [`Found::causes`].
    fn visit(&self, walk: &mut Walk<'a>, name: &'a str) {
        if !walk.seen.insert(name) {
            return;
        }
        // [R142-7] A changed definition with no compiled difference of its own gives the
        // statements of the pairs at its places. With no pair, it passes on to the definitions
        // that the names in its places resolve to.
        if let Some((found, places, names)) = self.defined.get(name).filter(|_| !walk.by_name.contains_key(name)) {
            walk.statements.extend(found.iter().copied());
            if found.is_empty() && names.is_empty() {
                walk.open.push(format!("`{name}` ({places})"));
            }
            if found.is_empty() {
                walk.work.extend(names.iter().map(String::as_str));
            }
            return;
        }
        let Some(cause) = walk.by_name.get(name).copied() else {
            return;
        };
        // [R147-4] A body that a macro call makes has the direct changes of its call.
        let own = cause.made.as_ref().map_or_else(BTreeSet::new, |made| self.call_statements(made));
        if let Some(direct) = self.direct.get(name).or(Some(&own)).filter(|direct| !direct.is_empty()) {
            walk.statements.extend(direct.iter().copied());
            return;
        }
        let entries = self.entries.get(name).cloned().unwrap_or_default();
        if entries.is_empty() && cause.named.is_empty() {
            walk.open.push(format!("`{}` ({})", cause.body, Lines::text(&cause.places)));
        }
        walk.statements.extend(entries);
        walk.work.extend(cause.named.iter().map(String::as_str));
    }

    /// [R147-4] The statements of the direct changes of each changed pair of macro calls whose call
    /// is inside a place of a body.
    fn held_calls(&self, places: &[Lines]) -> BTreeSet<usize> {
        self.calls
            .iter()
            .filter(|call| call.lines.iter().any(|lines| places.iter().any(|place| lines.inside(place))))
            .flat_map(|call| call.direct.iter().map(|(statement, _)| *statement))
            .collect()
    }

    /// [R147-2] The statements of the direct changes of the call of a made body.
    fn call_statements(&self, made: &MadeBy) -> BTreeSet<usize> {
        made.call
            .and_then(|at| self.calls.get(at))
            .map_or_else(BTreeSet::new, |call| call.direct.iter().map(|(statement, _)| *statement).collect())
    }

    /// [R147-4] A body that a macro call makes is never in a statement. When its compiled code
    /// differs, the difference is indirect: its possible causes are the direct changes of its call
    /// and the causes of the walk. With none, the cause is the changed definition that the record
    /// names, or the build input of the compiled level; else the difference is a mismatch.
    fn made(&self, difference: &CompiledDifference, made: &MadeBy) -> TreeDifference {
        let call = made.call.and_then(|at| self.calls.get(at));
        let maker = call.map_or_else(
            || "a macro call with an equal expansion makes the body".to_string(),
            |call| format!("the macro call `{}` at {} makes the body", call.call, call.place),
        );
        let (walk, open) = self.causes(difference);
        let own = self.call_statements(made);
        let walk_by = match difference.class {
            CauseClass::Indirect => difference.by.clone(),
            _ => NAMES_A_CHANGED_DEFINITION.to_string(),
        };
        let by = if walk.is_empty() { maker.clone() } else { format!("{maker}; {walk_by}") };
        let record = call.filter(|call| !call.record.is_empty());
        let (class, by) = match (own.is_empty() && walk.is_empty(), record) {
            (false, _) => (CauseClass::Indirect, by),
            (true, Some(call)) => (CauseClass::Build, format!("{maker}: {}", call.record.join("; "))),
            (true, None) if difference.class == CauseClass::Build => (CauseClass::Build, difference.by.clone()),
            (true, None) => {
                let open = if open.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; no pair of the intent file is in a changed definition that the body names: {}",
                        open.join(", ")
                    )
                };
                (CauseClass::Unknown, format!("{maker}, and no statement changes the call directly{open}"))
            }
        };
        TreeDifference {
            body: difference.body.clone(),
            place: difference.place.clone(),
            class,
            statements: own.union(&walk).copied().collect(),
            by,
            line: String::new(),
            graph: Vec::new(),
        }
    }

    /// [R147-4] A body that holds a macro call in its own code whose expansion changes has the
    /// direct changes of that call as possible causes when no pair is in the body.
    fn with_held(&self, difference: &CompiledDifference, causes: BTreeSet<usize>) -> (CompiledDifference, BTreeSet<usize>) {
        let held = self.held_calls(&difference.places);
        let class = if held.is_empty() || difference.class == CauseClass::Direct {
            difference.class
        } else {
            CauseClass::Indirect
        };
        let by = match (class == difference.class, causes.is_empty()) {
            (true, _) => difference.by.clone(),
            (false, true) => HELD_CALL.to_string(),
            (false, false) => format!("{NAMES_A_CHANGED_DEFINITION}; {HELD_CALL}"),
        };
        let causes: BTreeSet<usize> = if difference.class == CauseClass::Direct {
            causes
        } else {
            causes.union(&held).copied().collect()
        };
        let found = CompiledDifference {
            class,
            by,
            ..difference.clone()
        };
        (found, causes)
    }

    /// [R151-2] The class "no cause in the source" of a difference with no statement. A body whose
    /// code changes only by its position gets the statements that move it: each statement with a
    /// pair above a place of the body, in its file and on its side, whose places have another
    /// count of lines in the two trees.
    fn position(&self, difference: &CompiledDifference) -> (CauseClass, BTreeSet<usize>, String) {
        if !difference.by.starts_with(ONLY_POSITION) {
            return (CauseClass::Build, BTreeSet::new(), difference.by.clone());
        }
        let lines = |pair: &PairPlaces, old: bool| -> usize {
            pair.places
                .iter()
                .filter(|place| place.old == old)
                .map(|place| place.last + 1 - place.first)
                .sum()
        };
        let above = |pair: &PairPlaces| {
            pair.places.iter().any(|place| {
                difference
                    .places
                    .iter()
                    .any(|body| place.old == body.old && place.file == body.file && place.last < body.first)
            })
        };
        let movers: BTreeSet<usize> = self
            .pairs
            .iter()
            .filter(|pair| lines(pair, true) != lines(pair, false) && above(pair))
            .flat_map(|pair| pair.statements.iter().copied())
            .collect();
        let by = if movers.is_empty() {
            difference.by.clone()
        } else {
            let list: Vec<String> = movers.iter().map(|number| format!("[{number}]")).collect();
            format!("{}; moved by {}, which adds or removes lines above it", difference.by, list.join(", "))
        };
        (CauseClass::Build, movers, by)
    }

    /// One compiled difference with its statements.
    fn difference(&self, difference: &CompiledDifference) -> TreeDifference {
        if let Some(made) = &difference.made {
            return self.made(difference, made);
        }
        let direct = self.direct.get(difference.body.as_str()).cloned().unwrap_or_default();
        // [R139-3] A difference with no class whose body names a changed definition is indirect
        // by that definition.
        // [R142-7] A difference that the cause rules give no source cause ("build") is indirect
        // when it names a changed definition with a pair.
        let (causes, open) = match difference.class {
            CauseClass::Indirect | CauseClass::Unknown | CauseClass::Build => self.causes(difference),
            CauseClass::Direct => (BTreeSet::new(), Vec::new()),
        };
        let (held, causes) = self.with_held(difference, causes);
        let difference = &held;
        let (class, statements, by) = match (direct.is_empty(), difference.class, causes.is_empty()) {
            (false, _, _) => (CauseClass::Direct, direct, String::new()),
            (true, CauseClass::Build, true) => self.position(difference),
            (true, CauseClass::Indirect, false) => (CauseClass::Indirect, causes, difference.by.clone()),
            (true, CauseClass::Unknown | CauseClass::Build, false) => (CauseClass::Indirect, causes, NAMES_A_CHANGED_DEFINITION.to_string()),
            (true, class, _) => (CauseClass::Unknown, BTreeSet::new(), Judge::mismatch_cause(class, difference, &open)),
        };
        TreeDifference {
            body: difference.body.clone(),
            place: difference.place.clone(),
            class,
            statements: statements.into_iter().collect(),
            by,
            line: String::new(),
            graph: Vec::new(),
        }
    }
}

/// The verdict of a pair of bodies with an equal MIR text whose compiled code differs.
const SAME_TEXT: &str = "equal MIR text, compiled code differs";

/// One pair of the mapping that is not kept: its statements and the places of its two sides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairPlaces {
    pub statements: Vec<usize>,
    pub places: Vec<Lines>,
    /// True for the pair of a `copy` statement: its old side is the source of the copy.
    pub copy: bool,
    /// The byte range of each place in the text of its file, in the order of `places`.
    pub bytes: Vec<(usize, usize)>,
    /// True for a pair that is not kept and that a statement of code writes, removes, or
    /// carries: a statement other than `comment`, `text`, and `doc`.
    pub code: bool,
}

impl PairPlaces {
    /// True when a place of the pair is inside one of the places.
    #[must_use]
    pub fn inside(&self, places: &[Lines]) -> bool {
        self.places.iter().any(|place| places.iter().any(|lines| place.inside(lines)))
    }
}

/// [R142-3] A spotlight of a pair of a tree intent file: why the code needs the attention of the
/// reviewer, from the records of the compiler at the place of the pair.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeSpotlight {
    /// The statements of the pair.
    pub statements: Vec<usize>,
    /// The place of the pair on the side of the record.
    pub place: Lines,
    /// `spotlight`, or `public API` for a change that a different crate can see.
    pub kind: String,
    pub why: String,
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
    /// and the lines of the graph changes that the statement owns (R154-1).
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
    /// [R154-3] The graph change lines of the full diff of the body in the flow report: the
    /// judgment shows each of them one time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graph: Vec<String>,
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
    /// [R154-1] Each body with lines of its graph changes that no printed statement shows: its
    /// line, then those lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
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
        let direct = self.direct(compiled);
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
        let defined = self.defined(compiled);
        let found = Found {
            differences: &compiled.differences,
            direct: &direct,
            entries: &entries,
            defined: &defined,
            calls: &compiled.calls,
            pairs: self.pairs,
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
                line: flow
                    .get(difference.body.as_str())
                    .map(|body| body.line.clone())
                    .filter(|line| !line.is_empty())
                    .unwrap_or_else(|| TreeDifference::reason(&compiled.pairs, &difference.body)),
                graph: flow.get(difference.body.as_str()).map_or_else(Vec::new, |body| {
                    body.details.iter().filter(|line| line.starts_with("  ")).cloned().collect()
                }),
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
        let notes = self.notes(compiled);
        let shown: BTreeSet<usize> = self.statements.iter().copied().collect();
        let places: BTreeMap<&str, &[Lines]> = compiled
            .differences
            .iter()
            .map(|difference| (difference.body.as_str(), difference.places.as_slice()))
            .collect();
        // [R154-1] The lines of the graph changes of each body, given out one time for the body.
        let shares: Vec<(&TreeDifference, Shares)> = differences
            .iter()
            .filter(|difference| difference.class == CauseClass::Direct)
            .map(|difference| {
                let body = flow.get(difference.body.as_str());
                let lines = BodyLines {
                    pairs: self.pairs,
                    statements: &difference.statements,
                    places: places.get(difference.body.as_str()).copied().unwrap_or_default(),
                    shown: &shown,
                    details: body.map_or(&[][..], |body| body.details.as_slice()),
                    at: body.map_or(&[][..], |body| body.at.as_slice()),
                };
                (difference, lines.shares())
            })
            .collect();
        let mut rows = Rows {
            coded: self.pairs.iter().flat_map(|pair| pair.statements.iter().copied()).collect(),
            equal: &equal,
            notes: &notes,
            shares,
        };
        let statements = self.statements.iter().map(|&number| rows.statement(number)).collect();
        let left = rows
            .shares
            .into_iter()
            .filter_map(|(difference, shares)| difference.left(&shares.left()))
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
            left,
        })
    }

    /// [R139-1] [R143-12] [R147-4] The statements at the places of each compiled difference that
    /// can be in a statement: no body that a macro makes, and no body with an equal MIR text
    /// unless the compiled level gives it the class "direct".
    fn direct<'c>(&self, compiled: &'c crate::causes::CompiledCauses) -> BTreeMap<&'c str, BTreeSet<usize>> {
        // [R143-12] A body with an equal MIR text changes only by a changed callee: unless the
        // compiled level gives it the class "direct" (its changed callee is its own closure,
        // R124-3), it is no difference of the pairs at its place, and the walk gives its
        // statements.
        let same_text: BTreeSet<&str> = compiled
            .pairs
            .iter()
            .filter(|pair| pair.verdict == SAME_TEXT)
            .map(|pair| pair.name.as_str())
            .collect();
        compiled
            .differences
            .iter()
            .filter(|difference| difference.made.is_none())
            .filter(|difference| difference.class == CauseClass::Direct || !same_text.contains(difference.body.as_str()))
            .map(|difference| (difference.body.as_str(), self.statements_at(&difference.places)))
            .collect()
    }

    /// [R142-7] [R143-6] The statements, the places, and the names of each changed definition
    /// with no compiled difference of its own.
    fn defined<'c>(&self, compiled: &'c crate::causes::CompiledCauses) -> BTreeMap<&'c str, (BTreeSet<usize>, String, &'c [String])> {
        compiled
            .definitions
            .iter()
            .map(|(name, found)| {
                (
                    name.as_str(),
                    (
                        self.statements_held(&found.places, true),
                        Lines::text(&found.places),
                        found.names.as_slice(),
                    ),
                )
            })
            .collect()
    }

    /// [R141-4] The spotlights and the changed macro expansions of the compiled level, each with
    /// the statements of its place. A spotlight names each body that holds its place or that its
    /// place holds (an added function with its doc line). [R147-5] A changed pair of macro calls
    /// goes under the statements of its direct changes, or under the step when it has none.
    fn notes(&self, compiled: &crate::causes::CompiledCauses) -> Vec<(BTreeSet<usize>, String)> {
        let bodies = &compiled.pairs;
        let spotlights = self.report.tree_spotlights.iter().map(|spotlight| {
            let holders: BTreeSet<&str> = bodies
                .iter()
                .filter(|body| body.places.iter().any(|own| spotlight.place.inside(own) || own.inside(&spotlight.place)))
                .map(|body| body.name.as_str())
                .collect();
            let held = holders.iter().map(|name| format!("`{name}`")).collect::<Vec<String>>().join(", ");
            let text = if held.is_empty() {
                format!("{}: {} ({})", spotlight.kind, spotlight.why, spotlight.place.at())
            } else {
                format!("{}: {} (in {held})", spotlight.kind, spotlight.why)
            };
            (spotlight.statements.iter().copied().collect::<BTreeSet<usize>>(), text)
        });
        let calls = compiled.calls.iter().map(|call| {
            let statements: BTreeSet<usize> = call.direct.iter().map(|(statement, _)| *statement).collect();
            (statements, call.note(self.report.step))
        });
        spotlights.chain(calls).collect()
    }

    /// [R139-1] [R139-2] The statements of the pairs whose places are inside a place of a body;
    /// with no such pair, the statements of the smallest pairs whose places hold a place of the
    /// body (the body is a part of a node that a statement adds, removes, moves, or changes).
    fn statements_at(&self, places: &[Lines]) -> BTreeSet<usize> {
        self.statements_held(places, false)
    }

    /// The statements of the pairs inside the places; with no such pair, the statements of the
    /// smallest pairs that hold a place. [R143-6] With `code`, only a pair of code (not a
    /// container) holds: the places of a changed definition with no pair inside them (a test
    /// function in a moved file) get the statement of the node that holds them.
    fn statements_held(&self, places: &[Lines], code: bool) -> BTreeSet<usize> {
        let inside = self.statements_inside(places);
        if !inside.is_empty() {
            return inside;
        }
        let size = |pair: &PairPlaces| {
            pair.places
                .iter()
                .filter(|place| (pair.code || !code) && places.iter().any(|lines| lines.inside(place)))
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
    fn mismatch_cause(class: CauseClass, difference: &CompiledDifference, open: &[String]) -> String {
        if difference.places.is_empty() && class != CauseClass::Indirect {
            return "the records of the driver give no place for the body".to_string();
        }
        if !open.is_empty() {
            return format!(
                "no pair of the intent file is in a changed definition that the body names: {}",
                open.join(", ")
            );
        }
        // [R151-1] A difference with no class keeps the reason of the compiled level: a build
        // input changes, and no record ties the body to it.
        match class {
            CauseClass::Direct => "the compiled level finds an edit in the body, and no pair of the intent file is inside the body or holds it",
            CauseClass::Indirect => "no pair of the intent file holds a cause that the dependence data names",
            CauseClass::Unknown if !difference.by.is_empty() => difference.by.as_str(),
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
        let mut out = vec![
            "judgment of each statement (the compiled level; a compiled difference belongs to the statement with a pair in its body):".to_string(),
        ];
        out.extend(self.statements.iter().flat_map(StatementJudgment::lines));
        out.extend(self.tail());
        out
    }

    /// The lines of the judgment after the statements: the line of the map check, one line for
    /// each compiled difference that is not in a statement, and the notes at no pair.
    #[must_use]
    pub fn tail(&self) -> Vec<String> {
        let count = |class: CauseClass| self.differences.iter().filter(|difference| difference.class == class).count();
        let mut out = vec![format!(
            "map check: {} compiled difference(s): {} in a statement, {} indirect, {} with no cause in the source; {} mismatch(es)",
            self.differences.len(),
            count(CauseClass::Direct),
            count(CauseClass::Indirect),
            count(CauseClass::Build),
            count(CauseClass::Unknown)
        )];
        out.extend(
            self.differences
                .iter()
                .filter(|difference| difference.class != CauseClass::Direct)
                .map(TreeDifference::line),
        );
        out.extend(self.notes.iter().map(|note| format!("  {note}; no pair of a statement is at its place")));
        out.extend(self.left.iter().flat_map(|body| body.lines().map(|line| format!("  {line}"))));
        out
    }
}

impl StatementJudgment {
    /// The head of the judgment: `3 bodies: 2 with equal compiled code, 1 with a compiled
    /// difference`, `no body: …`, or `no code: …`.
    #[must_use]
    pub fn head(&self) -> String {
        let count = self.equal.len() + self.bodies.len();
        match (self.code, count) {
            (false, _) => "no code: no pair of the statement is in Rust code".to_string(),
            (true, 0) => "no body: no pair of the statement is in a body or holds one".to_string(),
            (true, _) => format!(
                "{count} bod{}: {} with equal compiled code, {} with a compiled difference",
                if count == 1 { "y" } else { "ies" },
                self.equal.len(),
                self.bodies.len()
            ),
        }
    }

    /// `[2] 3 bodies: 2 with equal compiled code, 1 with a compiled difference:` and one line
    /// for each body; `[2] no code: …` for a statement with no pair in Rust code.
    fn lines(&self) -> Vec<String> {
        let head = format!("  [{}] {}", self.number, self.head());
        std::iter::once(head)
            .chain(self.details().into_iter().map(|line| format!("      {line}")))
            .collect()
    }

    /// The lines of the judgment under its head, with no indent: `equal: BODY` for each body
    /// with equal compiled code, `differs: BODY` and the lines of its graph for each body with
    /// a compiled difference, and each note.
    #[must_use]
    pub fn details(&self) -> Vec<String> {
        let equal = self.equal.iter().map(|body| format!("equal: {body}"));
        let differs = self.bodies.iter().flat_map(|body| {
            let mut lines = body.lines();
            let first = lines.next().map(|line| format!("differs: {line}"));
            first.into_iter().chain(lines.map(str::to_string)).collect::<Vec<String>>()
        });
        equal.chain(differs).chain(self.notes.iter().cloned()).collect()
    }
}

impl TreeDifference {
    /// [R149-4] The name of the body in the output: a body that a tree step removes has its old
    /// name.
    pub(crate) fn shown(&self) -> &str {
        self.body.strip_suffix(crate::treebodies::REMOVED).unwrap_or(&self.body)
    }

    /// [R149-4] The reason of a difference with no line in the graph report, by the verdict of
    /// its pair: a removed body, an added body, or the difference of a pair.
    fn reason(pairs: &[crate::causes::BodyPair], body: &str) -> String {
        match pairs.iter().find(|pair| pair.name == body) {
            Some(pair) if pair.verdict == "removed" => "removed: no new body is its partner".to_string(),
            Some(pair) if pair.verdict == "added" => "added: no old body is its partner".to_string(),
            Some(pair) if pair.graph.is_empty() => format!("{}: the MIR text changes; the control flow graph keeps each point", pair.verdict),
            Some(pair) => format!("{}: the control flow graph changes", pair.verdict),
            None => "the compiled code differs; the compare gives no pair of the body".to_string(),
        }
    }

    /// The line of a difference that is not in a statement.
    fn line(&self) -> String {
        let statements: Vec<String> = self.statements.iter().map(|number| format!("[{number}]")).collect();
        match self.class {
            CauseClass::Indirect => format!(
                "  indirect: `{}` ({}): possible cause {} ({}){}",
                self.shown(),
                self.place,
                statements.join(", "),
                self.by,
                if self.line.is_empty() {
                    String::new()
                } else {
                    format!("; {}", self.line)
                }
            ),
            CauseClass::Build => format!("  no cause in the source: `{}` ({}): {}", self.shown(), self.place, self.by),
            CauseClass::Direct | CauseClass::Unknown => format!("  ! map check mismatch: `{}` ({}): {}", self.shown(), self.place, self.by),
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
    fn a_graph_change_of_a_statement_that_the_judgment_does_not_print_shows_after_the_map_check() {
        let report = StepReport {
            compiled: Some(CompiledCauses {
                differences: vec![difference("shop::price", lines(false, 3, 5), CauseClass::Direct, &[])],
                ..CompiledCauses::default()
            }),
            flow: Some(crate::report::FlowReport {
                bodies: vec![crate::report::FlowBody {
                    name: "shop::price".into(),
                    line: "graph changes: +1 call".into(),
                    details: vec!["graph changes: +1 call".into(), "  + call `a`".into()],
                    at: vec![
                        Vec::new(),
                        vec![crate::report::ChangePlace {
                            old: false,
                            file: "src/lib.rs".into(),
                            bytes: (12, 13),
                        }],
                    ],
                    ..crate::report::FlowBody::default()
                }],
                ..crate::report::FlowReport::default()
            }),
            ..StepReport::default()
        };
        let pair = |statement: usize, bytes: (usize, usize)| PairPlaces {
            statements: vec![statement],
            places: vec![lines(false, 4, 4)],
            bytes: vec![bytes],
            code: true,
            ..PairPlaces::default()
        };
        let pairs = [pair(1, (10, 20)), pair(2, (30, 40))];
        let judge = |statements: &[usize]| {
            Judge {
                report: &report,
                pairs: &pairs,
                statements,
            }
            .judgment()
            .unwrap_or_default()
            .lines()
        };
        // Statement 1 owns the change and is not printed: the change shows after the map check.
        let text = judge(&[2]);
        let at = text.iter().position(|line| line.starts_with("map check:")).unwrap_or(text.len());
        assert_eq!(
            text[at + 1..],
            [
                "  under no printed statement: `shop::price` (src/lib.rs:3): 1 line(s) of its diff",
                "        + call `a`"
            ]
        );
        // Negative: with each statement printed, the change shows under statement 1 only.
        let text = judge(&[1, 2]);
        assert_eq!(text.iter().filter(|line| line.contains("+ call `a`")).count(), 1);
        assert!(text.iter().any(|line| line.trim_start() == "1 more under [1]"), "{text:?}");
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
                ..PairPlaces::default()
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 9, 11)],
                copy: false,
                ..PairPlaces::default()
            },
            // A pair that shares lines with the body of `shop::wide`, and neither holds it nor
            // is inside it.
            PairPlaces {
                statements: vec![3],
                places: vec![lines(false, 31, 40)],
                copy: false,
                ..PairPlaces::default()
            },
            // A pair that holds the body of `shop::held` (an added impl with the body).
            PairPlaces {
                statements: vec![4],
                places: vec![lines(false, 50, 60)],
                copy: false,
                ..PairPlaces::default()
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
                ..PairPlaces::default()
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 30, 30)],
                copy: false,
                ..PairPlaces::default()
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
            ..PairPlaces::default()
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
                ..PairPlaces::default()
            },
            PairPlaces {
                statements: vec![2],
                places: vec![lines(false, 11, 11)],
                copy: false,
                ..PairPlaces::default()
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
    fn a_changed_definition_with_no_difference_gives_the_statement_of_the_pair_at_its_place() {
        let pairs = [PairPlaces {
            statements: vec![1],
            places: vec![lines(false, 2, 2)],
            ..PairPlaces::default()
        }];
        // `size` reads the layout of `shop::Item` (lines 1-3, the pair of the new field inside);
        // `total` reads `shop::TOTAL`, whose value calls the changed `shop::base`.
        let size = CompiledDifference {
            named: vec!["shop::Item".into()],
            ..difference("shop::size", lines(false, 10, 12), CauseClass::Unknown, &[])
        };
        let base = difference("shop::base", lines(false, 2, 2), CauseClass::Direct, &[]);
        let total = CompiledDifference {
            named: vec!["shop::TOTAL".into()],
            ..difference("shop::total", lines(false, 20, 22), CauseClass::Build, &[])
        };
        // Negative: a definition with no pair and no name ends the walk as a mismatch.
        let lost = CompiledDifference {
            named: vec!["shop::LOST".into()],
            ..difference("shop::lost", lines(false, 30, 32), CauseClass::Unknown, &[])
        };
        let definition = |first: usize, names: &[&str]| crate::causes::Definition {
            places: vec![lines(false, first, first + 2)],
            names: names.iter().map(|name| (*name).to_string()).collect(),
        };
        let report = StepReport {
            compiled: Some(CompiledCauses {
                differences: vec![size, base, total, lost],
                definitions: BTreeMap::from([
                    ("shop::Item".to_string(), definition(1, &[])),
                    ("shop::TOTAL".to_string(), definition(15, &["shop::base"])),
                    ("shop::LOST".to_string(), definition(40, &[])),
                ]),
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
        let classes: Vec<(CauseClass, Vec<usize>)> = judgment.differences.iter().map(|d| (d.class, d.statements.clone())).collect();
        assert_eq!(
            classes,
            [
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Direct, vec![1]),
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Unknown, vec![])
            ]
        );
        assert!(
            judgment.differences[3].by.ends_with("`shop::LOST` (src/lib.rs:40-42)"),
            "{:?}",
            judgment.differences[3]
        );
    }

    // [R147-5] A changed pair of macro calls goes under the statements of its direct changes; with
    // none, under the step.
    #[test]
    fn a_spotlight_and_a_changed_expansion_show_under_the_statement_at_their_place() {
        let pairs = [PairPlaces {
            statements: vec![1],
            places: vec![lines(false, 4, 4)],
            copy: false,
            ..PairPlaces::default()
        }];
        let spotlight = |first: usize, statements: Vec<usize>| TreeSpotlight {
            statements,
            place: lines(false, first, first),
            kind: "spotlight".into(),
            why: "unsafe code".into(),
        };
        let call = |place: &str, direct: Vec<(usize, String)>| ChangedCall {
            call: "twice!".into(),
            place: place.into(),
            command: place.into(),
            expansion: "changed".into(),
            direct,
            ..ChangedCall::default()
        };
        let report = StepReport {
            // Negative: a spotlight in no body names its place.
            tree_spotlights: vec![spotlight(4, vec![1]), spotlight(30, vec![1])],
            compiled: Some(CompiledCauses {
                // Negative: a call with no direct change shows in the section of the step.
                calls: vec![
                    call("src/lib.rs:4", vec![(1, "the input of the call changes".into())]),
                    call("src/lib.rs:40", Vec::new()),
                ],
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
                "spotlight: unsafe code (in `shop::price`)",
                "spotlight: unsafe code (src/lib.rs:30)",
                "macro call `twice!` at src/lib.rs:4: expansion changed, after [1] the input of the call changes; makes 0 item(s); texts: `semilla expand src/lib.rs:4 --step 0`"
            ]
        );
        assert_eq!(
            judgment.notes,
            [
                "macro call `twice!` at src/lib.rs:40: expansion changed, no direct change; makes 0 item(s); texts: `semilla expand src/lib.rs:40 --step 0`"
            ]
        );
    }

    // [R147-4] A body that a macro call makes is never in a statement: its difference is indirect
    // with the direct changes of its call; with none, the changed definition of the record gives
    // the class "no cause in the source"; with neither, it is a mismatch. A body with its own
    // place in a statement keeps the statement.
    #[test]
    fn a_made_body_is_indirect_by_the_direct_changes_of_its_call() {
        let pairs = [PairPlaces {
            statements: vec![1],
            places: vec![lines(false, 9, 9)],
            copy: false,
            ..PairPlaces::default()
        }];
        let made = |body: &str, call: Option<usize>| CompiledDifference {
            made: Some(MadeBy { call }),
            ..difference(body, lines(false, 9, 9), CauseClass::Direct, &[])
        };
        let report = StepReport {
            compiled: Some(CompiledCauses {
                differences: vec![
                    made("shop::first", Some(0)),
                    made("shop::second", Some(1)),
                    made("shop::third", None),
                    difference("shop::own", lines(false, 8, 10), CauseClass::Direct, &[]),
                ],
                calls: vec![
                    ChangedCall {
                        direct: vec![(1, "the input of the call changes".into())],
                        ..ChangedCall::default()
                    },
                    ChangedCall {
                        record: vec!["`pm::Named`: the crate `pm` of the macro changes".into()],
                        ..ChangedCall::default()
                    },
                ],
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
        let classes: Vec<(CauseClass, Vec<usize>)> = judgment
            .differences
            .iter()
            .map(|difference| (difference.class, difference.statements.clone()))
            .collect();
        assert_eq!(
            classes,
            [
                (CauseClass::Indirect, vec![1]),
                (CauseClass::Build, Vec::new()),
                (CauseClass::Unknown, Vec::new()),
                (CauseClass::Direct, vec![1]),
            ]
        );
        assert_eq!(judgment.statements[0].bodies.len(), 1);
    }
}
