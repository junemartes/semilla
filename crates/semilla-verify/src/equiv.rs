//! The equivalence of two versions of each body (design 61, parts C, D, and E): the queries to
//! the oracle and the lines of the output.
//!
//! The oracle checks each body with an edit or a changed graph, in each checked configuration
//! (`semilla-smt`, `mir.rs`). This module asks for the checks, joins the results of the
//! configurations, and writes the lines: the end of the line of each body in the step section,
//! the `equivalence:` line of each fact, and the details of `status --verbose`.
//!
//! A body with more than one edit: each fact gets its own result when Semilla can isolate its
//! edit (part D). The variant of a fact is the old file with only the edits of the fact (an edit
//! of a different fact inside it keeps its old text). The oracle builds the variant and checks
//! the old body against the variant body.

use std::collections::BTreeMap;

pub use semilla_core::run::TestNote;
use semilla_syntax::Workspace;

mod run;

pub(crate) use run::apply;

/// One check: a body in one configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub config: String,
    /// The record of each side: the name and the target.
    pub old: (String, String),
    pub new: (String, String),
    /// For the check of one fact (part D): the files of the old tree that the variant changes,
    /// with their full text. The oracle checks the old body against the body of the variant.
    pub variant: Option<BTreeMap<String, String>>,
}

/// The result of one check.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Verdict {
    /// A proof: the method (`equal MIR`, `SMT`, `SMT after inlining …`).
    Equivalent(String),
    /// An exact input and the two outcomes, and the suggested test that shows it (design 75,
    /// R75.1-1).
    Different {
        input: String,
        before: String,
        after: String,
        test: TestNote,
    },
    /// No proof and no exact input: the cause.
    NotDecided(String),
    /// No check: the cause (the budget of the step, design 61.14, R61.14-6).
    NotChecked(String),
    /// [R84.1-1] The equal-MIR check of a body with no claim finds a change (design 84): the
    /// cause when the MIR text is equal (a changed callee, a changed constant), else empty. The
    /// check starts no solver, so it states no difference: a claim of the intent file asks for
    /// the full compare.
    MirChanges(String),
}

/// The result words of a check, one for each kind of verdict (R66.10-6: a cut of a line keeps
/// them).
pub(crate) fn result_words() -> Vec<&'static str> {
    let empty = String::new;
    [
        Verdict::Equivalent(empty()),
        Verdict::Different {
            input: empty(),
            before: empty(),
            after: empty(),
            test: TestNote::None,
        },
        Verdict::NotDecided(empty()),
        Verdict::NotChecked(empty()),
        Verdict::MirChanges(empty()),
    ]
    .iter()
    .map(Verdict::word)
    .collect()
}

/// The cause of a check that the budget of the step stopped (R61.14-6).
pub const BUDGET_CAUSE: &str = "the budget of the step";

/// [R77.2-3] The cause of a check that the safety time limit stopped (the text of
/// `semilla_smt::budget::SAFETY_CAUSE`): a separate cause, never the cause of the budget.
pub const SAFETY_CAUSE: &str = "the safety time limit";

/// The answer of the oracle to one query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub verdict: Verdict,
    /// The callees that the check inlined.
    pub inlined: Vec<String>,
    /// The count of the solver queries.
    pub queries: usize,
    pub millis: u128,
    /// The body-local result when the program result differs from it (design 61.10, defect
    /// 1): `same body code; changed callee: shop::tier`. Only for `status --verbose`, and for
    /// the line of a body with no other result.
    pub local: Option<String>,
}

/// One body that the walk of the reverse call graph reached (design 61.10, part A).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    /// The name of the body (the new name; the old name for a removed body).
    pub name: String,
    /// The changed callees of the body: the cause of the reach.
    pub through: Vec<String>,
    /// The chain from the body to a changed body of the step (the first path of the walk).
    pub chain: Vec<String>,
    /// The result in each configuration that checked the body.
    pub results: Vec<(String, Verdict)>,
}

/// The walk of the reverse call graph of a step (design 61.10, part A).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReachReport {
    /// The reached bodies, in the order of the walk.
    pub bodies: Vec<Reached>,
    /// The limits that stopped the walk, with the count of the callers that it did not check.
    pub stops: Vec<String>,
    /// For each changed body of the step: the reached bodies that the change can reach (each
    /// reached body that is not equivalent in each configuration, through a chain of such
    /// bodies).
    pub from: BTreeMap<String, Vec<String>>,
}

