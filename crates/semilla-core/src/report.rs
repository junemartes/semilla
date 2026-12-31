//! Verification results.

use serde::{Deserialize, Serialize};

use crate::anchor::Anchor;
use crate::ops::{Category, Compare};

/// The result of one claim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ClaimStatus {
    /// The check passed. `proof` names the proof type, for example `N1` or `shape` or `smt`.
    Verified { proof: String },
    /// Evidence of a false claim.
    Refuted { reason: String },
    /// The claim explains no difference.
    Empty,
    /// Bad syntax, or the anchor does not resolve.
    Malformed { reason: String },
    /// The body proof waits for the background check (phase 2, design section 19).
    Pending { reason: String },
    /// No check ran: the step uses build code that the change set changes, and the command had
    /// `--no-build-code` (design 28).
    NotChecked { reason: String },
}

impl ClaimStatus {
    #[must_use]
    pub fn is_verified(&self) -> bool {
        matches!(self, ClaimStatus::Verified { .. })
    }
}

/// The condition effect labels (design section 8.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Narrow,
    Widen,
    Negate,
    Equivalent,
    Unrelated,
}

/// The result of one claim, with the data for the reviewer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaimResult {
    pub claim: String,
    pub step: usize,
    #[serde(flatten)]
    pub status: ClaimStatus,
    /// The category of the change of the claim. A property claim has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    /// The computed effect, for condition changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    /// An example input for the effect, for example `i = 5, n = 5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness: Option<String>,
    /// A hint for the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The source text before and after, for the reviewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The bodies with a changed MIR that the claim owns: the bodies of its edits, and the bodies
    /// that it changes with no text edit (an expanded macro, a new method).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affected: Vec<String>,
    /// For a refuted `calls-only` claim: the complete list of `calls` that makes the claim true
    /// (the entries of the agent, and the shortest module paths that cover the other external
    /// calls). The command to run again uses it. It is empty when Semilla has no such list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub complete_calls: Vec<String>,
    /// The mark of design 28 (invariant I6): the check of this claim ran the build code that
    /// step N changes. Each output shows [`build_code_mark`] with a verified claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_code: Option<usize>,
}

/// The cause of a group of changed lines with no fact (design 56.4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoFactCause {
    /// The smallest item of the tree with the lines, and the state of its tokens.
    pub cause: String,
    pub positions: Vec<Position>,
}

/// The result of one step, as each output shows it: the errors, the line diff, and the form of the
/// tree intent file of the step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepReport {
    pub step: usize,
    pub intent: String,
    /// Errors that stop the check of the step, for example a build failure.
    pub errors: Vec<String>,
    /// The count of the changed lines of the line diff of the step (design 55.4): each removed
    /// line of the old tree and each added line of the new tree. A record of an earlier version
    /// has no cover check: the count is 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub changed_lines: usize,
    /// The hunks of the line diff of the step (design 55.8): the hunks that the command
    /// [`LINE_DIFF_COMMAND`] shows between the old tree and the new tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hunks: Vec<DiffHunk>,
    /// True if git did not give the line diff: the hunks are the hunks of the diff of Semilla.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_diff: bool,
    /// The old tree and the new tree of the step, for the line diff command (design 55.8).
    /// Empty: the step has no tree identifier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff_trees: Vec<String>,
    /// Why the facts and the spotlights of a step take the names from the text (R70.1-1): the
    /// step has no name record of the compiler. One line of the step section, `names from the
    /// text: CAUSE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names_gap: Option<String>,
    /// [R138-2] The form of a step with a tree intent file (design 138): the result line of the
    /// check of the stored file and the frame of its review view. A step with it has no fact,
    /// no statement of the typed form, and no proposal. `None`: a step with no tree intent file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<crate::treeform::TreeForm>,
}

/// The working data of the compiled check of one step: the shown result, and the facts and the
/// compiled differences that the judgment of the statements reads.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepFacts {
    /// The shown result of the step.
    pub shown: StepReport,
    pub claims: Vec<ClaimResult>,
    /// The change in the number of explicit panic sites (design 5.5).
    #[serde(default)]
    pub panic_delta: i64,
    /// The estimated semver level of the public API change: `major`, `minor`, or `patch`.
    /// It comes from the syntax view, not from `cargo-semver-checks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_level: Option<String>,
    /// The public API changes that give the level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub api_changes: Vec<String>,
    /// Changes that always need the reviewer's attention: `unsafe` code, `#[cfg]` attributes,
    /// features, and build scripts (design 5.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spotlight: Vec<String>,
    /// The facts: the type-level changes that the diff determines (design 22.5). The verifier
    /// derives them; the agent writes no claim for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// The notes for the agent. A note does not reject the step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The counts of the map from the MIR elements to the lossless tree (design 40.2 and
    /// 40.3).
    #[serde(default, skip_serializing_if = "MirMapCounts::is_empty")]
    pub mir_map: MirMapCounts,
    /// [R79.1-1] The AST pass (design 79): one map entry for each changed node of the syntax
    /// diff, also for a step with no intent file. `None`: a record of an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ast: Option<AstMap>,
    /// The changed lines that are in the position of no fact (design 55.4). Each one is a
    /// defect of Semilla. The list never rejects a step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_fact: Vec<Position>,
    /// The cause of each changed line with no fact (design 56.4), for the verbose output.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_fact_causes: Vec<NoFactCause>,
    /// The changed lines that only the rule of the equal tokens (design 59, B-b) puts in a
    /// fact, by item pair, for the verbose output. The cause has the item and the lines of the
    /// two items of the pair.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equal_token_lines: Vec<NoFactCause>,
    /// The control flow graph diff of the step (design 60): only with the compiled check and a
    /// driver that writes the graphs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<FlowReport>,
    /// [R106.22-1] The compiled differences of the step, each with its cause (design 106.22).
    /// `None`: no compiled code (`--fast`, or a record of an earlier version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiled: Option<crate::causes::CompiledCauses>,
    /// [R140-1] The pairs of the tree intent file of the step (each pair, the kept ones too), for
    /// the check of the step only.
    #[serde(skip)]
    pub tree_pairs: Option<std::sync::Arc<Vec<crate::places::PairPlaces>>>,
    /// [R142-3] The spotlights of the pairs of a step with a tree intent file, by the records
    /// of the compiler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_spotlights: Vec<crate::treejudge::TreeSpotlight>,
}

/// The control flow graph diff of a step (design 60, part C).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowReport {
    /// Each body with a result: a body with an edit, and a body whose graph changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<FlowBody>,
    /// The `control flow:` lines of each fact, by the id of the fact (at most three lines and
    /// a line `… N more`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub facts: std::collections::BTreeMap<String, Vec<String>>,
    /// The bodies that a change of the step reaches through the reverse call graph (design
    /// 61.10, part A): each caller with its result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reached: Vec<ReachedBody>,
    /// The limits that stopped the walk (`the walk stopped at depth 4: 31 more callers not
    /// checked`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reach_stops: Vec<String>,
    /// The line of the budget of the equivalence check (design 61.14, R61.14-6): `the
    /// equivalence check stopped after 60 s: 41 bodies not checked; semilla status --verbose`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equivalence_stop: Option<String>,
    /// The `reaches:` line of each fact whose body is in the start set of the walk, by the id
    /// of the fact, and the reached public functions of the fact (name and place) for the
    /// Markdown review.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub reaches: std::collections::BTreeMap<String, (String, Vec<(String, String)>)>,
    /// The `expansion:` lines of each fact, by the id of the fact (design 63, R63.3-3): the
    /// changed expansions that the fact owns, folded, at most three lines and a line `… N more`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expansion_lines: std::collections::BTreeMap<String, Vec<String>>,
    /// Each macro call whose expansion the step changes, adds, or removes (design 63).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expansions: Vec<ExpansionSite>,
    /// The count of the macro calls with an equal expansion (design 63).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub expansions_equal: usize,
    /// [R98.2-2] The graph part of each entry of the map (design 98), by the id of the fact.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub entries: std::collections::BTreeMap<String, EntryGraph>,
    /// [R98.4-1] The graph changes of each body that no entry has (design 98): a line of the
    /// section "compiled code that changes with no edit".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_entry: Vec<NoEntryGraph>,
    /// [R98.5-1] The counts of the coverage line and the entry of each graph change (design 98).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<FlowCover>,
}

