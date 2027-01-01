//! [R160-8] The boundary of the compiled level (design 160). The compiled level is the part of a
//! check that needs the compiled code of a tree: the records of the driver, their compare, and
//! the result of each step that comes from them. The program asks the compiled level only
//! through the trait [`Level`], and each question and each answer is plain data of the crates
//! below. So the program names no item of the crates that make the answers.
//!
//! [R160-9] [`NoLevel`] is the implementation of a program with no compiled level. The
//! implementation of the compiled level is in the crate `semilla-compiled`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use semilla_core::places::PairPlaces;
use semilla_core::report::ConfigNote;
use semilla_core::treeimages::NodeImages;
use semilla_core::treeorigins::TokenOrigins;
use semilla_core::view::WorkspaceGraph;
use semilla_core::{ChangeSet, Report, Step, StepFacts};
use semilla_repo::buildcode::{BuildCode, Mode};
use semilla_repo::git::Repo;
use semilla_report::{Options, Sides, TargetHidden};
use semilla_syntax::Workspace;

mod nolevel;

pub use nolevel::NoLevel;

/// The loaded workspaces of a check, by the name of their tree.
pub type Workspaces = BTreeMap<String, Arc<Workspace>>;

/// The repository of a command and what the command does with changed build code.
#[derive(Clone, Copy)]
pub struct At<'a> {
    /// The repository of the command.
    pub repo: &'a Repo,
    /// What the command does with the build code that the change set changes.
    pub mode: Mode,
}

/// The pairs of the tree intent file of one step, from the check of the library.
pub struct TreePairs {
    /// The key of the checked file: the old tree, the new tree, and the text of the file.
    pub key: (String, String, String),
    /// Each pair of the file.
    pub pairs: Arc<Vec<PairPlaces>>,
    /// The image map of the library.
    pub images: Arc<NodeImages>,
    /// The origin of each token of the new tree.
    pub origins: Arc<TokenOrigins>,
}

/// The question of the check of a change set.
pub struct Ask<'a> {
    /// The repository and the mode of the command.
    pub at: At<'a>,
    /// True for a check with no compiled code (phase 1).
    pub no_bodies: bool,
    /// The change set. Each step has its list of build configurations.
    pub set: &'a ChangeSet,
    /// The build code state of the change set.
    pub code: &'a BuildCode,
    /// The steps that the command does not check, because they use changed build code.
    pub skip: &'a BTreeSet<usize>,
    /// The pairs of the tree intent file of each step that has one, in the order of the steps.
    pub pairs: Vec<TreePairs>,
    /// The key of the tools of the command: a stored result of a step is for one key.
    pub tools: String,
    /// The options of the check.
    pub options: Options,
}

/// The answer of the check of a change set.
pub struct Checked {
    /// The result of each step and of the change set.
    pub report: Report,
    /// The working data of each step with a compiled check, for the judgment of its statements.
    pub facts: Vec<StepFacts>,
    /// The build configurations that the check used. `None` for a check with no compiled code.
    pub configs: Option<ConfigNote>,
    /// The time at which the check of the steps started, for the timing lines.
    pub started: std::time::Instant,
}

/// The inputs that the stored steps of a session can use. The clean of the store keeps the
/// entries of these inputs.
#[derive(Default)]
pub struct Used {
    /// The pair of trees of each stored step, as `OLD:NEW`.
    pub pairs: BTreeSet<String>,
    /// The digest of the content of each Rust file of the trees of the stored steps.
    pub texts: BTreeSet<String>,
    /// The trees of the stored steps.
    pub trees: BTreeSet<String>,
}

/// The source trees of the two versions of a step, and the map of its tree intent file: the
/// pairs of the file and the origin of each token of the new tree.
pub type MacroSides = ([Workspace; 2], Option<(Arc<Vec<PairPlaces>>, Arc<TokenOrigins>)>);

/// [R160-8] The compiled level of the program. A value holds the state that lives as long as
/// the process: the results of the steps that the process checked, and the builds that a second
/// check of a step can read again.
pub trait Level: Default {
    /// Turns on the writes of the store in their own threads. The command calls
    /// [`Level::join_writes`] at its end.
    fn async_writes();

