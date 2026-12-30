//! An open program: a program of the sandbox that speaks with Semilla over its standard streams.
//!
//! A build runs to its end, and then Semilla reads its output. An open program stays: Semilla
//! writes to its standard input and reads from its standard output while it runs.
//!
//! No process of an open program stays after the end of Semilla, also after `SIGKILL` of
//! Semilla. A guard gives this rule. The guard is the launcher with the word [`GUARD`]: it has one
//! thread and no sandbox, and it leads the process group. It starts the launcher with the plan,
//! and that launcher starts the program. When the Semilla thread that starts the guard stops, the
//! kernel sends `SIGTERM` to the guard, and the guard sends `SIGKILL` to the group. The seccomp
//! filter stops `setsid` and `setpgid`, so each process of the program is in the group.

use std::ffi::{OsStr, OsString};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus};
use std::time::Duration;

use super::launch::{FAILED, Launcher};
use super::{Sandbox, group};

/// The first argument of a launcher that is a guard. The process id of Semilla follows it.
pub(super) const GUARD: &str = "--guard";

/// The command of an open program. The caller adds the arguments, the environment, the folder,
/// and the standard streams of the program to it, as to a [`Command`].
#[derive(Debug)]
pub struct OpenCommand(Command);

impl std::ops::Deref for OpenCommand {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.0
    }
}

impl std::ops::DerefMut for OpenCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.0
    }
}

impl Sandbox {
    /// The command that runs `program` in the sandbox as an open program: each limit that
    /// [`missing`](super::missing) does not name.
    ///
    /// # Errors
    /// Returns the cause when a limit cannot start or when no launcher is found.
    pub fn open(&self, program: impl AsRef<OsStr>) -> Result<OpenCommand, String> {
        let mut plan = self.plan()?;
        plan.open = true;
        let mut command = Command::new(Launcher::find()?);
        command
            .arg(GUARD)
            .arg(std::process::id().to_string())
            .args(plan.args())
            .arg("--")
            .arg(program);
        Ok(OpenCommand(command))
    }
}

impl OpenCommand {
    /// Starts the program. The thread that calls this method must live as long as the program:
    /// the program stops with the thread.
    ///
    /// # Errors
    /// Returns the error of the operating system when the launcher cannot start.
    pub fn start(&mut self) -> std::io::Result<OpenChild> {
        group::start(&mut self.0);
        Ok(OpenChild {
            child: self.0.spawn()?,
            status: None,
        })
    }
}

/// An open program that runs. The end of the value stops each process of the program.
#[derive(Debug)]
pub struct OpenChild {
    child: Child,
    /// The state of the program after its end.
    status: Option<ExitStatus>,
}

impl OpenChild {
    /// The standard input, if the command gives it as a pipe. The second call gives `None`.
    pub fn input(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    /// The standard output, if the command gives it as a pipe. The second call gives `None`.
    pub fn output(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// Waits until the program ends, and then stops each process that it left. The result is
    /// `None` when the program still runs at the end of `limit`.
    ///
    /// # Errors
    /// Returns the error of the operating system when the state cannot be read.
    pub fn wait(&mut self, limit: Duration) -> std::io::Result<Option<ExitStatus>> {
        if self.status.is_none() && group::ends_within(&mut self.child, limit)? {
            group::stop(self.child.id());
            self.status = Some(self.child.wait()?);
        }
        Ok(self.status)
    }
}

impl Drop for OpenChild {
    fn drop(&mut self) {
        // The state in the process table keeps the number of the group. A program with a known
        // end has no such state, and its group is stopped.
        if self.status.is_none() {
            group::stop(self.child.id());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The guard process.
pub(super) struct Guard;

impl Guard {
    /// Runs the launcher with `args` until its end. The first argument is the process id of
    /// Semilla. The function returns only with an error.
    pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<std::convert::Infallible, String> {
        let parent = args
            .next()
            .and_then(|id| id.to_str()?.parse::<u32>().ok())
            .ok_or_else(|| format!("the word {GUARD} needs a process id"))?;
        group::guard(parent)?;
        let launcher = std::env::current_exe().map_err(|error| format!("cannot find the launcher ({error})"))?;
        let status = Command::new(launcher)
            .args(args)
            .status()
            .map_err(|error| format!("cannot start the launcher ({error})"))?;
        std::process::exit(status.code().unwrap_or(FAILED))
    }
}