/// [R98.2-2] The graph part of one entry of the map (design 98): the words of design 60 for the
/// graph changes of the entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryGraph {
    /// `graph changes`, `same structure`, `same graph`, or `no change after the check`.
    pub word: String,
    /// The short form of the graph changes: `+1 branch (`x > 0`), +1 bounds check (implicit), +2
    /// arrows`. Empty: no graph change.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// The count of the graph changes of the entry (each point and each arrow).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub changes: usize,
    /// [R98.3-1] The count of the implicit graph changes of the entry.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub implicit: usize,
    /// [R98.6-1] The count of the graph changes that the check of the transformation of the
    /// entry explains (the entry lists none of them).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub explained: usize,
    /// The words of the check that explains them: `the extract of `F``, `the equal MIR at `n2``.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
}

/// [R98.4-1] The graph changes of one body that no entry has (design 98): a body with no changed
/// node and no entry of the section "compiled code that changes with no edit" (R92.4-1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoEntryGraph {
    /// The body in the output and its place.
    pub body: String,
    pub place: String,
    /// The short form of the graph changes, and their count.
    pub summary: String,
    pub changes: usize,
    /// The entries whose list of affected bodies has the body (the compiled code of the body).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    /// The lines of the graph changes (the short form), at most [`FLOW_NO_ENTRY_LINES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

/// The most lines of the graph changes of a body with no entry in a short output.
pub const FLOW_NO_ENTRY_LINES: usize = 3;

/// [R98.5-1] The counts of the control-flow part of the coverage line (design 98), and the entry
/// of each graph change for the full text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowCover {
    /// The count of the graph changes of the step.
    pub total: usize,
    /// The graph changes in the entries that are not in the section "compiled code that changes
    /// with no edit", and the implicit and the explained changes among them.
    pub entries: usize,
    pub implicit: usize,
    pub explained: usize,
    /// The graph changes in the section "compiled code that changes with no edit" (R92.4-1): its
    /// entries and the bodies with no entry (R98.4-1).
    pub no_edit: usize,
    /// One line for each graph change: ``+ branch `x > 3` (src/lib.rs:4) in `shop::f`: in f1``.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<String>,
}

/// One macro call whose expansion the step changes (design 63, part B).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpansionSite {
    /// The source text of the call: `fee!(v)`, or the name of a derive.
    pub call: String,
    /// The place of the call in the syntax tree: `shop::price/tail`.
    pub at: String,
    /// `FILE:LINE` of the call (a line `-N` is in the old tree).
    pub place: String,
    /// The definition: `macro_rules! fee` (src/lib.rs:2), or `derive PartialEq` (crate core).
    pub definition: String,
    /// `expansion changed`, `expansion added`, or `expansion removed`.
    pub result: String,
    /// The checked configurations with this result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configs: Vec<String>,
    /// The facts of the normal compare of the two expansions, each with its category.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    /// The cause: the changed definitions of the chain, or the changed input.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cause: String,
    /// The ids of the facts that own the change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    /// The line diff of the expanded code (`- `, `+ `, and `  ` lines), with a limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff: Vec<String>,
    /// The key of the fold: equal keys are one line in the short views.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// The line of the control flow section of each body at the call (the body that holds the
    /// call, and each body that the expansion makes): its graph result and its equivalence
    /// (design 61). The compiled check of the expanded code is the check of these bodies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<String>,
}

/// One body that the walk of the reverse call graph reached (design 61.10, part A).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachedBody {
    /// The MIR name of the body.
    pub name: String,
    /// The place of the body: `FILE:LINE`, or `no place`.
    pub place: String,
    /// The result: `different through shop::tier: …`, `equivalent (proved after inlining
    /// shop::tier)`, or `reached through shop::tier, not decided (…)`.
    pub text: String,
    /// The chain from the body to a changed body of the step (`shop::bill → shop::cost →
    /// shop::tier`).
    pub chain: String,
    /// The fold key of the step section: the result with no input and no outcome.
    pub key: String,
}

/// The result of one body in the control flow section of a step (design 60, C2).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowBody {
    /// The MIR name of the body.
    pub name: String,
    /// The place of the body: `FILE:LINE`.
    pub place: String,
    /// The line of the step section after the place: the result and its summary.
    pub line: String,
    /// The full diff for `status --verbose`: a line for each result and a line for each
    /// changed point and each arrow that is not shared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    /// [R154-1] The places of each line of `details`, in the same order: the places of the graph
    /// change of the line (a point, its pair, or the ends of an arrow), each as the span of the
    /// MIR statement or terminator, or as the outermost macro call when the span is in an
    /// expansion. A result line and a change with no place have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<Vec<ChangePlace>>,
    /// The diff list of the Markdown review: each changed point and each arrow that is not
    /// shared, with the place of its first point (`FILE:LINE`, `FILE:-LINE` on the old side).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<(String, String)>,
}

/// [R154-1] The place of a graph change: the side, the file, and the byte range in the text of
/// the file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangePlace {
    /// True for a place of the old tree.
    pub old: bool,
    pub file: String,
    pub bytes: (usize, usize),
}

/// The line diff command of a step (design 55.8). The two last arguments are the old tree and
/// the new tree. The options make the result independent of the configuration of the user.
/// Decided by Claude: the algorithm and the indent heuristic are the defaults of git.
pub const LINE_DIFF_COMMAND: &str = "git diff -U0 --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic --no-renames --no-ext-diff --no-textconv --no-relative --text --no-color";

/// One hunk of the line diff of a step (design 55.8), with the numbers of the hunk header of
/// git: `@@ -OLD_START,OLD_COUNT +NEW_START,NEW_COUNT @@`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub file: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
}

impl DiffHunk {
    /// The start and the count of one side.
    #[must_use]
    pub fn side(&self, old: bool) -> (usize, usize) {
        if old {
            (self.old_start, self.old_count)
        } else {
            (self.new_start, self.new_count)
        }
    }

    /// The lines of one side: the first line and the line after the last line.
    #[must_use]
    pub fn range(&self, old: bool) -> (usize, usize) {
        let (start, count) = self.side(old);
        if count == 0 { (start + 1, start + 1) } else { (start, start + count) }
    }

    /// The header as git prints it. Git does not print a count of 1.
    #[must_use]
    pub fn header(&self) -> String {
        let part = |start: usize, count: usize| if count == 1 { start.to_string() } else { format!("{start},{count}") };
        format!(
            "@@ -{} +{} @@",
            part(self.old_start, self.old_count),
            part(self.new_start, self.new_count)
        )
    }
}

/// A range of lines of one file (design 55.2): the place of an edit in the line diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Position {
    pub file: String,
    /// True for lines of the old tree (a deleted text). False for lines of the new tree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub old: bool,
    /// The first line, from 1.
    pub start: usize,
    /// The last line.
    pub end: usize,
}

