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

mod app;
mod background;
mod buildcheck;
mod buildcode;
mod commands;
mod configs;
mod graph_page;
mod intent_review;
mod live;
mod mcp;
mod num;
mod onestep;
mod oracle;
mod place;
mod recstore;
mod relocate;
mod typecheck;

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
    after_help = "The loop: edit the code, write the tree intent file `.semilla/intent/step.intent`, then `semilla step \"<intent>\"`. At the end: `git commit`, then `semilla tag`."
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
    /// Check and store one step: `semilla step "<intent>" [--group T]`.
    ///
    /// The first argument is always the intent. `step` has no subcommand: each word is a valid
    /// intent, also `edit` or `end`. The step reads the tree intent file
    /// `.semilla/intent/step.intent` (design 137, 144), runs the build check, and runs the type
    /// checker of TypeScript, Python, and Go. A step whose file does not give `EQUAL`, whose code
    /// does not build, or that makes a type error is not stored.
    #[command(display_order = 1)]
    Step {
        /// The intent of the step.
        intent: Option<String>,
        /// The group title. Steps with the same title make one group.
        #[arg(long)]
        group: Option<String>,
        /// A removed option (design 83): each step builds the two trees and has their MIR.
        #[arg(long, hide = true)]
        compiled: bool,
        /// A removed option (design 83): each step runs the build check.
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
    },
    /// Read the intent guide or review a mapping between two source trees.
    #[command(display_order = 7)]
    Intent {
        #[command(subcommand)]
        action: intent_review::IntentAction,
    },
    /// Remove the last stored step (the working tree keeps its changes).
    #[command(display_order = 2)]
    Undo,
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
        /// Print the judgment of each statement of each step.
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
        /// Write the graph page to this file, with its names and types. It works with no server.
        #[arg(long, value_name = "FILE")]
        graph: Option<PathBuf>,
        /// Start no language server: the graph page has no names and no types.
        #[arg(long)]
        no_analyzer: bool,
        /// Print each removed line of the review of each statement too (no fold of removed
        /// code). With `--md`: also add the change tree and each source.
        #[arg(long)]
        full: bool,
        /// The short form of the review of each statement: also fold new code above a
        /// limit, long new doc texts, and new tables of literals.
        #[arg(long, conflicts_with = "full")]
        folded: bool,
        /// With `--md` or `--html`: also print the review of each statement on the terminal.
        #[arg(long)]
        print: bool,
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
    /// Print the expansion of each macro call at a place, before and after the step, with a
    /// line diff (design 63): `semilla expand src/lib.rs:4`, `semilla expand shop::price`,
    /// `semilla expand base!` (each call of the macro, also through a different macro).
    /// `semilla expand --step 0` prints the full text of the step (R76.1-1): a line with a cut
    /// names this command.
    ///
    /// The default step is the working tree against `HEAD` (for a step: the working tree
    /// against the last stored step). A step is a stored step of the session, the
    /// step that the last `semilla step` printed and did not store, or with `--commit` a step of
    /// the note of a commit. The command builds the compiled records only if the cache has no
    /// record of the two trees.
    Expand {
        /// `FILE:LINE` (`FILE:-LINE` for a line of the old tree), an item path, or a macro name
        /// with `!`. With no place: the full text of the step.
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
    /// After `git commit`: the final check of the change set of the session, with the result
    /// and the git note on the commit (default HEAD).
    #[command(display_order = 3)]
    Tag {
        /// A commit (default HEAD).
        commit: Option<String>,
        /// A removed option (design 83).
        #[arg(long, hide = true)]
        compiled: bool,
        /// A removed option (design 83).
        #[arg(long = "no-check", hide = true)]
        no_check: bool,
    },
    /// Load the change set of a tagged commit for a review.
    Load { commit: String },
    /// Start the local review UI.
    Ui {
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Start no language server: the graph page has no names and no types.
        #[arg(long)]
        no_analyzer: bool,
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
            | Command::Undo
            | Command::Tag { .. }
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
        .filter(|entry| entry.is_absolute() && root.as_ref().is_none_or(|root| !semilla_repo::store::is_inside(entry, root)))
        .collect();
    if let Ok(joined) = std::env::join_paths(kept) {
        // No other thread runs yet: this is the start of `main`.
        unsafe { std::env::set_var("PATH", joined) };
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let dir = cli.repo.clone().unwrap_or(std::env::current_dir()?);
    semilla_repo::store::set_fresh(cli.fresh);
    safe_path(&dir);
    // [R83.1-1] A removed option of the mode is one error line, before each other work.
    if let Some(line) = removed_option(&cli.command) {
        anyhow::bail!("{line}");
    }
    if let Command::Intent { action } = &cli.command {
        return action.run();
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
        (Command::Step { .. } | Command::Tag { .. }, Some(config_options)) => {
            app.new_list = config_options;
        }
        (
            Command::Status { .. }
            | Command::Review { .. }
            | Command::Verify { .. }
            | Command::Ui { .. }
            | Command::Load { .. }
            | Command::Expand { .. },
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