    /// Waits for each write of the store that runs in its own thread.
    fn join_writes();

    /// Makes each build of this process give its records while it runs.
    fn live_on();

    /// The lines of the builds that run now for the trees of the steps (each tree with the
    /// number of its step), from the cache folder.
    fn progress_lines(cache: &Path, trees: &[(usize, String)]) -> Vec<String>;

    /// Removes the entries of the store of the cache folder that no input of `used` can use. The
    /// result is the count of the removed entries.
    ///
    /// # Errors
    /// Returns an error when the store does not remove the entries.
    fn clean_store(cache: &Path, used: Used) -> Result<usize>;

    /// The warnings of the builds that this process used.
    fn build_warnings() -> Vec<String>;

    /// Prints the timing lines of the parts of a check and adds the counts of its work.
    fn print_times();

    /// Each `cfg` attribute of the new tree that hides changed code from the build check. `cfg`
    /// is the output of `rustc --print cfg` for the target of the check.
    fn target_hidden(sides: [&Workspace; 2], cfg: &str) -> Vec<TargetHidden>;

    /// Checks a change set. `load` loads the workspace of each tree of the steps: the builds of
    /// the steps start before it runs, because they read only the trees.
    ///
    /// # Errors
    /// Returns an error when a list of build configurations names a feature that no tree has,
    /// and the error of `load`. An implementation with no build gives only the error of `load`.
    fn check<F: FnOnce() -> Result<Workspaces>>(&mut self, ask: Ask<'_>, load: F) -> Result<Checked>;

    /// True if a check of this process built each target of the new tree of a step in the
    /// configuration `name`, with no build error in the two trees.
    fn built(&self, before: &str, after: &str, name: &str) -> bool;

    /// Makes sure that each feature of the list of build configurations of a step is in a tree
    /// of the step.
    ///
    /// # Errors
    /// Returns an error when the list names a feature that no tree of the step has. An
    /// implementation with no build accepts each list.
    fn check_list(at: At<'_>, code: &BuildCode, step: &Step) -> Result<()>;

    /// The text of `semilla expand PLACE`: the expanded code of the macro calls at a place of
    /// the two versions of a step. `trees` loads the source trees of the two versions.
    ///
    /// # Errors
    /// Returns an error when the build of the two trees gives no expansion record, the error of
    /// `trees`, and the error of the view when the place has no macro call.
    fn expand<F: FnOnce() -> Result<[Workspace; 2]>>(
        &self,
        at: At<'_>,
        code: BuildCode,
        step: &Step,
        view: ExpandView<'_>,
        trees: F,
    ) -> Result<String>;

    /// The text of `semilla expand --macros`: the differences of the expanded code of each macro
    /// call of a step. `sides` loads the source trees and the map of the tree intent file.
    ///
    /// # Errors
    /// Returns an error when the build of the two trees gives no expansion record, and the
    /// error of `sides`.
    fn expand_macros<F: FnOnce() -> Result<MacroSides>>(&self, at: At<'_>, code: BuildCode, step: &Step, sides: F) -> Result<String>;

    /// The content hash of each body of a tree, by the name of the body.
    ///
    /// # Errors
    /// Returns an error when the build of the tree gives no records. An implementation with no
    /// build gives no hash and no error.
    fn body_hashes(at: At<'_>, code: BuildCode, tree: &str) -> Result<BTreeMap<String, String>>;

    /// Replaces the guessed external calls of the graph of a tree with the calls that the
    /// records of the tree give, when the cache has the records.
    fn external_calls(at: At<'_>, code: &BuildCode, tree: &str, workspace: &Workspace, graph: &mut WorkspaceGraph);
}

/// What `semilla expand PLACE` shows.
#[derive(Clone, Copy)]
pub struct ExpandView<'a> {
    /// The place of the macro calls.
    pub place: &'a str,
    /// True for the full text of each call.
    pub full: bool,
    /// The sides that the command prints.
    pub sides: Sides,
    /// The command of this output, for the line of a cut text.
    pub again: &'a str,
}