impl Position {
    /// The positions in order, with no line twice: ranges that touch are one range.
    #[must_use]
    pub fn normal(mut positions: Vec<Position>) -> Vec<Position> {
        positions.sort();
        let mut out: Vec<Position> = Vec::new();
        for position in positions {
            match out.last_mut() {
                Some(last) if last.file == position.file && last.old == position.old && position.start <= last.end + 1 => {
                    last.end = last.end.max(position.end);
                }
                _ => out.push(position),
            }
        }
        out
    }
}

/// [R79.1-1] The state of one changed node in the map of the AST pass (design 79).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AstState {
    /// An anchor of a claim maps the node (R79.2-3).
    Claim,
    /// The matcher of G2 or a rule of Semilla maps the node (R79.3-1 to R79.3-5).
    Semilla,
    /// No anchor and no rule maps the node: a request to the agent (R79.5-1).
    NotMapped,
}

/// [R79.1-1] One changed node of the AST diff and its one map entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstEntry {
    /// The change of the node: `added`, `removed`, `changed`, `moved`.
    pub change: String,
    /// The kind of the node: `item`, `statement`, `docs`, `attributes`, …
    pub node: String,
    /// The anchor of the node (`shop::f/S2`, `shop::Cart.items`), the new side first.
    pub at: String,
    /// The place of the node: `FILE:LINE`.
    pub place: String,
    pub state: AstState,
    /// What maps the node: the ids of the claims, or the key of Semilla.
    pub by: String,
    /// The identity of the rule that decides the entry (`R79.3-1`).
    pub rule: String,
    /// The text of the node before and after the step (empty on the side with no node).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after: String,
    /// [R79.5-1] The claim template for a node that is not mapped, or the cause why it has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub template: String,
    /// [R90.2-1] The kind of the node from the MIR alignment (design 90). `None`: a record of
    /// an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EntryKind>,
    /// [R90.2-6] True if the node has no MIR element.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub syntax_only: bool,
    /// [R90.3-1] The entry that holds the node (`f3`), or a claim of `--claim` (its id).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
}

/// [R79.1-1] The map of the AST pass of a step (design 79).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstMap {
    /// [R79.1-1] The count of the changed nodes of the syntax diff (each edit of a node of a
    /// tree), counted apart from the entries: the case runner checks that each node has exactly
    /// one entry.
    #[serde(default)]
    pub nodes: usize,
    /// One entry for each changed node, in the order of the syntax diff (the node `nI` is the
    /// entry `I`).
    pub entries: Vec<AstEntry>,
    /// [R79.2-2] The errors of the check of the anchors: `ID FILE:LINE:COLUMN: message`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// [R102.9-2] The notes of the AST pass for the step output: a statement `#[new]` or
    /// `#[removed]` that maps no node (D6).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// [R79.2-1] The anchors of the claims: `ID: KIND OLD → NEW`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<String>,
    /// Why the claims give no anchor (the step has intent files, and no compiled claims).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<String>,
}

/// The counts of the map from the MIR elements that differ to the nodes and the edits of a
/// step (design 40.2 and 40.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirMapCounts {
    /// The ranges that do not start and end at a token boundary of the tree.
    #[serde(default)]
    pub errors: usize,
    /// The first map errors: `FILE:LINE:COLUMN (bytes START..END)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    /// The changed MIR elements of the bodies, by their cause (design 45): the names of
    /// [`CAUSES`].
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub causes: std::collections::BTreeMap<String, usize>,
}

/// The causes of a changed MIR element (design 45), in the order of the status line: the kept
/// rules (a jump with no value, glue at the end of a block), and no cause.
pub const CAUSES: &[&str] = &["jump", "glue", "none"];

impl MirMapCounts {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == MirMapCounts::default()
    }
}

pub(crate) fn is_zero<T: Default + PartialEq>(count: &T) -> bool {
    *count == T::default()
}

/// The bodies of a pair entry under the name map: the count compared and the count whose
/// compiled code differs (R120.3-1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairBodies {
    pub differ: usize,
    pub compared: usize,
}

/// One derived fact: the difference in one part of a paired entity (design 22.5).
// Each bool is a key of the stored record and of the JSON output.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    /// The fact ID in the step, for example `f1`.
    pub id: String,
    /// The entity and the part, for example `shop::Account.balance` or `shop::f/sig/param[a]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Anchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The lines of the edit of the fact in the line diff of the step (design 55.2), in order.
    /// Empty for a fact with no edit of its own (an `indirect` fact), and in a record of an
    /// earlier version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<Position>,
    /// The part: `type`, `visibility`, `member added`, `parameter`, `return type`, …
    pub part: String,
    pub description: String,
    /// The origin of the fact (design 54.5). `derived`: Semilla filled the fact in from the
    /// diff. `stated`: Semilla computed the fact from the diff, and a checked fact of the agent
    /// covers each place of it.
    pub status: String,
    /// The category (design 35): the kind of change that the text shows. A record with no
    /// category is a record of an older Semilla: it gives an error.
    pub category: Category,
    /// The compare result (design 35): an observation of the compiled code. It is no verdict.
    /// A fact of a step with no compiled check has no such field (design 50).
    #[serde(default = "Compare::off", skip_serializing_if = "Compare::is_off")]
    pub compare: Compare,
    /// The bodies of a pair entry that the compare checks under the name map (R120.3-1). The
    /// tag of the entry reads this count, and the mismatch mark reads only `compare`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_bodies: Option<PairBodies>,
    /// The bodies whose MIR changed (design 22.6, F5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affected: Vec<String>,
    /// Why the fact needs the reviewer's attention (empty: no spotlight).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotlight_why: Option<String>,
    /// True if the fact is in the spotlight. Then it needs a reason from the agent.
    #[serde(default)]
    pub spotlight: bool,
    /// [R130-18] The spotlight is on Rust code. A reason (a text) confirms
    /// nothing here: the fact keeps no reason.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rust_code: bool,
    /// [R130-18] Each cause of the spotlight is not about the text of the file: a mode, a
    /// symbolic link, a submodule. No form states such a cause, so a fact with this mark and no
    /// changed line of Rust text is off Rust code, and its reason stays valid (R130-2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file_cause: bool,
    /// The reason of the agent (`semilla reason`), free text for the reviewer. It is not verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The key that the agent gave for the reason, when it is the path of the item and not the
    /// exact key of this fact (batch 5x, part D).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_key: Option<String>,
    /// The path of the item of the fact, when a reason with this path as its key covers the
    /// fact (design 36.5). The command to run again gives this key one time for the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_item: Option<String>,
    /// The forced edits at other sites, grouped by the inserted or removed text (design 22.6).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<SiteGroup>,
    /// The content change of a file fact: a line diff with a size limit, or "binary, N bytes".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// The bodies with a site of the fact whose MIR is equal. They are not in
    /// `affected`. So each body of a site is in one of the two lists (trial 4, D14).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equal_sites: Vec<String>,
    /// A note for the reader: the cause of the result `no compare`, the checked configurations
    /// with equal and with different compiled code, a build condition that Semilla did not
    /// check (design 35.5). The note asks for no reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The count of the other facts of the step with an edit in the body of this fact, when
    /// the compiled code of that body changed (design 36.5). The compare result is a result of
    /// the edits together. Each output shows [`Fact::other_edits_text`] after the bodies.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub other_edits: usize,
    /// True if a changed body of the fact has an `unsafe` block or is an `unsafe fn` (design
    /// 36.5). Each output shows [`UNSAFE_LINE`] with the fact. The line asks for no reason.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsafe_code: bool,
    /// The mark of design 28 (invariant I6): the check of this fact ran the build code that
    /// step N changes. Each output shows [`build_code_mark`] with a result `code equal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_code: Option<usize>,
    /// True if the fact is a change of build code (design 28). Each output shows such a fact
    /// first in its step, with its diff.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub build_code_change: bool,
    /// The full list of the causes of a "build input" spotlight (design 37.14). The spotlight
    /// text shows at most [`CAUSE_LIMIT`] causes. `semilla status --verbose` shows each cause.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<String>,
    /// The count of the spotlights that the kind reason of this fact covers (design 37.19), or
    /// 0 for a fact with no kind reason. The key of the reason is `kind:KIND`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reason_covers: usize,
    /// The branch mark (design 40.4): the MIR elements that the edits of the fact own change
    /// the branch structure of the compiled code. Each output shows `branches: TEXT`. The mark
    /// is not a mismatch mark, and it asks for no reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches: Option<String>,
    /// True if each place of the fact is in a test or in a bench (design 54.5). The agent
    /// writes no fact for such a place, and the gap list does not have it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub test: bool,
    /// The comments of the nodes of the fact (design 58): the comments of each node from the
    /// changed node up to its item. Empty for a fact that does not make its item a changed
    /// item, and in a record of an earlier version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<RelatedComment>,
    /// [R90.3-1] The kind of the entry of the map of the diff (design 90). `None`: a record of
    /// an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EntryKind>,
    /// [R90.3-1] The source of the entry: the statements that give it (`a1`: a fact of the
    /// agent, `i2`: a claim of an intent file). Empty: Semilla gives the entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<String>,
    /// [R90.3-1] The check of the entry: the rule that checked it, and what holds.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    /// [R106.21-2] The length in bytes of the start of `check` that the kind of the nodes gives
    /// (the rule and what holds). The rest of `check` is the labels of this entry. 0: the check
    /// has no such start.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub check_head: usize,
    /// [R90.3-1] The changed nodes of the entry: the numbers `nI` of the map (the order of the
    /// syntax diff). Empty for an entry with no node (a file, the compiled code of a body with
    /// no edit, a line of the public API).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<usize>,
    /// [R90.2-6] True if no node of the entry has a MIR element: the matcher of today gives the
    /// entry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub syntax_only: bool,
    /// [R90.5-2] True for a real edit that no statement of the agent names. The step passes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_stated: bool,
    /// [R94.3-2] [R94.4-3] The cause of the mark "the order can matter" (design 94): a
    /// transformation (an extracted or an inlined variable, a new order of parts) whose parts
    /// depend on each other. Such an entry is a real edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    /// [R97.8-1] The template of the closure form of `#[rewrite]` for the entry (design 97):
    /// ``template: `…` `` after the gate of R87.1-1, or `no template: CAUSE`. A "not mapped" entry
    /// and a group of the repeated edits have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// [R119-10] Each difference of expanded code that an edit of the entry gives and that no
    /// fact covers: a consequence (G2) or an open difference (G3), one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expanded: Vec<String>,
}