impl Reached {
    /// The text of the result (design 61.10, A3): one text if each configuration agrees, else
    /// each result with its configurations, the worst first. The second text is the fold key of
    /// the step section: the result with no input and no outcome.
    pub fn text(&self, place: &impl Fn(&str) -> (String, String)) -> (String, String) {
        let through = self.through.join(", ");
        let mut groups: Vec<(Verdict, Vec<String>)> = Vec::new();
        for (config, verdict) in &self.results {
            match groups.iter_mut().find(|(known, _)| known == verdict) {
                Some((_, configs)) => {
                    if !configs.contains(config) {
                        configs.push(config.clone());
                    }
                }
                None => groups.push((verdict.clone(), vec![config.clone()])),
            }
        }
        groups.sort_by_key(|(verdict, _)| verdict.rank());
        let one = groups.len() == 1;
        let mut texts = Vec::new();
        let mut keys = Vec::new();
        for (verdict, configs) in &groups {
            let configs = if one { String::new() } else { format!(" in {}", configs.join(", ")) };
            let (text, key) = match verdict {
                Verdict::Different { input, before, after, test } => (
                    format!(
                        "different through {through}{configs}: {}: {}{}",
                        for_input(input),
                        outcomes(before, after),
                        test_text(test, false)
                    ),
                    format!("different through {through}{configs}"),
                ),
                // A proof with each changed callee inlined (the check never treats a changed
                // callee as an effect).
                Verdict::Equivalent(_) => (
                    format!("equivalent{configs} (proved after inlining {through})"),
                    format!("equivalent{configs} (proved after inlining {through})"),
                ),
                Verdict::NotDecided(cause) => {
                    let (shown, key) = place(cause);
                    (
                        format!("reached through {through}, not decided{configs} ({shown})"),
                        format!("reached through {through}, not decided{configs} ({key})"),
                    )
                }
                Verdict::NotChecked(cause) => (
                    format!("reached through {through}, not checked{configs} ({cause})"),
                    format!("reached through {through}, not checked{configs} ({cause})"),
                ),
                Verdict::MirChanges(_) => (
                    format!("reached through {through}, MIR changes{configs}"),
                    format!("reached through {through}, MIR changes{configs}"),
                ),
            };
            texts.push(text);
            keys.push(key);
        }
        (texts.join("; "), keys.join("; "))
    }

    /// True if the body is equivalent in each configuration: the walk stops at it.
    #[must_use]
    pub fn equivalent(&self) -> bool {
        !self.results.is_empty() && self.results.iter().all(|(_, verdict)| matches!(verdict, Verdict::Equivalent(_)))
    }
}

impl Verdict {
    fn word(&self) -> &'static str {
        match self {
            Verdict::Equivalent(_) => "equivalent",
            Verdict::Different { .. } => "different",
            Verdict::NotDecided(_) => "not decided",
            Verdict::NotChecked(_) => "not checked",
            Verdict::MirChanges(_) => "MIR changes",
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Verdict::Different { .. } => 0,
            Verdict::NotDecided(_) => 1,
            Verdict::MirChanges(_) => 2,
            Verdict::NotChecked(_) => 3,
            Verdict::Equivalent(_) => 4,
        }
    }

    /// The rest of the text after the word, in the form of a fact line (`: for …`) or of the
    /// step line (` (for …)`).
    fn rest(&self, step: bool) -> String {
        match self {
            Verdict::Equivalent(method) => format!(" (proved by {method})"),
            Verdict::Different { input, before, after, test } if step => {
                format!(" ({}: {}{})", for_input(input), outcomes(before, after), test_text(test, true))
            }
            Verdict::Different { input, before, after, test } => {
                format!(": {}: {}{}", for_input(input), outcomes(before, after), test_text(test, false))
            }
            Verdict::NotDecided(cause) if step => format!(" ({cause})"),
            // A short text on each line: the step section has the line of the budget.
            Verdict::NotChecked(cause) => format!(" ({cause})"),
            Verdict::MirChanges(cause) if cause.is_empty() => String::new(),
            Verdict::MirChanges(cause) if step => format!(" ({cause})"),
            Verdict::NotDecided(cause) | Verdict::MirChanges(cause) => format!(": {cause}"),
        }
    }
}

/// The two outcomes of a different result: "before returns 7, after returns 6". R71.1-1 (the
/// element form; R68.6-3 before batch 11c): two returned arrays of one length give their
/// changed elements, not the full arrays: "before and after return arrays that differ at [2]
/// 3 → 9 (1 of 8 elements differ)".
pub(crate) fn outcomes(before: &str, after: &str) -> String {
    if let (Some(old), Some(new)) = (before.strip_prefix("returns "), after.strip_prefix("returns "))
        && let Some(change) = crate::facts::array_change(old, new)
    {
        return format!("before and after return arrays that differ at {change}");
    }
    format!("before {before}, after {after}")
}

