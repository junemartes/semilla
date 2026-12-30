//! The launcher of a build process.
//!
//! A process with more than one thread runs no code of Semilla and no handler of a library
//! between `fork` and `exec`: a lock that a different thread holds at the `fork` stays locked in
//! the copy forever. So Semilla starts each build with a plain spawn (`posix_spawn`, which runs no
//! closure and no `pthread_atfork` handler), and the program of that spawn is the launcher
//! `semilla-sandbox`. The launcher has one thread. It applies the set-up of the build to itself,
//! in this order, and then it starts the program of the build with `exec`:
//!
//! 1. the signal at the death of the parent (`SIGKILL`);
//! 2. no new privileges, the Landlock rule set, the close of each open file except the three
//!    standard ones, and the seccomp filter (each part only for a limit that the plan names);
//! 3. the start signal: `/dev/null` replaces the start pipe on the standard input. An open
//!    program (see [`super::open`]) keeps its standard input, and it has no start signal.
//!
//! The parent waits for the start signal with a time limit ([`START_LIMIT`]). A launcher that
//! cannot apply a part writes one line with [`PREFIX`] and ends with [`FAILED`]: the build does
//! not run.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::open::{GUARD, Guard};
use super::{Network, OwnGroup};

/// The name of the launcher program.
pub(super) const NAME: &str = "semilla-sandbox";

/// The exit code of a launcher that cannot start the program.
pub(super) const FAILED: i32 = 125;

/// The start of the error line of a launcher that cannot start the program.
pub(super) const PREFIX: &str = "semilla-sandbox: ";

/// The time limit from the spawn of the launcher to the start of the program. The set-up is a
/// few system calls, so the limit never stops a launcher that works.
pub(super) const START_LIMIT: Duration = Duration::from_secs(60);

/// One Landlock rule: the rights on a path and on each path below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rule {
    pub(super) access: u64,
    pub(super) path: PathBuf,
}

/// The rule set of the write limit and the read limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Landlock {
    /// The network rights that the rule set handles (Landlock version 4), or 0.
    pub(super) net: u64,
    /// The one port that a TCP connection can go to.
    pub(super) port: Option<u64>,
    pub(super) rules: Vec<Rule>,
}

/// The set-up of one build process. The parent makes it, and the launcher applies it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// The write limit and the read limit, or `None`.
    pub(super) landlock: Option<Landlock>,
    /// The network limit, with the part of the network that stays open: the close of the open files
    /// and the seccomp filter.
    pub(super) filter: Option<Network>,
    /// What the filter answers to a program that asks for a process group of its own.
    pub(super) own_group: OwnGroup,
    /// True for an open program: the standard input is a stream of the program.
    pub(super) open: bool,
}

impl Plan {
    /// The arguments of the launcher for this plan, before the `--` and the program.
    pub(super) fn args(&self) -> Vec<OsString> {
        let landlock = self.landlock.iter().flat_map(|landlock| {
            let rules = landlock.rules.iter().flat_map(|rule| {
                [
                    OsString::from("--rule"),
                    rule.access.to_string().into(),
                    rule.path.clone().into_os_string(),
                ]
            });
            let port = landlock.port.map(|port| [OsString::from("--port"), port.to_string().into()]);
            let start = [OsString::from("--landlock"), landlock.net.to_string().into()];
            start.into_iter().chain(port.into_iter().flatten()).chain(rules)
        });
        let filter = self.filter.map(|network| {
            OsString::from(match network {
                Network::None => "--filter",
                Network::Https => "--filter-https",
            })
        });
        let open = self.open.then(|| OsString::from("--open"));
        let own_group = (self.own_group == OwnGroup::Ignored).then(|| OsString::from("--ignore-groups"));
        landlock.chain(filter).chain(own_group).chain(open).collect()
    }

    /// Reads one word of the plan, and the values that the word takes.
    fn take(&mut self, word: &OsStr, rest: &mut impl Iterator<Item = OsString>) -> Result<(), String> {
        let mut number = || {
            rest.next()
                .and_then(|value| value.to_str().and_then(|text| text.parse::<u64>().ok()))
                .ok_or_else(|| format!("the word {} needs a number", word.display()))
        };
        match word.as_bytes() {
            b"--landlock" => {
                self.landlock = Some(Landlock {
                    net: number()?,
                    port: None,
                    rules: Vec::new(),
                });
            }
            b"--port" => {
                let port = number()?;
                self.landlock.as_mut().ok_or("the word --port comes after --landlock")?.port = Some(port);
            }
            b"--rule" => {
                let access = number()?;
                let path = rest.next().ok_or("the word --rule needs a path")?.into();
                self.landlock
                    .as_mut()
                    .ok_or("the word --rule comes after --landlock")?
                    .rules
                    .push(Rule { access, path });
            }
            b"--filter" => self.filter = Some(Network::None),
            b"--filter-https" => self.filter = Some(Network::Https),
            b"--ignore-groups" => self.own_group = OwnGroup::Ignored,
            b"--open" => self.open = true,
            _ => return Err(format!("the word {} is not known", word.display())),
        }
        Ok(())
    }
}

