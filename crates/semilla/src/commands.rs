//! The run of each command of the command line on an open repository. Each group of commands
//! is one method: it runs a command of its group, or gives the command to the next group.

use std::ops::ControlFlow::{self, Break, Continue};
use std::process::ExitCode;

use anyhow::{Context, Result};

use crate::app::{self, App};
use crate::{Command, onestep};
use semilla_repo::timing::timing;

#[path = "commands_result.rs"]
mod result;

/// The exit code of a command of the group, or the command for the next group.
type Handled = Result<ControlFlow<ExitCode, Command>>;

impl App {
    /// Runs one command and gives its exit code. `semilla mcp` and `semilla intent` run
    /// before the app opens.
    pub(crate) fn run_command(&mut self, command: Command) -> Result<ExitCode> {
        let command = match self.step_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        let command = match self.result_command(command)? {
            Break(code) => return Ok(code),
            Continue(command) => command,
        };
        self.tool_command(command)
    }

    /// The commands that make or remove a step: `step` and `undo`.
    fn step_command(&mut self, command: Command) -> Handled {
        match command {
            Command::Step { intent, group, .. } => {
                let intent = intent.context("give the intent: `semilla step \"<intent>\"`")?;
                let request = onestep::StepRequest {
                    intent,
                    group,
                    configurations: self.new_list.clone(),
                };
                return self.step_with_clean(&request).map(Break);
            }
            Command::Undo => println!("{}", self.undo()?),
            other => return Ok(Continue(other)),
        }
        Ok(Break(ExitCode::SUCCESS))
    }

    /// `semilla step`: the step, then the clean of the build code cache.
    fn step_with_clean(&mut self, request: &onestep::StepRequest) -> Result<ExitCode> {
        // The output first, then the clean of the cache.
        use std::io::Write as _;
        let (text, stored) = self.step_once(request)?;
        print!("{text}");
        let _ = std::io::stdout().flush();
        // Design 37.22: the build code cache keeps the entries of the stored steps and the
        // newest other entries. A failure of the clean is not a failure of the step.
        // The build check has its own folder (design 53).
        let started = std::time::Instant::now();
        let clean_span = semilla_core::tasks::span("the clean of the build code cache");
        let _ = self.clean_build_code(app::BUILD_CODE_KEEP);
        drop(clean_span);
        timing("clean the build code cache", started);
        if !stored {
            // A return runs `Drop` in the caller: it removes the temporary cache folder of
            // `--fresh`.
            return Ok(ExitCode::from(1));
        }
        Ok(ExitCode::SUCCESS)
    }

    /// The other commands: `index`, `expand`, and `cache`. The groups before this one run each
    /// other command.
    fn tool_command(&mut self, command: Command) -> Result<ExitCode> {
        match command {
            Command::Index => println!("{}", self.index()?),
            Command::Expand {
                place,
                step,
                commit,
                full,
                before,
                after,
                macros,
            } => {
                if macros {
                    print!("{}", self.expand_macros(step, commit.as_deref())?);
                    return Ok(ExitCode::SUCCESS);
                }
                let sides = if before {
                    semilla_verify::expand::Sides::Before
                } else if after {
                    semilla_verify::expand::Sides::After
                } else {
                    semilla_verify::expand::Sides::Both
                };
                print!("{}", self.expand(place.as_deref(), step, commit.as_deref(), full, sides)?);
            }
            Command::Cache { clean: false } => println!(
                "Run `semilla cache --clean`: it removes each entry of the build code cache that no stored step uses, and the folder of the build check."
            ),
            Command::Cache { clean: true } => self.cache_clean()?,
            // `semilla mcp` and `semilla intent` run before the app opens, and the groups
            // before this one run each other command.
            _ => unreachable!(),
        }
        Ok(ExitCode::SUCCESS)
    }

    /// `semilla cache --clean`.
    fn cache_clean(&mut self) -> Result<()> {
        // A background check can build in an entry now. The clean waits for its end.
        let lock = std::fs::File::create(self.repo.cache_dir().join("worker.lock"))?;
        lock.lock()?;
        let (count, size) = self.clean_build_code(0)?;
        lock.unlock()?;
        let entries = if count == 1 { "entry" } else { "entries" };
        println!(
            "removed {count} {entries} of the build code cache that no stored step uses: {} freed",
            app::size_text(size)
        );
        // Design 53.2: the folder of the build check. The next build check is cold.
        // A cache with no such folder has no line.
        if let Some(size) = self.clean_build_check()? {
            println!(
                "removed the folder of the build check: {} freed (the next build check builds each dependency again)",
                app::size_text(size)
            );
        }
        // [R89.4-2] The entries of the database that no folder of the cache can use. The
        // output of the command does not change.
        // [R91.4-1] Also each stored result of a pair of trees that no stored step has.
        let live = self.store_live();
        let _ = semilla_compiled::recstore::clean_database(&self.repo.cache_dir(), &live);
        Ok(())
    }
}