/// [R90.2-1] The kind of an entry of the map of the diff (design 90).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// The text changes and the MIR does not (a renamed local, a new layout, another sugar
    /// form).
    SameCode,
    /// A definition gets a new name.
    Rename,
    /// A node goes to another place.
    Move,
    /// An old node becomes a different new node: its MIR changes.
    Replace,
    /// A new node with no old partner.
    Add,
    /// An old node with no new partner.
    Delete,
    /// A signature, a field, or a variant changes.
    TypeChange,
    /// The alignment has no unique answer for the node (R90.6-1).
    NotMapped,
    /// [R94.1-1] [R94.3-1] A region of a body becomes a new function or a new variable: the MIR
    /// of the callee put in at the call is the MIR of the old region (design 94).
    Extract,
    /// [R94.2-1] [R94.3-1] The reverse of an extract: a call or a variable becomes its code.
    Inline,
    /// [R94.4-1] [R94.4-2] The same parts in another order: statements, arms, fields, variants,
    /// items.
    Reorder,
}

impl EntryKind {
    /// True for a real edit: "replace", "add", "delete", and "type change". The other kinds are
    /// transformations that the check explains fully.
    #[must_use]
    pub fn is_real(self) -> bool {
        matches!(self, EntryKind::Replace | EntryKind::Add | EntryKind::Delete | EntryKind::TypeChange)
    }
}

impl Fact {
    /// [R90.5-1] The section of the entry in the list of the entries: 0 for a real edit, 1 for
    /// compiled code that changes with no edit, 2 for a node that is not mapped, 3 for a
    /// transformation, and 4 for an entry that is syntax only. `None`: a fact with no kind.
    #[must_use]
    pub fn section(&self) -> Option<usize> {
        let kind = self.kind?;
        Some(if self.no_edit() {
            1
        } else if kind == EntryKind::NotMapped {
            2
        } else if self.syntax_only {
            4
        } else if kind.is_real() || self.order.is_some() {
            // [R94.3-2] [R94.4-3] A transformation whose parts depend on each other is a real
            // edit.
            0
        } else {
            3
        })
    }

    /// [R92.4-1] True for an entry with no edit of its own (design 92): no changed node, no
    /// changed line, and no file edit. Such an entry is the compiled code of a body with no edit
    /// at its place, or a line of the public API of a pair. It is not a real edit. A new layout
    /// (equal tokens) is a transformation, and the fact of a pair (the part `identity`) is the
    /// entry of the pair (R90.2-5): the syntax diff under the name map has no node of the name.
    #[must_use]
    pub fn no_edit(&self) -> bool {
        let file_edit = self.at.is_none() && self.file.is_some();
        self.kind.is_some_and(|kind| kind != EntryKind::SameCode)
            && self.nodes.is_empty()
            && self.positions.is_empty()
            && !file_edit
            && self.part != "identity"
    }

    /// [R90.3-1] True for an entry that counts as a real edit in the coverage line: an entry of
    /// the section "real edits" (a real kind, not syntax only, with a changed node, a changed
    /// line, or a file edit of its own; R92.4-1).
    #[must_use]
    pub fn counts_as_real(&self) -> bool {
        self.section() == Some(0)
    }
}

/// The state of a comment of a changed item (design 58.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentState {
    /// The text of the comment is equal in the old item and in the new item.
    #[default]
    NoEdit,
    /// The step changed the text. A fact of the step has the lines of the comment.
    Changed,
    /// The comment is new in this step. A fact of the step has its lines.
    Added,
    /// The step removed the comment. A fact of the step has its lines.
    Removed,
    /// Semilla found no equal comment in the other tree and no fact with the lines.
    NoPair,
    /// The text of the comment is equal in the old item and in the new item, and a `docs`
    /// fact of the step has a line of the comment: the comment is at a different place.
    Moved,
}

/// One comment of a node of a fact (design 58).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedComment {
    /// The place of the comment at its node: ``docs of `shop::price` ``, `comment above line 4`.
    pub place: String,
    pub state: CommentState,
    /// The full text of the comment, from the tokens of the syntax tree. Each line of the
    /// comment is one line of the text.
    pub text: String,
    /// The lines of the comment: in the new tree, or in the old tree for a removed comment.
    pub position: Position,
    /// The facts of the step that have the lines of a comment with an edit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
}

impl Fact {
    /// The exact key of the reason of this fact: its anchor, or its part.
    #[must_use]
    pub fn reason_place(&self) -> String {
        self.at.as_ref().map_or_else(|| self.part.clone(), std::string::ToString::to_string)
    }