/// A command of a build. The program of the command is the launcher. The caller adds the
/// arguments, the environment, and the folder of the build program to it, as to a [`Command`].
#[derive(Debug)]
pub struct BuildCommand {
    command: Command,
    /// The build program, for the error of a start that does not end.
    pub(super) program: OsString,
    pub(super) start_limit: Duration,
}

impl BuildCommand {
    /// The command that starts `program` through the launcher at `launcher` with `plan`.
    pub(super) fn new(launcher: &std::path::Path, plan: &Plan, program: &OsStr) -> BuildCommand {
        let mut command = Command::new(launcher);
        command.args(plan.args()).arg("--").arg(program);
        BuildCommand {
            command,
            program: program.to_os_string(),
            start_limit: START_LIMIT,
        }
    }
}

impl std::ops::Deref for BuildCommand {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.command
    }
}

impl std::ops::DerefMut for BuildCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.command
    }
}

/// The launcher program.
pub struct Launcher;

impl Launcher {
    /// The path of the launcher: beside the program of this process, in the folder above it, or
    /// in the build folder of the Semilla workspace.
    ///
    /// # Errors
    /// Returns the cause when no launcher is found.
    pub fn find() -> Result<PathBuf, String> {
        crate::toolchain::beside_this_program(NAME).ok_or_else(|| format!("cannot find {NAME}. Run `cargo build -p semilla-host`"))
    }

    /// The main function of the launcher: `semilla-sandbox [PLAN] -- PROGRAM [ARGUMENTS]`. The
    /// function applies the plan to this process and starts the program in it. It returns only
    /// with an error line and the launcher failure exit code.
    ///
    /// `semilla-sandbox --guard PROCESS [PLAN] -- PROGRAM [ARGUMENTS]` is the guard of an open
    /// program (see [`super::open`]).
    pub fn main() -> ! {
        let mut args = std::env::args_os().skip(1).peekable();
        let result = match args.next_if(|word| word == GUARD) {
            Some(_) => Guard::run(args),
            None => Launcher::start(args),
        };
        let error = result.unwrap_err();
        eprintln!("{PREFIX}{error}");
        std::process::exit(FAILED)
    }

    fn start(mut args: impl Iterator<Item = OsString>) -> Result<std::convert::Infallible, String> {
        let mut plan = Plan::default();
        while let Some(word) = args.next().filter(|word| word != "--") {
            plan.take(&word, &mut args)?;
        }
        let program = args.next().ok_or("no program after --")?;
        let null = std::fs::File::open("/dev/null").map_err(|error| format!("cannot open /dev/null ({error})"))?;
        plan.enter()?;
        if !plan.open {
            super::imp::start_signal(&null)?;
        }
        let error = std::os::unix::process::CommandExt::exec(Command::new(&program).args(args));
        Err(format!("cannot start {} ({error})", program.display()))
    }
}

#[cfg(target_os = "linux")]
impl Plan {
    /// Applies the plan to this process. The process has one thread.
    fn enter(&self) -> Result<(), String> {
        super::group::enter();
        let ruleset = self.landlock.as_ref().map(super::imp::Ruleset::make).transpose()?;
        if ruleset.is_none() && self.filter.is_none() {
            return Ok(());
        }
        super::imp::no_new_privileges()?;
        ruleset.map_or(Ok(()), |ruleset| ruleset.restrict())?;
        self.filter.map_or(Ok(()), |network| {
            super::imp::close_files()?;
            super::imp::install_filter(network, self.own_group)
        })
    }
}

#[cfg(not(target_os = "linux"))]
impl Plan {
    fn enter(&self) -> Result<(), String> {
        if self.landlock.is_some() || self.filter.is_some() {
            return Err("Semilla has a sandbox only on Linux (Landlock and seccomp)".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The launcher reads the plan that the parent writes.
    #[test]
    fn the_launcher_reads_the_plan_of_the_parent() {
        let plan = Plan {
            landlock: Some(Landlock {
                net: 3,
                port: Some(443),
                rules: vec![
                    Rule {
                        access: 7,
                        path: "/a b".into(),
                    },
                    Rule {
                        access: 1,
                        path: "--filter".into(),
                    },
                ],
            }),
            filter: Some(Network::Https),
            own_group: OwnGroup::Ignored,
            open: true,
        };
        let mut read = Plan::default();
        let mut args = plan.args().into_iter();
        while let Some(word) = args.next() {
            read.take(&word, &mut args).unwrap();
        }
        assert_eq!(read, plan);
    }
}
