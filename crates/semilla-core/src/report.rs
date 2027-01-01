//! Verification results.

use serde::{Deserialize, Serialize};

use crate::anchor::Anchor;

/// The result of one step, as each output shows it: the errors, the line diff, and the form of the
/// tree intent file of the step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepReport {
    pub step: usize,
    pub intent: String,
    /// Errors that stop the check of the step, for example a build failure.
    pub errors: Vec<String>,
    /// The count of the changed lines of the line diff of the step (design 55.4): each removed
    /// line of the old tree and each added line of the new tree.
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
    /// Why the spotlights of a step take the names from the text (R70.1-1): the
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
    /// The facts: the changes that can cause a compiled difference with no statement of its own
    /// (the build code, a file that is not Rust code). The verifier derives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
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
    /// The bodies that a change of the step reaches through the reverse call graph (design
    /// 61.10, part A): each caller with its result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reached: Vec<ReachedBody>,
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

pub(crate) fn is_zero<T: Default + PartialEq>(count: &T) -> bool {
    *count == T::default()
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
    /// The bodies whose MIR changed (design 22.6, F5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affected: Vec<String>,
}

impl Fact {
    /// [R92.4-1] True for a fact with no edit of its own (design 92): no changed line, and no file
    /// edit. Such a fact is the compiled code of a body with no edit at its place.
    #[must_use]
    pub fn no_edit(&self) -> bool {
        self.positions.is_empty() && !(self.at.is_none() && self.file.is_some())
    }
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
    /// Errors in the groups.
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

/// A checked configuration that Semilla added for a joint state: a compare of a step needs a
/// feature state that no configuration of the default list has.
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

/// The kind of a group after one more step: equal kinds stay; each mix gives `change`.
#[must_use]
pub fn merge_kinds(old: crate::GroupKind, new: crate::GroupKind) -> crate::GroupKind {
    if old == new { old } else { crate::GroupKind::Change }
}

#[cfg(test)]
mod tests {
    use super::*;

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