    /// True if the description names each place of a site group (a fold of equal type changes:
    /// "type `u32` → `u64` in 8 places: …"). A view does not show the sites of the group again.
    /// True for a fact of a doc comment change with no doc test. A doc comment has no MIR.
    #[must_use]
    pub fn is_doc(&self) -> bool {
        self.category == Category::Docs
            && self.part == "edit"
            && ["changed docs", "added docs", "removed docs"]
                .iter()
                .any(|start| self.description.starts_with(start))
    }

    #[must_use]
    pub fn names_sites(&self, group: &SiteGroup) -> bool {
        self.description.starts_with(&format!("{} in ", group.edit))
    }

    /// True if the fact is the fold of the sites of the group: its description has the count
    /// and the text of the group ("3 site(s): changed path `a` → `b`"). A view shows the text
    /// one time, then the anchors (batch 5x, part E).
    #[must_use]
    pub fn folds(&self, group: &SiteGroup) -> bool {
        ["site(s)", "bodies"]
            .iter()
            .any(|what| self.description.starts_with(&format!("{} {what}: {}", group.sites.len(), group.edit)))
    }
}

/// The sites of a fact that have the same forced edit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteGroup {
    /// The forced edit, for example "add the argument `None`".
    pub edit: String,
    pub sites: Vec<Anchor>,
}

impl StepReport {
    /// True for a step with no error.
    #[must_use]
    pub fn accepted(&self) -> bool {
        self.errors.is_empty()
    }

    /// The lines that tell how to get the hunks of the step (design 55.8): the line diff
    /// command with the two trees of the step. If git gave no line diff, the hunks are the hunks
    /// of the diff of Semilla, one line for each hunk.
    #[must_use]
    pub fn hunk_lines(&self) -> Vec<String> {
        if self.hunks.is_empty() {
            return Vec::new();
        }
        if !self.own_diff {
            let trees = match &self.diff_trees[..] {
                [old, new] => format!("{old} {new}"),
                _ => "OLD_TREE NEW_TREE".to_string(),
            };
            return vec![format!("hunks: `{LINE_DIFF_COMMAND} {trees}`")];
        }
        let head = format!(
            "hunks: git gave no line diff of this step; the {} hunk(s) are the hunks of the line diff of Semilla:",
            self.hunks.len()
        );
        let hunks = self.hunks.iter().map(|hunk| format!("  {} {}", hunk.file, hunk.header()));
        std::iter::once(head).chain(hunks).collect()
    }
}

/// The result of the full change set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub steps: Vec<StepReport>,
    /// Errors in the groups and subgroups.
    pub organization: Vec<String>,
    /// Warnings that do not reject the change set.
    pub warnings: Vec<String>,
    /// The lines at the top of each output: the base commit of the change set and its Semilla
    /// check (design 25.2). The CLI computes them from git at the time of the output.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// `syntax` for a phase 1 report (no compare yet), `full` for a phase 2 report.
    #[serde(default)]
    pub phase: String,
    /// The build code that the change set changes, if it changes some (design 28).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_code: Option<BuildCodeNote>,
    /// The build configurations that the body checks used (design 8.12). `None` for a report
    /// with no body check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configs: Option<ConfigNote>,
    pub accepted: bool,
}

/// The build configurations of the body checks of a change set (design 8.12; batch 5s, B1).
///
/// A proof of Semilla holds in each checked configuration, and only there. Each output for the
/// reviewer shows this data near the base line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigNote {
    /// The target triple of the check build.
    pub target: String,
    /// The names of the configurations that Semilla checked in each step.
    pub checked: Vec<String>,
    /// Each configuration of the default list that Semilla did not check in a step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_checked: Vec<ConfigGap>,
    /// The `cfg` conditions of the source text that the checked configurations do not cover.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_covered: Vec<String>,
    /// [R77.3-8] The features of the packages that no checked configuration enables
    /// (`package/feature`): the results of the change set do not cover the code and the
    /// dependencies that they enable (G6).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features_not_checked: Vec<String>,
    /// The checked configurations that Semilla added for a joint state (batch 5u, part C).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<ConfigAdded>,
    /// The configurations of the default list that Semilla checked only in some steps (batch
    /// 5y, C4.4). In each other step, a different configuration has the same feature state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_steps: Vec<ConfigAdded>,
    /// The configurations of the default list that are not in the list of a step: a different
    /// configuration has the same feature state (batch 5y, C4.4). Only the `dev` names: the
    /// `release` configurations have the same relation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<ConfigSame>,
    /// [R85.4-3] True if the list of a step is not the full list of design 8.12 (design 85):
    /// the output of `semilla step` then has the line of the checked configurations too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// [R85.3-2] The list of the options of a reviewer command, if it is not the list of each
    /// step: the check used it in place of the lists of the steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub option_list: Vec<String>,
    /// [R85.4-1] What checks the other state of a condition of `not_covered`, by its text: an
    /// option of the command line, "not on this target", or "no option of Semilla switches
    /// it". Empty with the full list.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub condition_checks: std::collections::BTreeMap<String, String>,
    /// [R85.4-4] The option that turns on each feature of `features_not_checked`, by its text
    /// (`package/feature`). Empty with the full list.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub feature_checks: std::collections::BTreeMap<String, String>,
}

/// A configuration that is not in the list of a step, because a different configuration has
/// the same feature state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigSame {
    /// The name of the configuration.
    pub name: String,
    /// The name of the checked configuration with the same feature state.
    pub same_as: String,
    /// The steps where the two are the same.
    pub steps: Vec<usize>,
}

/// A checked configuration that Semilla added for a joint state: a compare or a claim of a step needs a feature
/// state that no configuration of the default list has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigAdded {
    /// The name of the configuration.
    pub name: String,
    /// The steps with this configuration. Empty: each compared step has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<usize>,
}

/// A configuration of the default list that Semilla did not check.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigGap {
    /// The name of the configuration.
    pub name: String,
    /// The cause, with the first error line of the build.
    pub cause: String,
    /// The steps with no check in this configuration.
    pub steps: Vec<usize>,
}

impl ConfigGap {
    /// The kind of the cause: its text before the compiler error. The first error line of a
    /// build can be different in each run, because cargo compiles the targets in parallel.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.cause.split(": error").next().unwrap_or(&self.cause)
    }
}

impl ConfigNote {
    /// The highest number of conditions that a line shows.
    pub const MOST_CONDITIONS: usize = 8;

    /// The end of the name of a configuration with a build of the libraries and the binaries
    /// only. The text is the text of `Configuration::NARROW` in `semilla-normal`.
    pub const NARROW: &'static str = " (libraries and binaries only)";

    /// The line of the checked configurations and the target.
    #[must_use]
    pub fn checked_line(&self) -> String {
        // The name of a smaller build ends with a note (batch 5t, part C).
        let show = |name: &String| match name.strip_suffix(Self::NARROW) {
            Some(short) => format!("`{short}` (libraries and binaries only: the other targets do not build)"),
            None => format!("`{name}`"),
        };
        // An added configuration has a mark (batch 5u, part C). A configuration that only
        // some steps have is not in `checked`: the mark names the steps.
        let mark = |added: &ConfigAdded| match added.steps.len() {
            0 => " (added for a joint state)".to_string(),
            1 => format!(" (added for a joint state in step {})", added.steps[0]),
            _ => format!(
                " (added for a joint state in steps {})",
                added.steps.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(", ")
            ),
        };
        let mut list: Vec<String> = self
            .checked
            .iter()
            .map(|name| {
                format!(
                    "{}{}",
                    show(name),
                    self.added.iter().find(|added| added.name == *name).map_or_default(mark)
                )
            })
            .collect();
        list.extend(
            self.added
                .iter()
                .filter(|added| !self.checked.contains(&added.name))
                .map(|added| format!("{}{}", show(&added.name), mark(added))),
        );
        // A configuration of the default list that only some steps have (batch 5y, C4.4).
        let steps = |entry: &ConfigAdded| match entry.steps.len() {
            1 => format!(" (only in step {})", entry.steps[0]),
            _ => format!(
                " (only in steps {})",
                entry.steps.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(", ")
            ),
        };
        list.extend(self.in_steps.iter().map(|entry| format!("{}{}", show(&entry.name), steps(entry))));
        let list = if list.is_empty() { "none".to_string() } else { list.join(", ") };
        format!("checked configurations (target `{}`): {list}", self.target)
    }