/// [R75.1-1] The text of the suggested test of a difference after its outcomes: "; suggested
/// test `NAME`" in the step line, " (suggested test `NAME`)" in a fact line. Empty with no data
/// of the model.
fn test_text(test: &TestNote, step: bool) -> String {
    let rendered = test.text();
    if rendered.is_empty() {
        String::new()
    } else if step {
        format!("; {rendered}")
    } else {
        format!(" ({rendered})")
    }
}

/// Adds the suggested test of a result to the list of the step, once for each name.
fn add_test(tests: &mut Vec<semilla_core::run::SuggestedTest>, verdict: &Verdict) {
    let Verdict::Different {
        test: TestNote::Test(found), ..
    } = verdict
    else {
        return;
    };
    merge_test(tests, found);
}

/// [R75.1-1] Adds a test to a list: one entry for each name, with the command of each
/// configuration whose result has the test.
pub fn merge_test(tests: &mut Vec<semilla_core::run::SuggestedTest>, found: &semilla_core::run::SuggestedTest) {
    match tests.iter_mut().find(|known| known.name == found.name) {
        Some(known) => {
            for command in std::iter::once(&found.command).chain(&found.also) {
                if *command != known.command && !known.also.contains(command) {
                    known.also.push(command.clone());
                }
            }
        }
        None => tests.push(found.clone()),
    }
}

/// The words of an input: `for x = 4`, or `for each input` for a body with no parameter.
fn for_input(input: &str) -> String {
    if input == "each input" {
        "for each input".into()
    } else {
        format!("for {input}")
    }
}

/// The text of the results of the configurations of one body: one result if each
/// configuration agrees, else each result with its configurations (the worst first).
#[must_use]
pub fn joined(results: &[(String, Verdict)], step: bool, alone: bool) -> String {
    let mut groups: Vec<(Verdict, Vec<String>)> = Vec::new();
    for (config, verdict) in results {
        match groups.iter_mut().find(|(known, _)| known == verdict) {
            Some((_, configs)) => {
                if !configs.contains(config) {
                    configs.push(config.clone());
                }
            }
            None => groups.push((verdict.clone(), vec![config.clone()])),
        }
    }
    groups.sort_by_key(|(verdict, _)| verdict.rank());
    let suffix = if alone { " alone" } else { "" };
    if groups.len() == 1 {
        let (verdict, _) = &groups[0];
        return format!("{}{suffix}{}", verdict.word(), verdict.rest(step));
    }
    groups
        .iter()
        .map(|(verdict, configs)| format!("{}{suffix} in {}{}", verdict.word(), configs.join(", "), verdict.rest(step)))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The pairs of a body name and two pairs of a type text and its place.
type TypePairs = Vec<(String, (String, String), (String, String))>;

/// One body with a line in the step section, for the check.
pub(crate) struct BodyCheck {
    /// The index of the body in the step section.
    pub index: usize,
    /// The new item of the body.
    pub item: Option<String>,
    /// The MIR name of the body.
    pub name: String,
    /// Each configuration and pair of targets: the record keys of the two sides.
    pub pairs: TypePairs,
}

/// A changed instance of a generic body, or a changed candidate set of a `dyn` call (part B).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstanceLine {
    /// The generic body, or `dyn TRAIT`.
    pub body: String,
    /// The text of the line.
    pub text: String,
    /// The names that the old side and the new side have and the other side has not (the
    /// last segment of each type): a fact that names one of each is the cause.
    pub names: [Vec<String>; 2],
}

/// The names of the type arguments of an instance text (`shop::charge::<shop::Fuel>` gives
/// `Fuel`), or of a type text: the last segment of each path.
pub fn type_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut last = String::new();
    let inner = text.find("::<").map_or(text, |at| &text[at..]);
    for c in inner.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            if !word.is_empty() {
                last = std::mem::take(&mut word);
            }
            if c != ':' && !last.is_empty() {
                if last.chars().next().is_some_and(char::is_uppercase) && !out.contains(&last) {
                    out.push(last.clone());
                }
                last.clear();
            }
        }
    }
    out
}

