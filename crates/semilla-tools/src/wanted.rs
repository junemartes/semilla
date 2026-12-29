//! The search for a program on this computer.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use semilla_normal::sandbox::OpenCommand;

/// The time limit for the version text.
const VERSION_LIMIT: Duration = Duration::from_secs(30);

/// A program that Semilla needs.
pub struct Wanted {
    pub name: &'static str,
    /// The setting that names the program.
    pub setting: &'static str,
    /// How to install the program.
    pub install: &'static str,
}

impl Wanted {
    /// The program that the setting names, and the folders of the search path.
    #[must_use]
    pub fn places(&self) -> (Option<OsString>, OsString) {
        let named = std::env::var_os(self.setting).filter(|path| !path.is_empty());
        (named, std::env::var_os("PATH").unwrap_or_default())
    }

    /// Finds the program: the one that the setting names, or the first one of the search path that
    /// `at` accepts.
    ///
    /// # Errors
    /// Returns how to install the program when no place has it.
    pub fn search<P>(&self, named: Option<&OsStr>, folders: &OsStr, at: impl Fn(PathBuf) -> Result<P>) -> Result<P> {
        let Wanted { name, setting, install } = self;
        if let Some(path) = named {
            let program = std::path::absolute(path).map_err(anyhow::Error::from).and_then(at);
            return program.with_context(|| format!("{setting} names the program {}", path.display()));
        }
        std::env::split_paths(folders)
            .map(|folder| folder.join(name))
            .filter(|path| path.is_file())
            .find_map(|path| at(path).ok())
            .with_context(|| format!("cannot find {name}. {install}, or set {setting}"))
    }

    /// The first line that the program at `path` gives to `command`, which asks for its version.
    ///
    /// # Errors
    /// Returns the cause when the program does not start or gives no version.
    pub fn version(path: &Path, mut command: OpenCommand) -> Result<String> {
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.start().with_context(|| format!("cannot start {}", path.display()))?;
        let output = child.output();
        let Some(status) = child.wait(VERSION_LIMIT)? else {
            bail!("{} gives no version in {} seconds", path.display(), VERSION_LIMIT.as_secs());
        };
        let version = output.map(std::io::read_to_string).transpose()?.unwrap_or_default();
        let version = version.trim().lines().next().unwrap_or_default().to_string();
        if !status.success() || version.is_empty() {
            bail!("{} gives no version ({status})", path.display());
        }
        Ok(version)
    }
}