    /// The lines of the configurations that Semilla did not check: one line for each cause.
    /// `all_steps`: the number of steps of the change set. A line starts with `!`: it is a
    /// warning.
    #[must_use]
    pub fn gap_lines(&self, all_steps: usize) -> Vec<String> {
        // The configurations with the same kind of cause in the same steps go into one line.
        // The line shows the compiler error of the first one.
        let mut groups: Vec<(&ConfigGap, Vec<&str>)> = Vec::new();
        for gap in &self.not_checked {
            match groups
                .iter_mut()
                .find(|(first, _)| first.kind() == gap.kind() && first.steps == gap.steps)
            {
                Some((_, names)) => names.push(&gap.name),
                None => groups.push((gap, vec![&gap.name])),
            }
        }
        groups
            .into_iter()
            .map(|(gap, names)| {
                let steps: Vec<String> = gap.steps.iter().map(std::string::ToString::to_string).collect();
                let place = match gap.steps.len() {
                    count if count >= all_steps => String::new(),
                    1 => format!(" in step {}", steps[0]),
                    _ => format!(" in steps {}", steps.join(", ")),
                };
                let list: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
                let (noun, verb) = if names.len() == 1 {
                    ("configuration", "is")
                } else {
                    ("configurations", "are")
                };
                format!("! {noun} {} {verb} not checked{place}: {}", list.join(", "), gap.cause)
            })
            .collect()
    }

    /// The line of the conditions that the checked configurations do not cover, if one exists.
    #[must_use]
    pub fn condition_line(&self) -> Option<String> {
        if self.not_covered.is_empty() {
            return None;
        }
        let shown: Vec<String> = self
            .not_covered
            .iter()
            .take(Self::MOST_CONDITIONS)
            .map(|text| self.condition(text))
            .collect();
        let more = match self.not_covered.len().saturating_sub(Self::MOST_CONDITIONS) {
            0 => String::new(),
            count => format!(", and {count} more"),
        };
        Some(format!("! `cfg` conditions that Semilla did not check: {}{more}", shown.join(", ")))
    }

    /// [R85.4-1] The text of a condition of `not_covered` in a line: with what checks its other
    /// state, if the note has it.
    fn condition(&self, text: &str) -> String {
        match self.condition_checks.get(text) {
            Some(check) if check.starts_with('`') => format!("`{text}` ({check} checks the other state)"),
            Some(check) => format!("`{text}` ({check})"),
            None => format!("`{text}`"),
        }
    }

    /// The line of the conditions for an agent command (batch 5x, part E). The short line has
    /// the count and the first condition. The line of `--verbose` has each condition.
    #[must_use]
    pub fn agent_condition_line(&self, verbose: bool) -> Option<String> {
        let first = self.not_covered.first()?;
        let count = self.not_covered.len();
        if verbose {
            let all: Vec<String> = self.not_covered.iter().map(|text| self.condition(text)).collect();
            return Some(format!("! `cfg` conditions that Semilla did not check: {}", all.join(", ")));
        }
        if count == 1 {
            return self.condition_line();
        }
        Some(format!(
            "! {count} `cfg` conditions that Semilla did not check: {}, and {} more (`semilla status --verbose` shows each one)",
            self.condition(first),
            count - 1
        ))
    }

    /// [R77.3-8] The one line of the features that no checked configuration enables, if one
    /// exists (G6: a result never claims more than Semilla checked).
    #[must_use]
    pub fn feature_line(&self) -> Option<String> {
        if self.features_not_checked.is_empty() {
            return None;
        }
        let shown: Vec<String> = self
            .features_not_checked
            .iter()
            .take(Self::MOST_CONDITIONS)
            .map(|text| match self.feature_checks.get(text) {
                Some(option) => format!("`{text}` (`{option}` checks it)"),
                None => format!("`{text}`"),
            })
            .collect();
        let more = match self.features_not_checked.len().saturating_sub(Self::MOST_CONDITIONS) {
            0 => String::new(),
            count => format!(", and {count} more"),
        };
        Some(format!(
            "! features that no checked configuration enables: {}{more}; no result covers the code or the dependencies that they enable",
            shown.join(", ")
        ))
    }

    /// The line of the configurations that are not in the list, because a different
    /// configuration has the same feature state (batch 5y, C4.4), if one exists.
    /// `all_steps`: the number of steps of the change set.
    #[must_use]
    pub fn same_line(&self, all_steps: usize) -> Option<String> {
        if self.same.is_empty() {
            return None;
        }
        let list: Vec<String> = self
            .same
            .iter()
            .map(|same| {
                let place = match same.steps.len() {
                    count if count >= all_steps => String::new(),
                    1 => format!(" in step {}", same.steps[0]),
                    _ => format!(
                        " in steps {}",
                        same.steps.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(", ")
                    ),
                };
                format!("`{}` = `{}`{place}", same.name, same.same_as)
            })
            .collect();
        Some(format!(
            "not in the list, because the features are the same (also for `release`): {}",
            list.join(", ")
        ))
    }

    /// [R85.3-2] The line of a check with the list of an option that is not the list of the
    /// steps, if one exists.
    #[must_use]
    pub fn option_line(&self) -> Option<String> {
        if self.option_list.is_empty() {
            return None;
        }
        let list: Vec<String> = self.option_list.iter().map(|name| format!("`{name}`")).collect();
        Some(format!(
            "! the configurations of the option ({}) replace the list of each step for this check; with no option, each step has its own list",
            list.join(", ")
        ))
    }

    /// The lines at the top of an output for the reviewer. The last line gives the scope of
    /// each compare result (design 35.5).
    #[must_use]
    pub fn lines(&self, all_steps: usize) -> Vec<String> {
        let mut lines = vec![self.checked_line()];
        lines.extend(self.option_line());
        lines.extend(self.same_line(all_steps));
        lines.extend(self.gap_lines(all_steps));
        lines.extend(self.feature_line());
        lines.extend(self.condition_line());
        lines.push(CONFIG_SCOPE.to_string());
        lines
    }

    /// The lines at the top of an output of an agent command (batch 5x, part E).
    #[must_use]
    pub fn agent_lines(&self, all_steps: usize, verbose: bool) -> Vec<String> {
        let mut lines = vec![self.checked_line()];
        lines.extend(self.option_line());
        lines.extend(self.same_line(all_steps));
        lines.extend(self.gap_lines(all_steps));
        lines.extend(self.feature_line());
        lines.extend(self.agent_condition_line(verbose));
        lines.push(CONFIG_SCOPE.to_string());
        lines
    }
}

/// One run of steps whose check uses build code that the change set changes (design 28).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildCodeChange {
    /// The step that changes the build code.
    pub step: usize,
    /// The changed parts of the build code, for a message.
    pub parts: String,
    /// The steps whose check uses the changed build code: `step` is the first one.
    pub steps: Vec<usize>,
    /// True if each later step of the change set is in `steps`.
    pub to_end: bool,
}

