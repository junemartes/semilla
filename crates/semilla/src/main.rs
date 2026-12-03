//! The semilla command line.

// Each print of the CLI goes through the escape of `semilla_core::text` (batch 5k, A2): a
// control character of the agent or of the repository never gets to the terminal. The line
// breaks stay: the code that builds a line uses `put_line`. A print of JSON uses `std::println!`,
// because the JSON escape is sufficient there.
macro_rules! println {
    ($($arg:tt)*) => { std::println!("{}", semilla_core::text::block(&format!($($arg)*))) };
}
macro_rules! print {
    ($($arg:tt)*) => { std::print!("{}", semilla_core::text::block(&format!($($arg)*))) };
}
macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", semilla_core::text::block(&format!($($arg)*))) };
}

mod aftertag;
mod app;
mod background;
mod buildcheck;
mod buildcode;
mod commands;
mod configs;
mod gate;
mod git;
mod intentcrate;
mod live;
mod mcp;
mod num;
mod onestep;
mod oracle;
mod plan;
mod recstore;
mod relocate;
mod replay;
mod store;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::app::App;

#[derive(Parser)]
#[command(
    name = "semilla",
    version,
    about = "Verified semantic changes for code review.",
    after_help = "The loop: edit the code, then `semilla step \"<intent>\"`. At the end: `git commit`, then `semilla tag`.\nThe commands of the old protocol are hidden. Only a replay by hand uses them (see `README.md`)."
)]
// Each bool is a flag of the command line.
#[allow(clippy::struct_excessive_bools)]
struct Cli {
    /// The repository folder (default: the current folder).
    #[arg(long, global = true)]
    repo: Option<PathBuf>,
    /// Read no cache: compute each record again in a new temporary folder (a full build). Use it
    /// when the agent could write outside the repository folder (the cache folder of the user).
    #[arg(long, global = true)]
    fresh: bool,
    /// For a reviewer command on a machine with no full sandbox: run the build code that the
    /// change set changes with the limits that the machine has. The default does not run it.
    #[arg(long, global = true)]
    build_code_no_sandbox: bool,
    /// Check the `release` profile (design 85). With no option of the list, a step checks one
    /// configuration: `dev` with the default features (or the list of the setting
    /// `configurations` of `[workspace.metadata.semilla]`). The words of cargo (`--release`,
    /// `--features`, `--all-features`, `--no-default-features`) give one configuration.
    #[arg(long, global = true, help_heading = "Build configurations")]
    release: bool,
    /// Check the features of this list (`--features a,b`), with the default features.
    #[arg(long, global = true, help_heading = "Build configurations")]
    features: Vec<String>,
    /// Check each feature of each package.
    #[arg(long, global = true, help_heading = "Build configurations")]
    all_features: bool,
    /// Check with no default features.
    #[arg(long, global = true, help_heading = "Build configurations")]
    no_default_features: bool,
    /// Check this configuration, by the name that each output prints (`dev`, `release`,
    /// `dev, no default features`, `release, all features`, `dev, features a,b`). It can repeat.
    /// `--configuration full` checks the full list: the two profiles, each with the default
    /// features, no default features, all features, and each set of `feature-sets`. A new step
    /// keeps its list, and each later check of the step uses it. For a command that checks
    /// stored steps (`status`, `verify`, `review`), the list of the option replaces the list
    /// of each step for this check only.
    #[arg(long = "configuration", global = true, help_heading = "Build configurations")]
    configuration: Vec<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Rebuild finished work as a series of checked steps.
    #[command(display_order = 20)]
    Replay {
        #[command(subcommand)]
        action: ReplayAction,
    },
    /// Refuse a pair warning (a removed and an added item that look like one changed item).
    #[command(display_order = 21)]
    Pair {
        #[command(subcommand)]
        action: PairAction,
    },
    /// Check and store one step: `semilla step "<intent>" [--group T] [--claim '…'] [--reason 'ANCHOR=TEXT']`.
    ///
    /// The first argument is always the intent. `step` has no subcommand (batch 5g): each word is
    /// a valid intent, also `edit` or `end`. Each step builds the two trees and has their MIR
    /// (design 83). The build is also the build check: a step that does not build is not stored.
    #[command(display_order = 1)]
    Step {
        /// The intent of the step.
        intent: Option<String>,
        /// The group title. Steps with the same title make one group.
        #[arg(long)]
        group: Option<String>,
        /// An explicit claim: `OP ANCHOR key=value …`. The anchor can be `FILE:LINE[:COLUMN]`.
        #[arg(long = "claim")]
        claims: Vec<String>,
        /// A fact of the agent: an exact change that keeps the form. `rename OLD NEW`,
        /// `move FROM TO`, `rewrite FROM => TO` (a pattern of the syntax tree; `$name` is a
        /// variable for one expression), `extract BODY CALLEE` (a region of the old body is the
        /// new callee), or `inline BODY CALLEE` (the new body has the code of the old callee;
        /// design 94: Semilla puts the MIR of the callee in at the call). Design 104: a side of
        /// `extract` and `inline` can be a list `A,B` (a map of code across functions). A false
        /// fact rejects the step.
        #[arg(long = "same")]
        same: Vec<String>,
        /// A text on a file that is not Rust code: `FILE[,FILE]=TEXT`. Semilla checks that each
        /// file has an edit. It does not check the sentence. On Rust code the text is not a
        /// statement (the result `removed`): state each edit with its form in an intent file.
        #[arg(long = "change")]
        change: Vec<String>,
        /// An intent file (design 67): a Rust file of claims outside the production code, for
        /// example `.semilla/intent/step.rs`. Each claim is a function with an attribute
        /// (`#[same(ITEM)]`, `#[change(ITEM)]`, `#[different(ITEM)]`, `#[rename(A, B)]`,
        /// `#[moved(A, B)]`, `#[rewrite(A, B)]`). The step stores the text of the file.
        /// `semilla intent check FILE` checks the references and the types first. A false claim
        /// rejects the step. Each claim template of the step output passes that check (design
        /// 87): a template that the check rejects is `no template: CAUSE`. A body with a
        /// `#[new]` or `#[removed]` claim is "with a claim that is checked later".
        #[arg(long = "intent")]
        intent_files: Vec<PathBuf>,
        /// A tag of the agent: a name for a part of the step. `PLACE[,PLACE]=NAME`. A place is
        /// `FILE:LINE` or `FILE:START-END` (lines of the new tree), `FILE:-START-END` (lines of
        /// the old tree, for a deleted text), or `FILE` (the full file). The two sides of a
        /// hunk header also work: `FILE:+START,COUNT` and `FILE:-START,COUNT` (a count of 0
        /// is valid). The hunks are the hunks of this command, which the step output prints
        /// with the two trees of the step:
        /// `git diff -U0 --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic --no-renames --no-ext-diff --no-textconv --no-relative --text --no-color OLD_TREE NEW_TREE`.
        /// A place selects the changed lines in its lines. A place with one full side of a
        /// hunk selects the two sides of the hunk. A tag has each fact whose lines are
        /// selected lines. A fact with only a part of its lines in the tag shows with the
        /// mark "in part". A tag is not a fact: it changes no fact, no gap, and no result.
        /// Semilla does not check the name.
        #[arg(long = "tag")]
        tag: Vec<String>,
        /// The reason for a fact in the spotlight: `ANCHOR=TEXT`. One reason can cover each open
        /// spotlight of one kind in the step: `kind:KIND=TEXT`. The kinds: `cfg-attribute`,
        /// `new-attribute`, `changed-attribute`, `inactive-code`, `indirect-change`,
        /// `changed-macro`, `build-input`, `build-setting`, `manifest-key`, `package-setting`,
        /// `new-dependency`, `dependency-features`, `dependency-setting`, `other-file`. A changed
        /// file of build code needs its own reason. A reason is a text, and a text confirms
        /// nothing on Rust code (R130-18): a reason whose key names only spotlights of Rust code
        /// is removed (the step keeps no text). The form of the edit that the proposal prints
        /// confirms such a spotlight; a spotlight with no changed line needs no answer.
        #[arg(long = "reason")]
        reasons: Vec<String>,
        /// Also print the change tree.
        #[arg(long)]
        tree: bool,
        /// A removed option (design 83): each step builds the two trees and has their MIR.
        #[arg(long, hide = true)]
        compiled: bool,
        /// A removed option (design 83): each step runs the build check.
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
        /// Run phase 1 now, and the compare of the compiled code (phase 2) in the background (for
        /// a large project).
        #[arg(long)]
        fast: bool,
        /// Print the map of pass A (the syntax and the intent file, no compiled code) on the
        /// error output before the compiled check ends. A terminal gets it with no option. The
        /// final text of the step does not change.
        #[arg(long = "early-map")]
        early_map: bool,
    },
    /// Add facts of the agent to a stored step: `semilla fact --intent FILE`, `--same '…'`.
    ///
    /// The step is the last stored step, or `--step N`. No build check runs again: the trees
    /// of the step do not change. A false fact stores nothing. With `--commit`, the step is a
    /// step of the note of a tagged commit (design 62), and `--reason` adds the reason for a
    /// fact in the spotlight.
    #[command(display_order = 2)]
    Fact {
        /// The number of the stored step. The default is the last stored step.
        #[arg(long)]
        step: Option<usize>,
        /// Add to the note of this tagged commit, not to the session.
        #[arg(long)]
        commit: Option<String>,
        /// The reason for a fact in the spotlight, `KEY=TEXT` (the keys that `semilla step`,
        /// `semilla status`, and `semilla tag` print), for a stored step or for the note of a
        /// commit. A reason that belongs to no fact stores nothing. A reason on Rust code is
        /// removed: it stores nothing and rejects nothing (R130-18).
        #[arg(long = "reason")]
        reasons: Vec<String>,
        /// `rename OLD NEW`, `move FROM TO`, `rewrite FROM => TO`, `extract BODY CALLEE`, or
        /// `inline BODY CALLEE` (see `semilla step --help`).
        #[arg(long = "same")]
        same: Vec<String>,
        /// `FILE[,FILE]=TEXT`: a text on a file that is not Rust code (see `semilla step --help`).
        #[arg(long = "change")]
        change: Vec<String>,
        /// `PLACE[,PLACE]=NAME`: a tag, a name for a part of the step (see `semilla step --help`).
        #[arg(long = "tag")]
        tag: Vec<String>,
        /// An intent file (see `semilla step --help`). A file with the path of a stored file
        /// replaces it.
        #[arg(long = "intent")]
        intent_files: Vec<PathBuf>,
        /// Check the stored claims of the intent files of the step again (design 67, part D).
        #[arg(long)]
        again: bool,
    },
    /// [R102.7-4] The remaining diff of a stored step (design 102): the changed lines that
    /// nothing explains, by file and by item, each hunk with its cause and a statement that
    /// explains it. No build runs. With `--intent FILE`, the stored step is checked again with
    /// the intent file (it replaces a stored file with the same path); nothing is stored. The
    /// check uses the build configurations of the stored step; an option of the build
    /// configurations (`--features a`) replaces them for this check only (then a build can run).
    /// The exit code is 1 if a statement of the file is false.
    #[command(display_order = 3)]
    Remaining {
        /// The number of the stored step. The default is the last stored step.
        #[arg(long)]
        step: Option<usize>,
        /// An intent file to check on the stored step (nothing is stored).
        #[arg(long = "intent")]
        intent_files: Vec<PathBuf>,
        /// Also print the one list: each entry with its source and its state.
        #[arg(long)]
        full: bool,
        /// Print the JSON.
        #[arg(long)]
        json: bool,
    },
    /// The intent files (design 67): `semilla intent check [FILE]` gives the parse errors, the
    /// reference errors, and the type errors of the claims, with the candidates.
    #[command(display_order = 7)]
    Intent {
        #[command(subcommand)]
        action: IntentAction,
    },
    /// Remove the last stored step (the working tree keeps its changes).
    #[command(display_order = 2)]
    Undo,
    /// (old protocol, for the replay) Open and end a step by hand: `semilla old-step begin "<intent>"`, `semilla old-step end`.
    #[command(hide = true, name = "old-step")]
    OldStep {
        #[command(subcommand)]
        action: StepAction,
    },
    /// (old protocol, for the replay) Add a claim to the open step: `semilla claim add-if --at demo::f/S0 cond="x > 0"`.
    #[command(hide = true)]
    Claim {
        op: String,
        #[arg(long)]
        at: Option<String>,
        /// Arguments as `key=value`. A value that is valid JSON (a number, a list) stays JSON.
        args: Vec<String>,
    },
    /// (old protocol, for the replay) Remove a claim from the open step.
    #[command(hide = true)]
    Unclaim { id: String },
    /// (old protocol, for the replay) Give the reason for a fact in the spotlight: `semilla reason --at ANCHOR "text"`. The
    /// reason is free text for the reviewer, stored with the open step. An empty text removes it.
    /// The check of the step removes a reason on Rust code (R130-18).
    #[command(hide = true)]
    Reason {
        #[arg(long)]
        at: String,
        text: String,
    },
    /// (old protocol, for the replay) Print the anchor at a file position: `semilla anchor src/lib.rs:12[:8]`.
    #[command(hide = true)]
    Anchor {
        position: String,
        /// Read the position in the tree before the open step (for claims on existing code).
        #[arg(long)]
        before: bool,
        /// Go this many levels up from the lowest node (for example from `cond/lhs` to `cond`).
        #[arg(long, default_value_t = 0)]
        up: usize,
    },
    /// (old protocol, for the replay) Verify one step (default: the last or open step). Without `--full`, only phase 1 runs:
    /// the syntax checks; the compare results are pending and the MIR checks run in the background.
    #[command(hide = true)]
    Check {
        #[arg(long)]
        step: Option<usize>,
        /// Also run phase 2 now (the MIR checks).
        #[arg(long)]
        full: bool,
    },
    /// Show the check of the session, or of a tagged commit. Phase 1 runs again. Phase 2 comes
    /// only from a check on this machine (else it starts now), and with a commit the command
    /// waits for it (at most 600 seconds). An empty change set starts no build.
    #[command(display_order = 4)]
    Status {
        commit: Option<String>,
        /// Wait at most this many seconds for phase 2. With a commit, this is the default.
        #[arg(long, num_args = 0..=1, default_missing_value = "600")]
        wait: Option<u64>,
        /// With a commit: do not wait for phase 2. Print the present state.
        #[arg(long, conflicts_with = "wait")]
        no_wait: bool,
        /// Print the facts and the claims of each step.
        #[arg(long)]
        verbose: bool,
        /// Do not run the build code that the change set changes (a build script, a proc macro
        /// crate, a cargo configuration file). The steps from that change on get no check.
        #[arg(long)]
        no_build_code: bool,
        /// (removed) The command runs the build code by default.
        #[arg(long, hide = true, conflicts_with = "no_build_code")]
        trust_build_code: bool,
    },
    /// Review the session or a tagged commit: the UI, or a standalone report.
    #[command(display_order = 5)]
    Review {
        /// `session` (default) or a commit.
        target: Option<String>,
        /// Write a Markdown report to this file.
        #[arg(long)]
        md: Option<PathBuf>,
        /// Write a standalone HTML report to this file.
        #[arg(long)]
        html: Option<PathBuf>,
        /// With `--md`: add the change tree, each flow view, and each source.
        #[arg(long)]
        full: bool,
        /// Wait at most this many seconds for the background check.
        #[arg(long, default_value_t = 600)]
        wait: u64,
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Do not run the build code that the change set changes (a build script, a proc macro
        /// crate, a cargo configuration file). The steps from that change on get no check.
        #[arg(long)]
        no_build_code: bool,
        /// (removed) The command runs the build code by default.
        #[arg(long, hide = true, conflicts_with = "no_build_code")]
        trust_build_code: bool,
    },
    /// Run the background jobs, then stop (normally started by a step and by `tag`).
    #[command(hide = true)]
    Worker,
    /// Check the change set of the session of this folder (a result for the agent). It takes
    /// no commit: for the result of a commit, use `semilla status <commit>`.
    Verify {
        /// (not valid) `verify` takes no commit.
        #[arg(hide = true)]
        commit: Option<String>,
        /// Require groups (the final check before a review).
        #[arg(long)]
        r#final: bool,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        /// Do not run the build code that the change set changes (a build script, a proc macro
        /// crate, a cargo configuration file). The steps from that change on get no check.
        #[arg(long)]
        no_build_code: bool,
        /// (removed) The command runs the build code by default.
        #[arg(long, hide = true, conflicts_with = "no_build_code")]
        trust_build_code: bool,
    },
    /// (old protocol, for the replay) Suggest claims for the uncovered changes of the last step.
    #[command(hide = true)]
    SuggestClaims,
    /// (old protocol, for the replay) Declare a group.
    #[command(hide = true)]
    Group {
        id: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "")]
        why: String,
        /// The step indexes, for example `0,1`.
        #[arg(long, value_delimiter = ',')]
        steps: Vec<usize>,
    },
    /// (old protocol, for the replay) Show the subgroup suggestion of a group, or set the layout from a JSON file.
    #[command(hide = true)]
    Subgroups {
        group: String,
        #[arg(long)]
        set: Option<PathBuf>,
    },
    /// Print the expansion of each macro call at a place, before and after the step, with a
    /// line diff (design 63): `semilla expand src/lib.rs:4`, `semilla expand shop::price`,
    /// `semilla expand base!` (each call of the macro, also through a different macro).
    /// `semilla expand f3 --step 0` prints each text of the fact `f3` in full (R71.1-1), and
    /// `semilla expand --step 0` prints the full text of the step (R76.1-1): a line with a cut
    /// names one of these commands.
    ///
    /// The default step is the working tree against `HEAD` (for a fact and for a step: the
    /// working tree against the last stored step). A step is a stored step of the session, the
    /// step that the last `semilla step` printed and did not store, or with `--commit` a step of
    /// the note of a commit. The command builds the compiled records only if the cache has no
    /// record of the two trees.
    Expand {
        /// `FILE:LINE` (`FILE:-LINE` for a line of the old tree), an item path, a macro name
        /// with `!`, or a fact number (`f3`). With no place: the full text of the step.
        place: Option<String>,
        /// A step of the session (a stored step, or the step that the last `semilla step`
        /// printed and did not store), or with `--commit` a step of the note of the commit.
        #[arg(long)]
        step: Option<usize>,
        /// A commit with a note of Semilla: the step is a step of its note.
        #[arg(long)]
        commit: Option<String>,
        /// Print each line (no cut).
        #[arg(long)]
        full: bool,
        /// Print only the expansion before the step.
        #[arg(long, conflicts_with = "after")]
        before: bool,
        /// Print only the expansion after the step.
        #[arg(long)]
        after: bool,
        /// Print each macro call of the step whose expanded code differs, with the class of
        /// each difference and its data (design 118). The step result does not change.
        #[arg(long, conflicts_with_all = ["place", "before", "after", "full"])]
        macros: bool,
    },
    /// Build the index of the working tree in `.semilla/index.json`.
    Index,
    /// Remove each entry of the build code cache that no stored step uses, and the folder of
    /// the build check: `semilla cache --clean`.
    Cache {
        /// Remove the entries and the folder, and print the freed size.
        #[arg(long)]
        clean: bool,
    },
    /// (old protocol, for the replay) Print the change tree.
    #[command(hide = true)]
    Show,
    /// After `git commit`: the final check with the result and the git note (default HEAD).
    ///
    /// A commit with no change set of the agent gets a tag after the commit (design 62): one step
    /// from the tree of the first parent to the tree of the commit, with the facts of `semilla
    /// step`. `A..B` tags each commit of the first-parent chain from A (not included) to B. The
    /// command changes no file, not the index, not HEAD, and not the session: it writes only the
    /// git note. An open item (a spotlight with no reason, a build that fails) does not stop the
    /// tag; the exit code is then 1, and `semilla fact --commit` adds the reasons.
    #[command(display_order = 3)]
    Tag {
        /// A commit (default HEAD), or a range `A..B`.
        commit: Option<String>,
        /// A removed option (design 83).
        #[arg(long, hide = true)]
        compiled: bool,
        /// A removed option (design 83).
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
        /// A tag after the commit: make the note of a commit again. The facts, the tags, and the
        /// reasons of the agent stay; the output names each one that does not hold.
        #[arg(long)]
        again: bool,
    },
    /// Load the change set of a tagged commit for a review.
    Load { commit: String },
    /// Start the local review UI.
    Ui {
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Do not run the build code that the change set changes (a build script, a proc macro
        /// crate, a cargo configuration file). The steps from that change on get no check.
        #[arg(long)]
        no_build_code: bool,
        /// (removed) The command runs the build code by default.
        #[arg(long, hide = true, conflicts_with = "no_build_code")]
        trust_build_code: bool,
    },
    /// Serve the agent tools over MCP (stdio).
    Mcp,
    /// Print the optional claims, or the details of one.
    #[command(display_order = 6)]
    Ops { name: Option<String> },
}