/// Adds the lines of the changed instances (part B): a line under each fact that names an old
/// type and a new type of the line (the cause), and a line in the step section.
pub(crate) fn instance_lines(outcome: &mut crate::StepOutcome, lines: &[InstanceLine]) {
    if lines.is_empty() {
        return;
    }
    let mut flow = outcome.report.flow.take().unwrap_or_default();
    let word = |text: &str, name: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|part| part == name);
    for line in lines {
        flow.bodies.push(semilla_core::report::FlowBody {
            name: line.body.clone(),
            place: "no place".into(),
            line: line.text.clone(),
            details: Vec::new(),
            chart: None,
            list: Vec::new(),
        });
        for fact in &outcome.report.facts {
            let text = &fact.description;
            if line.names[0].iter().any(|name| word(text, name)) && line.names[1].iter().any(|name| word(text, name)) {
                let found = flow.facts.entry(fact.id.clone()).or_default();
                if !found.contains(&line.text) {
                    found.push(line.text.clone());
                }
            }
        }
    }
    outcome.report.flow = Some(flow);
}

/// [R128-1] The first words of an equal-MIR verdict whose MIR texts are equal and whose named
/// definitions change; the words of each kind that changes follow, joined by "; ".
pub const SAME_TEXT: &str = "the same MIR text; ";

/// [R124-3] The words of the changed callees of an equal-MIR verdict (R84.1-2); a list of quoted
/// body names follows.
pub const CHANGED_CALLEE: &str = "a changed callee: ";

/// [R128-2] The words of the changed drop glue of an equal-MIR verdict; a list of quoted paths of
/// the types follows.
pub const CHANGED_GLUE: &str = "a changed drop glue: ";

/// [R128-9] The words of the changed layouts of an equal-MIR verdict: the layout of a type that
/// the body reads through code from outside the workspace; a list of quoted paths of the types
/// of the workspace follows.
pub const CHANGED_LAYOUT: &str = "a changed layout: ";

/// [R124-3] The words of the changed constants of an equal-MIR verdict (R64.5-2); a list of quoted
/// constant paths follows.
pub const CHANGED_CONSTANT: &str = "a constant that it names changes or has no value to compare: ";

/// [R128-4] The words of the way of a changed callee to a changed body of the start set of the
/// closure (R84.1-2); a list of quoted ways (`k::b → k::c`) follows.
pub const CHANGED_CHAIN: &str = "the way of a changed callee to a changed body: ";

/// [R124-3] The quoted names of the kind `words` (one of [`CHANGED_CALLEE`], [`CHANGED_GLUE`], and
/// [`CHANGED_CONSTANT`]) in a verdict text that starts with [`SAME_TEXT`]: the names that the
/// check of the oracle found. A name follows the words of its kind or the ", " after a name of
/// that kind.
#[must_use]
pub fn verdict_names(verdict: &Verdict, words: &str) -> Vec<String> {
    let Verdict::MirChanges(text) = verdict else { return Vec::new() };
    let Some(list) = text.strip_prefix(SAME_TEXT) else { return Vec::new() };
    let mut inside = false;
    list.split('`')
        .enumerate()
        .filter_map(|(at, piece)| {
            if at % 2 == 0 {
                inside = piece.ends_with(words) || (inside && piece == ", ");
                return None;
            }
            inside.then(|| piece.to_string())
        })
        .collect()
}

/// The most characters of the source text of a cause.
const CAUSE_TEXT: usize = 48;

/// A cause with the source text and the line of its place (design 61.10, C2):
/// `a closure value: |x| *x > 9 (src/lib.rs:2)`; a place of the old tree has the line `-N`. The
/// second text is the cause with no place (the fold key). A cause with no mark stays.
pub fn cause_text(cause: &str, before: &Workspace, after: &Workspace) -> (String, String) {
    let Some((part, mark)) = cause.split_once(&format!(" {}", semilla_smt_mark())) else {
        return (cause.to_string(), cause.to_string());
    };
    let fields: Vec<&str> = mark.splitn(4, '|').collect();
    let [side, path, start, end] = fields[..] else {
        return (part.to_string(), part.to_string());
    };
    let workspace = if side == "o" { before } else { after };
    let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>()) else {
        return (part.to_string(), part.to_string());
    };
    let Some(text) = workspace.rust_files.get(path) else {
        return (part.to_string(), part.to_string());
    };
    let Some(piece) = text.get(start..end.max(start)) else {
        return (part.to_string(), part.to_string());
    };
    let line = text[..start].matches('\n').count() + 1;
    let mut snippet: String = piece.split_whitespace().collect::<Vec<_>>().join(" ");
    if snippet.chars().count() > CAUSE_TEXT {
        snippet = format!("{}…", snippet.chars().take(CAUSE_TEXT).collect::<String>());
    }
    let sign = if side == "o" { "-" } else { "" };
    let shown = if snippet.is_empty() {
        format!("{part} ({path}:{sign}{line})")
    } else {
        format!("{part}: {snippet} ({path}:{sign}{line})")
    };
    (shown, part.to_string())
}