impl BuildCodeChange {
    /// "from step 3 on", or "in steps 1–3" when a later step has the build code of the base again.
    #[must_use]
    pub fn span(&self) -> String {
        if self.to_end {
            format!("from step {} on", self.step)
        } else {
            format!("in {}", step_ranges(&self.steps))
        }
    }
}

/// The build code state of a result (design 28, invariant I6).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildCodeNote {
    pub changes: Vec<BuildCodeChange>,
    /// True if the check ran the changed build code in the sandbox (the default). False: the
    /// command had `--no-build-code`, and the steps of `changes` are not checked.
    pub ran: bool,
}

impl BuildCodeNote {
    /// The steps that have no check.
    #[must_use]
    pub fn not_checked(&self) -> Vec<usize> {
        if self.ran {
            Vec::new()
        } else {
            self.changes.iter().flat_map(|change| change.steps.iter().copied()).collect()
        }
    }

    /// The part of the result line, with no separator.
    #[must_use]
    pub fn tag_text(&self) -> String {
        let spans: Vec<String> = self
            .changes
            .iter()
            .map(|change| {
                if change.to_end {
                    format!("from step {}", change.step)
                } else {
                    change.span()
                }
            })
            .collect();
        format!("build code changed {}", spans.join(", "))
    }

    /// The line of a result whose check ran changed build code (design 28.4). With a missing
    /// limit of the sandbox (batch 5w, D5), the line does not say "in the sandbox": it names the
    /// missing limits.
    pub fn ran_line_with(&self, missing: Option<&str>) -> String {
        let ran = match missing {
            None => "The check ran it in the sandbox.".to_string(),
            Some(missing) => format!("The check ran it with a sandbox that is not complete: {missing}."),
        };
        let parts: Vec<String> = self
            .changes
            .iter()
            .map(|change| format!("step {} ({})", change.step, change.parts))
            .collect();
        let spans: Vec<String> = self.changes.iter().map(BuildCodeChange::span).collect();
        format!(
            "! build code changed in {}. {ran} It can change each result {}. Read that change first.",
            parts.join("; "),
            spans.join(", ")
        )
    }

    /// The text of a result that is not complete, after the result of the checked steps.
    #[must_use]
    pub fn not_checked_text(&self) -> String {
        let causes: Vec<String> = self
            .changes
            .iter()
            .map(|change| format!("build code changed in step {} ({})", change.step, change.parts))
            .collect();
        format!(
            "{} not checked: {}. The command does not run it (the option --no-build-code, or a build sandbox that is not complete).",
            step_ranges(&self.not_checked()),
            causes.join("; ")
        )
    }
}

/// A list of step numbers as ranges: `steps 0–2, 5`.
#[must_use]
pub fn step_ranges(steps: &[usize]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut index = 0;
    while index < steps.len() {
        let mut end = index;
        while end + 1 < steps.len() && steps[end + 1] == steps[end] + 1 {
            end += 1;
        }
        out.push(if end == index {
            steps[index].to_string()
        } else {
            format!("{}–{}", steps[index], steps[end])
        });
        index = end + 1;
    }
    format!("{} {}", if steps.len() == 1 { "step" } else { "steps" }, out.join(", "))
}

impl Report {
    /// Sets `accepted` from the steps and the organization.
    pub fn finish(&mut self) {
        // A result with a step that is not checked is not complete: it accepts nothing.
        self.accepted = self.organization.is_empty() && self.steps.iter().all(StepReport::accepted) && !self.not_complete();
    }

    /// True if a step has no check, because it uses build code that the change set changes and
    /// the command had `--no-build-code` (design 28).
    #[must_use]
    pub fn not_complete(&self) -> bool {
        self.build_code.as_ref().is_some_and(|note| !note.ran && !note.changes.is_empty())
    }
}

/// The line that each report shows one time (design 35.5).
pub const CONFIG_SCOPE: &str = "Each compare result holds for the checked configurations.";

/// The largest number of causes that the text of a "build input" spotlight shows (design 37.14).
pub const CAUSE_LIMIT: usize = 5;

/// The kind of a group after one more step: equal kinds stay; each mix gives `change`.
#[must_use]
pub fn merge_kinds(old: crate::GroupKind, new: crate::GroupKind) -> crate::GroupKind {
    if old == new { old } else { crate::GroupKind::Change }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(place: &str, state: CommentState, text: &str, line: usize, facts: &[&str]) -> RelatedComment {
        let lines = text.matches('\n').count();
        RelatedComment {
            place: place.into(),
            state,
            text: text.into(),
            position: Position {
                file: "src/lib.rs".into(),
                old: state == CommentState::Removed,
                start: line,
                end: line + lines,
            },
            facts: facts.iter().map(std::string::ToString::to_string).collect(),
        }
    }

    fn fact_with(id: &str, comments: Vec<RelatedComment>) -> Fact {
        Fact {
            id: id.into(),
            part: "edit".into(),
            description: format!("changed {id}"),
            status: "derived".into(),
            category: Category::Semantics,
            comments,
            ..Default::default()
        }
    }

    /// Design 58.9: the record of a fact keeps its comments (the place, the state, the text,
    /// the position, the facts). Negative test: a fact with no comment has no key `comments`,
    /// thus the record of a step with no comment is the record of the version before.
    // rule+ R58.9-1
    // rule- R58.9-1
    #[test]
    fn the_record_of_a_fact_keeps_its_comments() {
        let fact = fact_with(
            "f1",
            vec![
                comment("docs of `shop::price`", CommentState::NoEdit, "/// One.\n/// Two.", 1, &[]),
                comment("comment above line 5", CommentState::Removed, "// The fee.", 4, &["f2"]),
            ],
        );
        let record = serde_json::to_string(&fact).unwrap();
        assert!(record.contains("\"comments\"") && record.contains("/// One.\\n/// Two."), "{record}");
        let read: Fact = serde_json::from_str(&record).unwrap();
        assert_eq!(read, fact);
        let record = serde_json::to_string(&fact_with("f1", Vec::new())).unwrap();
        assert!(!record.contains("comments"), "{record}");
    }

    fn change(step: usize, steps: &[usize], to_end: bool) -> BuildCodeChange {
        BuildCodeChange {
            step,
            parts: "crates/core/build.rs".into(),
            steps: steps.to_vec(),
            to_end,
        }
    }

    #[test]
    fn the_build_code_part_of_a_result_that_ran_it() {
        // Design 28.4: the part of the result line, and no step with no check.
        let note = BuildCodeNote {
            changes: vec![change(3, &[3, 4, 5, 6], true)],
            ran: true,
        };
        assert_eq!(note.tag_text(), "build code changed from step 3");
        assert_eq!(note.not_checked(), [] as [usize; 0]);
    }

    #[test]
    fn the_build_code_lines_of_a_result() {
        // Design 28.4: the result with `--no-build-code`, and the default result.
        let mut note = BuildCodeNote {
            changes: vec![change(3, &[3, 4, 5, 6], true)],
            ran: false,
        };
        assert_eq!(note.not_checked(), vec![3, 4, 5, 6]);
        assert_eq!(
            note.not_checked_text(),
            "steps 3–6 not checked: build code changed in step 3 (crates/core/build.rs). The command does not run it (the option --no-build-code, or a build sandbox that is not complete)."
        );
        note.ran = true;
        // Batch 5w, D5: with a missing limit, the line does not say "in the sandbox".
        let missing = "the network limit is missing (a test)";
        assert_eq!(
            note.ran_line_with(Some(missing)),
            "! build code changed in step 3 (crates/core/build.rs). The check ran it with a sandbox that is not complete: the network limit is missing (a test). It can change each result from step 3 on. Read that change first."
        );
        // Case 7: the build code goes back to the base in step 3.
        let note = BuildCodeNote {
            changes: vec![change(1, &[1, 2, 3], false)],
            ran: false,
        };
        assert_eq!(note.not_checked(), vec![1, 2, 3]);
        assert!(
            note.not_checked_text()
                .starts_with("steps 1–3 not checked: build code changed in step 1 (crates/core/build.rs).")
        );
        assert_eq!(note.tag_text(), "build code changed in steps 1–3");
    }

    #[test]
    fn an_older_record_gives_an_error() {
        // A fact of an older Semilla has `class` and no `category`.
        let old = r#"{"id":"f1","part":"edit","description":"x","status":"derived","class":"neutral"}"#;
        let error = serde_json::from_str::<Fact>(old).unwrap_err().to_string();
        assert!(error.contains("missing field `category`"), "{error}");
    }

    #[test]
    fn a_result_with_a_step_that_is_not_checked_is_not_complete_and_not_accepted() {
        let mut report = Report::default();
        assert!(!report.not_complete());
        report.build_code = Some(BuildCodeNote {
            changes: vec![change(0, &[0], true)],
            ran: true,
        });
        assert!(!report.not_complete(), "the result ran the build code: it is complete");
        report.build_code = Some(BuildCodeNote {
            changes: vec![change(0, &[0], true)],
            ran: false,
        });
        assert!(report.not_complete());
        assert_eq!(step_ranges(&[0, 1, 2, 5]), "steps 0–2, 5");
        assert_eq!(step_ranges(&[4]), "step 4");
    }
}

