//! The equivalence of two versions of each body (design 61, parts C, D, and E): the queries to
//! the oracle and the lines of the output.
//!
//! The oracle checks each body with an edit or a changed graph, in each checked configuration.
//! This module asks for the checks, joins the results of the configurations, and adds them to the
//! line of each body in the step section and to the details of `status --verbose`.

mod run;

pub(crate) use run::apply;

/// One check: a body in one configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub config: String,
    /// The record of each side: the name and the target.
    pub old: (String, String),
    pub new: (String, String),
}

/// The result of one check.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Verdict {
    /// [R84.1-1] The equal-MIR check of a body finds a change (design 84): the
    /// cause when the MIR text is equal (a changed callee, a changed constant), else empty.
    MirChanges(String),
    /// The equal-MIR check finds no change.
    Equivalent,
}

impl Verdict {
    fn word(&self) -> &'static str {
        match self {
            Verdict::MirChanges(_) => "MIR changes",
            Verdict::Equivalent => "equivalent",
        }
    }

    /// The rest of the text after the word, in the form of a detail (`: …`) or of the step line
    /// (` (…)`).
    fn rest(&self, step: bool) -> String {
        match self {
            Verdict::Equivalent => " (proved by equal MIR)".into(),
            Verdict::MirChanges(cause) if cause.is_empty() => String::new(),
            Verdict::MirChanges(cause) if step => format!(" ({cause})"),
            Verdict::MirChanges(cause) => format!(": {cause}"),
        }
    }

    /// True for a check that finds a change.
    pub(crate) fn changes(&self) -> bool {
        matches!(self, Verdict::MirChanges(_))
    }
}

/// The text of the results of the configurations of one body: one result if each
/// configuration agrees, else each result with its configurations (a change first).
pub(crate) fn joined(results: &[(String, Verdict)]) -> String {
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
    groups.sort_by_key(|(verdict, _)| !verdict.changes());
    if groups.len() == 1 {
        let (verdict, _) = &groups[0];
        return format!("{}{}", verdict.word(), verdict.rest(true));
    }
    groups
        .iter()
        .map(|(verdict, configs)| format!("{} in {}{}", verdict.word(), configs.join(", "), verdict.rest(true)))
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
}

/// Adds the lines of the changed instances (part B): a line in the step section.
pub(crate) fn instance_lines(outcome: &mut crate::StepOutcome, lines: &[InstanceLine]) {
    if lines.is_empty() {
        return;
    }
    let mut flow = outcome.report.flow.take().unwrap_or_default();
    for line in lines {
        flow.bodies.push(semilla_core::report::FlowBody {
            name: line.body.clone(),
            place: "no place".into(),
            line: line.text.clone(),
            details: Vec::new(),
            at: Vec::new(),
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    // rule+ R61.4-5
    // rule- R61.4-5
    #[test]
    fn the_results_of_the_configurations_join_into_one_text_when_they_agree() {
        let changes = Verdict::MirChanges("a cause".into());
        let result = |config: &str, verdict: &Verdict| (config.to_string(), verdict.clone());
        assert_eq!(
            joined(&[result("dev", &Verdict::Equivalent), result("release", &Verdict::Equivalent)]),
            "equivalent (proved by equal MIR)"
        );
        assert_eq!(
            joined(&[result("dev", &Verdict::Equivalent), result("release", &changes)]),
            "MIR changes in release (a cause); equivalent in dev (proved by equal MIR)"
        );
        assert_eq!(joined(&[result("dev", &changes)]), "MIR changes (a cause)");
        assert_eq!(joined(&[result("dev", &Verdict::MirChanges(String::new()))]), "MIR changes");
    }
}