/// The mark of a place in a cause of the check (`semilla-smt`, `mir.rs`).
fn semilla_smt_mark() -> &'static str {
    "@@"
}

/// Adds the lines of the walk of the reverse call graph (design 61.10, A5): the part `reached
/// bodies:` of the step section, the `reaches:` line of each fact whose body is in the start
/// set, and the reached public functions of each fact for the Markdown review.
fn reach_lines(input: &crate::StepInput, oracle: &(impl crate::BodyOracle + ?Sized), outcome: &mut crate::StepOutcome) {
    let renames: BTreeMap<String, String> = outcome.renames.items.iter().map(|(old, new)| (old.clone(), new.clone())).collect();
    let Some(report) = oracle.reach(input.step, &renames) else { return };
    if report.bodies.is_empty() && report.stops.is_empty() {
        return;
    }
    let Some(mut flow) = outcome.report.flow.take() else { return };
    let (before, after) = (input.before, input.after);
    let index = crate::checks::BodyIndex::new(&outcome.bodies, after, before);
    // The item of a MIR name: its place and its visibility.
    let item_of = |name: &str| -> Option<(&semilla_syntax::Item, bool)> {
        let path = index.item_of_name(name).unwrap_or_else(|| name.to_string());
        after
            .items
            .get(&path)
            .map(|item| (item, true))
            .or_else(|| before.items.get(&path).map(|item| (item, false)))
    };
    let place_of = |name: &str| {
        item_of(name).map_or_else(
            || "no place".to_string(),
            |(item, new)| format!("{}:{}{}", item.file, if new { "" } else { "-" }, item.line_start),
        )
    };
    let place = |cause: &str| cause_text(cause, before, after);
    for body in &report.bodies {
        // [R75.1-1] The suggested test of a reached body.
        body.results.iter().for_each(|(_, verdict)| add_test(&mut flow.tests, verdict));
        let (text, key) = body.text(&place);
        flow.reached.push(semilla_core::report::ReachedBody {
            name: body.name.clone(),
            place: place_of(&body.name),
            text,
            chain: body.chain.join(" → "),
            key,
        });
    }
    flow.reach_stops.clone_from(&report.stops);
    outcome.report.flow = Some(flow);
}

#[cfg(test)]
mod tests {
    use super::*;

    // rule+ R61.12-2
    // rule- R61.12-2
    #[test]
    fn a_cause_names_the_source_text_and_the_line_of_its_place() {
        let mut before = Workspace::default();
        let mut after = Workspace::default();
        let text = "pub fn big(v: &[u32]) -> bool {\n    v.iter().any(|x| *x > 9)\n}\n";
        before.rust_files.insert("src/lib.rs".into(), text.into());
        after.rust_files.insert("src/lib.rs".into(), text.into());
        let start = text.find("|x|").unwrap();
        let end = text.find(")\n}").unwrap();
        let cause = format!("a closure value @@o|src/lib.rs|{start}|{end}");
        assert_eq!(
            cause_text(&cause, &before, &after),
            ("a closure value: |x| *x > 9 (src/lib.rs:-2)".to_string(), "a closure value".to_string())
        );
        let cause = format!("a closure value @@n|src/lib.rs|{start}|{end}");
        assert_eq!(cause_text(&cause, &before, &after).0, "a closure value: |x| *x > 9 (src/lib.rs:2)");
        // A cause with no place stays.
        assert_eq!(cause_text("a loop", &before, &after), ("a loop".to_string(), "a loop".to_string()));
    }

    // rule+ R61.4-5
    // rule- R61.4-5
    #[test]
    fn the_results_of_the_configurations_join_into_one_text_when_they_agree() {
        let equal = Verdict::Equivalent("SMT".into());
        let different = Verdict::Different {
            input: "x = 4294967295".into(),
            before: "returns 0".into(),
            after: "panics (overflow add)".into(),
            test: TestNote::None,
        };
        assert_eq!(
            joined(&[("dev".into(), equal.clone()), ("release".into(), equal.clone())], false, false),
            "equivalent (proved by SMT)"
        );
        assert_eq!(
            joined(&[("dev".into(), different.clone()), ("release".into(), equal.clone())], false, false),
            "different in dev: for x = 4294967295: before returns 0, after panics (overflow add); equivalent in release (proved by SMT)"
        );
        assert_eq!(
            joined(&[("dev".into(), different)], true, false),
            "different (for x = 4294967295: before returns 0, after panics (overflow add))"
        );
        assert_eq!(joined(&[("dev".into(), equal)], false, true), "equivalent alone (proved by SMT)");
    }
}