#[derive(Subcommand)]
enum IntentAction {
    /// Compile the intent files with rustc against the two versions (design 78): the errors of
    /// rustc (with their codes, the caret, and the suggestions), then the errors of Semilla for
    /// the meaning of the attributes. The default files: each `.rs` file of
    /// `.semilla/intent/`. The default step: the working tree against `HEAD`. The command
    /// builds the two trees only if the cache has no build of them. It runs no claim check:
    /// `semilla step --intent FILE` gives the results. The intent crate compiles against a
    /// checked build configuration: of the stored step with `--step N`, else of the options of
    /// the build configurations (`--features a`; the default is `dev`). An option of the list
    /// replaces the list of a stored step for this check only.
    Check {
        /// The intent files.
        files: Vec<PathBuf>,
        /// A stored step of the session.
        #[arg(long)]
        step: Option<usize>,
        /// The same data as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The documentation of the method form of the intent file (design 105): the guide, the type
    /// `Behavior`, and each method of `Step` with its meaning, its check, its output, and an
    /// example. Plain text: no network and no browser.
    Doc {
        /// [R137-4] Print the guide of the tree intent file (`.semilla/intent/step.intent`, a
        /// list of transformations of the old syntax tree, design 137).
        #[arg(long)]
        tree: bool,
    },
    /// The long text of a code: a code of Semilla (`S0107`) or of rustc (`E0425`).
    Explain {
        /// The code.
        code: String,
    },
}

#[derive(Subcommand)]
enum PairAction {
    /// Say why the removed item and the added item are really two items.
    Refuse {
        old: String,
        new: String,
        #[arg(long)]
        reason: String,
    },
    /// Remove a refusal.
    Unrefuse { old: String, new: String },
}

#[derive(Subcommand)]
enum ReplayAction {
    /// Save the work (or a commit) as the target, and put the base tree in the working tree.
    Begin {
        /// Replay this commit. The base is its parent.
        #[arg(long)]
        commit: Option<String>,
    },
    /// List the hunks that remain between the working tree and the target.
    Status,
    /// Write a draft plan of all steps (JSON), from the base to the target.
    Plan {
        /// The plan file (default `.semilla/plan.json`). `-` prints the plan.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Apply a whole plan: start again from the base, run each step, and check the change set.
    Apply {
        /// The plan file (default `.semilla/plan.json`).
        plan: Option<PathBuf>,
        /// Also run phase 2 now (the MIR checks), and wait for it.
        #[arg(long)]
        full: bool,
        /// A removed option (design 83).
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
    },
    /// Copy a part of the target into the working tree: `FILE`, `FILE:LINE`, `FILE:START-END`
    /// (target lines), or an item path.
    Take { spec: Vec<String> },
    /// End the replay. The working tree must be the target.
    End,
    /// Stop the replay, remove its steps, and restore the working tree.
    Abort,
}

#[derive(Subcommand)]
enum StepAction {
    /// Start a step.
    Begin { intent: String },
    /// End the open step.
    End {
        /// A removed option (design 83).
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
    },
    /// Open the last step again, to fix its claims.
    Reopen,
    /// Change the intent of the open step.
    Edit {
        #[arg(long)]
        intent: Option<String>,
    },
    /// Remove the open step when it has no change, or the last step when it is empty.
    Drop,
}

/// Prints the time of a phase to stderr when `SEMILLA_TIMING` is set.
pub fn timing(phase: &str, started: std::time::Instant) {
    if std::env::var_os("SEMILLA_TIMING").is_some() {
        eprintln!("[timing] {phase}: {:.2} s", started.elapsed().as_secs_f64());
    }
}

/// A total of the time of a phase that runs many times (batch 5x, part F).
pub struct TimeTotal {
    nanos: std::sync::atomic::AtomicU64,
    count: std::sync::atomic::AtomicU64,
}

impl TimeTotal {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            nanos: std::sync::atomic::AtomicU64::new(0),
            count: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Adds the time from `started` to now.
    pub fn add(&self, started: std::time::Instant) {
        self.nanos
            .fetch_add(crate::num::time_u64(started.elapsed().as_nanos()), std::sync::atomic::Ordering::Relaxed);
        self.count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Prints the total to stderr when `SEMILLA_TIMING` is set, and starts a new total.
    pub fn print(&self, phase: &str) {
        let nanos = self.nanos.swap(0, std::sync::atomic::Ordering::Relaxed);
        let count = self.count.swap(0, std::sync::atomic::Ordering::Relaxed);
        if std::env::var_os("SEMILLA_TIMING").is_some() && count > 0 {
            eprintln!("[timing] total of {phase} ({count} times): {:.2} s", crate::num::in_unit(nanos, 1e9));
        }
    }
}

impl Default for TimeTotal {
    fn default() -> Self {
        Self::new()
    }
}

fn main() -> ExitCode {
    // [R96.7-1] The time line of the tasks starts with the process.
    semilla_core::tasks::start_line();
    recstore::async_writes();
    let cli = Cli::parse();
    let result = run(cli);
    // [R99.7-1] The end of a command is on the time line (design 99).
    let end_span = semilla_core::tasks::span("the end of the command");
    // [R96.9-2] The end of a command waits for the writes of the store in their own threads.
    recstore::join_writes();
    drop(end_span);
    semilla_core::tasks::print_line();
    match result {
        Ok(code) => code,
        Err(error) => {
            // A rejected result is not a tool error: its first line is the result line.
            match error.downcast_ref::<app::Rejected>() {
                Some(rejected) => eprintln!("{rejected}"),
                // An error can have more than one line (the output of a tool), and it can hold
                // text of the agent: each next line gets an indent.
                None => eprintln!("error: {}", semilla_core::text::block_indent(&format!("{error:#}"), "  ")),
            }
            ExitCode::from(2)
        }
    }
}

/// True if a phase 1 report has no problem except the pending body proofs. A false fact of the
/// agent is a problem, as for `semilla step` (design 54.13).
fn phase1_ok(report: &semilla_core::Report) -> bool {
    report.organization.is_empty()
        && report.steps.iter().all(|step| {
            step.errors.is_empty()
                && step.uncovered.is_empty()
                && !step.facts.iter().any(semilla_core::report::Fact::open_spotlight)
                && step.claims.iter().all(|c| c.status.is_verified() || c.status.is_pending())
                && step.agent_facts.iter().all(|fact| !fact.rejects())
                && step.tags.iter().all(|tag| tag.error.is_none())
        })
}

/// What a command does with changed build code (design 28). Each command runs it in the
/// sandbox. A command with `--no-build-code` does not run it.
fn command_mode(command: &Command) -> buildcode::Mode {
    use buildcode::Mode;
    match command {
        Command::Status { no_build_code: true, .. }
        | Command::Review { no_build_code: true, .. }
        | Command::Ui { no_build_code: true, .. }
        | Command::Verify { no_build_code: true, .. } => Mode::NoBuildCode,
        _ => Mode::Run,
    }
}

/// True for a command that shows the change set of a different person (design 28.2): each
/// command that is not an agent command. `status` with no commit shows the session of the agent.
/// The worker has the mode of its job.
fn is_reviewer_command(command: &Command) -> bool {
    !matches!(
        command,
        Command::Step { .. }
            | Command::Fact { .. }
            | Command::Remaining { .. }
            | Command::Undo
            | Command::OldStep { .. }
            | Command::Check { .. }
            | Command::Tag { .. }
            | Command::Replay { .. }
            | Command::Index
            | Command::Cache { .. }
            | Command::Worker
            | Command::Status { commit: None, .. }
    )
}

/// The line for the option `--trust-build-code`, which is gone (design 28.3).
const OLD_OPTION_LINE: &str =
    "The option --trust-build-code is gone: the command runs changed build code in the sandbox by default. Remove the option.";

/// [R83.1-1] The error line of a removed option or variable of the mode (design 83), or `None`.
/// Each step builds the two trees and has their MIR, and each step runs the build check.
fn removed_option(command: &Command) -> Option<String> {
    const MIR: &str = "Semilla has one mode, and each step builds the two trees and has their MIR";
    const CHECK: &str = "each step runs the build check, and a step that does not build is not stored";
    let set = |name: &str| std::env::var(name).is_ok_and(|value| !value.is_empty() && value != "0");
    let (compiled, no_check) = match command {
        Command::Step { compiled, no_check, .. } | Command::Tag { compiled, no_check, .. } => (*compiled, *no_check),
        Command::Replay {
            action: ReplayAction::Apply { no_check, .. },
        }
        | Command::OldStep {
            action: StepAction::End { no_check },
        } => (false, *no_check),
        _ => (false, false),
    };
    let line = |what: &str, why: &str| Some(format!("{what} is gone (design 83): {why}. Remove it."));
    if compiled {
        line("the option `--compiled`", MIR)
    } else if no_check {
        line("the option `--no-check`", CHECK)
    } else if set("SEMILLA_COMPILED") {
        line("the variable `SEMILLA_COMPILED`", MIR)
    } else if set("SEMILLA_NO_CHECK") {
        line("the variable `SEMILLA_NO_CHECK`", CHECK)
    } else {
        None
    }
}

impl IntentAction {
    /// The text of `semilla intent doc`: the guide of the tree intent file with `--tree`, else
    /// the documentation of the method form.
    fn doc(tree: bool) -> String {
        if tree {
            semilla_transform::GUIDE.to_string()
        } else {
            semilla_intent::methods::documentation()
        }
    }
}

/// True if the command line has the old option.
fn has_old_option(command: &Command) -> bool {
    matches!(
        command,
        Command::Status { trust_build_code: true, .. }
            | Command::Review { trust_build_code: true, .. }
            | Command::Ui { trust_build_code: true, .. }
            | Command::Verify { trust_build_code: true, .. }
    )
}

/// Removes each folder of `PATH` that is relative or in the repository folder. Semilla starts
/// `git`, `cargo`, and `rustc` by name. The agent controls the repository folder, so a program
/// there is never one of these tools (invariant I5).
fn safe_path(dir: &std::path::Path) {
    let Some(path) = std::env::var_os("PATH") else { return };
    // The repository folder: the first parent folder with a `.git` entry. Git is not asked,
    // because the search for git uses `PATH`.
    let start = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let root = start
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(std::path::Path::to_path_buf);
    let kept: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|entry| entry.is_absolute() && root.as_ref().is_none_or(|root| !store::is_inside(entry, root)))
        .collect();
    if let Ok(joined) = std::env::join_paths(kept) {
        // No other thread runs yet: this is the start of `main`.
        unsafe { std::env::set_var("PATH", joined) };
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let dir = cli.repo.clone().unwrap_or(std::env::current_dir()?);
    store::set_fresh(cli.fresh);
    safe_path(&dir);
    // [R83.1-1] A removed option of the mode is one error line, before each other work.
    if let Some(line) = removed_option(&cli.command) {
        anyhow::bail!("{line}");
    }
    // [R105.2-1] The documentation of the method form needs no repository.
    if let Command::Intent {
        action: IntentAction::Doc { tree },
    } = &cli.command
    {
        print!("{}", IntentAction::doc(*tree));
        return Ok(ExitCode::SUCCESS);
    }
    if matches!(cli.command, Command::Mcp) {
        mcp::serve(&dir)?;
        return Ok(ExitCode::SUCCESS);
    }
    // [R85.2-1] The list of the options is checked before each other work: a wrong name is
    // one error line with the exit code 2.
    let config_options = configs::Options {
        release: cli.release,
        features: cli.features.clone(),
        all_features: cli.all_features,
        no_default_features: cli.no_default_features,
        configurations: cli.configuration.clone(),
    }
    .list()?;
    let mut app = App::open(&dir)?;
    // [R85.3-1] A command that makes a step gives the list to the new step. [R85.3-2] A command
    // that checks stored steps checks them with the list of the option, for this check only.
    match (&cli.command, config_options) {
        (_, None) => {}
        (Command::Step { .. } | Command::OldStep { .. } | Command::Replay { .. } | Command::Tag { .. }, Some(config_options)) => {
            app.new_list = config_options;
        }
        // [R107.1-3] `remaining` checks the stored step with the list of the option for this
        // check only, as `status` does; with no option it uses the list of the stored step.
        (
            Command::Status { .. }
            | Command::Review { .. }
            | Command::Verify { .. }
            | Command::Ui { .. }
            | Command::Load { .. }
            | Command::Expand { .. }
            | Command::Intent { .. }
            | Command::Check { .. }
            | Command::Remaining { .. },
            Some(config_options),
        ) => configs::set_override(Some(config_options)),
        (_, Some(_)) => anyhow::bail!("{}", configs::form_error("this command takes no option of the build configurations")),
    }
    app.mode = command_mode(&cli.command);
    // A reviewer command runs changed build code only with the full sandbox, or with the option.
    if is_reviewer_command(&cli.command) {
        let (mode, line) = buildcode::reviewer_mode(app.mode, cli.build_code_no_sandbox);
        app.mode = mode;
        if let Some(line) = line {
            eprintln!("{line}");
        }
    }
    if has_old_option(&cli.command) {
        eprintln!("{OLD_OPTION_LINE}");
    }
    app.run_command(cli.command)
}