#[cfg(test)]
mod config_note_tests {
    use super::*;

    #[test]
    fn the_lines_of_the_configurations_name_each_gap_and_at_most_eight_conditions() {
        let note = assert_gap_and_condition_lines();
        assert_scope_and_added_lines(note);
        assert_part_and_older_records();
    }

    fn gap(name: &str, steps: &[usize]) -> ConfigGap {
        ConfigGap {
            name: name.into(),
            cause: "it does not build before the step: error: no".into(),
            steps: steps.to_vec(),
        }
    }

    fn added(name: &str, steps: &[usize]) -> ConfigAdded {
        ConfigAdded {
            name: name.into(),
            steps: steps.to_vec(),
        }
    }

    /// Checks the lines of the gaps and of the conditions, and returns the note with two gaps.
    fn assert_gap_and_condition_lines() -> ConfigNote {
        let note = ConfigNote {
            target: "x86_64-unknown-linux-gnu".into(),
            checked: vec!["dev".into(), "release".into()],
            not_checked: vec![
                gap("dev, all features", &[0, 1]),
                gap("release, all features", &[0, 1]),
                gap("dev, no default features", &[1]),
            ],
            not_covered: (0..10).map(|index| format!("c{index}")).collect(),
            ..ConfigNote::default()
        };
        let lines = note.lines(2);
        assert_eq!(lines[0], "checked configurations (target `x86_64-unknown-linux-gnu`): `dev`, `release`");
        assert_eq!(
            lines[1],
            "! configurations `dev, all features`, `release, all features` are not checked: it does not build before the step: error: no"
        );
        assert_eq!(
            lines[2],
            "! configuration `dev, no default features` is not checked in step 1: it does not build before the step: error: no"
        );
        assert_eq!(
            lines[3],
            "! `cfg` conditions that Semilla did not check: `c0`, `c1`, `c2`, `c3`, `c4`, `c5`, `c6`, `c7`, and 2 more"
        );
        // An agent command has the count and the first condition (batch 5x, part E).
        assert_eq!(
            note.agent_lines(2, false)[3],
            "! 10 `cfg` conditions that Semilla did not check: `c0`, and 9 more (`semilla status --verbose` shows each one)"
        );
        assert!(note.agent_lines(2, true)[3].ends_with("`c7`, `c8`, `c9`"));
        let one = ConfigNote {
            not_covered: vec!["c0".into()],
            ..note.clone()
        };
        assert_eq!(one.agent_condition_line(false), one.condition_line());
        // The first error line can be different in each build: one line for one kind of cause.
        let other = ConfigGap {
            name: "release, all features".into(),
            cause: "it does not build before the step: error[E0599]: other".into(),
            steps: vec![0, 1],
        };
        let note = ConfigNote {
            not_checked: vec![gap("dev, all features", &[0, 1]), other],
            ..note
        };
        assert_eq!(
            note.gap_lines(2),
            ["! configurations `dev, all features`, `release, all features` are not checked: it does not build before the step: error: no"]
        );
        note
    }

    /// Checks the line of the scope, the smaller build, and the added configurations.
    fn assert_scope_and_added_lines(note: ConfigNote) {
        // No gap and no condition: one line, and the line of the scope (design 35.5).
        let note = ConfigNote {
            not_checked: Vec::new(),
            not_covered: Vec::new(),
            ..note
        };
        assert_eq!(note.lines(2).len(), 2);
        assert_eq!(note.lines(2)[1], CONFIG_SCOPE);
        assert_eq!(note.agent_lines(2, false)[1], CONFIG_SCOPE);
        // A smaller build (batch 5t, part C): the note is not a part of the name.
        let note = ConfigNote {
            checked: vec!["dev".into(), "dev, no default features (libraries and binaries only)".into()],
            ..note
        };
        assert_eq!(
            note.checked_line(),
            "checked configurations (target `x86_64-unknown-linux-gnu`): `dev`, `dev, no default features` (libraries and binaries only: the other targets do not build)"
        );
        // An added configuration (batch 5u, part C) has a mark. A configuration that only some
        // steps have is not in `checked`: the mark names the steps.
        let note = ConfigNote {
            checked: vec!["dev".into(), "dev, features fa".into()],
            added: vec![
                added("dev, features fa", &[]),
                added("dev, features fb", &[1]),
                added("dev, features fc", &[0, 2]),
            ],
            ..note
        };
        assert_eq!(
            note.checked_line(),
            "checked configurations (target `x86_64-unknown-linux-gnu`): `dev`, `dev, features fa` (added for a joint state), `dev, features fb` (added for a joint state in step 1), `dev, features fc` (added for a joint state in steps 0, 2)"
        );
    }

    /// Checks a report of an older version and a configuration of only some steps.
    fn assert_part_and_older_records() {
        // A report of an older version has no data.
        let report: Report = serde_json::from_str(r#"{"steps":[],"organization":[],"warnings":[],"accepted":true}"#).unwrap();
        assert!(report.configs.is_none());
        // Batch 5y, C4.4: a configuration of only some steps, and the equal configurations.
        let part = ConfigNote {
            target: "t".into(),
            checked: vec!["dev".into()],
            in_steps: vec![added("dev, all features", &[1])],
            same: vec![
                ConfigSame {
                    name: "dev, no default features".into(),
                    same_as: "dev".into(),
                    steps: vec![0, 1],
                },
                ConfigSame {
                    name: "dev, all features".into(),
                    same_as: "dev".into(),
                    steps: vec![0],
                },
            ],
            ..ConfigNote::default()
        };
        assert_eq!(
            part.checked_line(),
            "checked configurations (target `t`): `dev`, `dev, all features` (only in step 1)"
        );
        assert_eq!(
            part.lines(2)[1],
            "not in the list, because the features are the same (also for `release`): `dev, no default features` = `dev`, `dev, all features` = `dev` in step 0"
        );
        let note: ConfigNote = serde_json::from_str(r#"{"target":"t","checked":["dev"],"not_checked":[],"not_covered":[]}"#).unwrap();
        assert_eq!(note.added, [] as [crate::report::ConfigAdded; 0]);
    }
}
