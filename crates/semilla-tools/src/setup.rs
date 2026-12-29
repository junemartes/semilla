//! How a program runs on this computer.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use semilla_normal::sandbox::{Network, OpenCommand, OwnGroup, Sandbox};

use crate::wanted::Wanted;

/// A program with all that it needs on this computer.
#[derive(Clone, Debug, Default)]
pub struct Setup {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// The variables of its environment. The home folder is not one of them.
    pub environment: Vec<(&'static str, OsString)>,
    /// What it reads beside its program and its libraries.
    pub read: Vec<PathBuf>,
    /// The library files of the program.
    pub libraries: Vec<Root>,
    pub own_group: OwnGroup,
    /// A folder with the state of one start. The next start needs it empty.
    pub state: Option<PathBuf>,
}

/// A folder with the files of a library. The facts name it `shown`, so that they do not depend on
/// the place of the folder on the computer.
#[derive(Clone, Debug)]
pub struct Root {
    pub folder: PathBuf,
    /// An absolute path, as each path of a library.
    pub shown: &'static str,
    /// True for a folder where the server writes a file when an answer leads to it.
    pub grows: bool,
}

impl Setup {
    /// The folders of the programs that a program can start.
    pub const PATH: &str = "/usr/bin:/bin";

    /// The files of the computer that give the addresses of names, the certificates of servers, and
    /// the settings of the encryption.
    pub const NETWORK: [&str; 6] = [
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/etc/ssl",
        "/etc/pki",
        "/etc/ca-certificates",
    ];

    /// The command in a sandbox. It reads what the setup and `trees` name, it writes only `folders`,
    /// and the first one of them is its home folder. It gets no variable of this process.
    ///
    /// # Errors
    /// Returns the cause when the sandbox cannot start.
    pub fn command(&self, trees: Option<&Path>, folders: &[&Path], network: Network) -> Result<OpenCommand> {
        let libraries = self.libraries.iter().map(|root| &root.folder);
        let read = std::iter::once(&self.program).chain(&self.read).chain(libraries).cloned();
        let sandbox = Sandbox {
            folders: folders.iter().map(|folder| folder.to_path_buf()).collect(),
            read: read.chain(trees.map(Path::to_path_buf)).collect(),
            network,
            own_group: self.own_group,
            ..Sandbox::default()
        };
        let command = sandbox.open(&self.program);
        let mut command = command.map_err(|cause| anyhow!("cannot start the sandbox for {}: {cause}", self.program.display()))?;
        let home = folders.first().copied().unwrap_or(Path::new("/"));
        command.env_clear().env("PATH", Setup::PATH).env("HOME", home).env("TMPDIR", home);
        command
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .args(&self.arguments);
        Ok(command)
    }

    /// The first line that a program gives to the argument `argument`, which asks for its version.
    ///
    /// # Errors
    /// Returns the cause when the program does not start or gives no version.
    pub fn version(program: &Path, argument: &str) -> Result<String> {
        let setup = Setup {
            program: program.to_path_buf(),
            arguments: vec![argument.into()],
            ..Setup::default()
        };
        setup.version_text()
    }

    /// The first line that the program of this setup gives.
    ///
    /// # Errors
    /// Returns the cause when the program does not start or gives no line.
    pub fn version_text(&self) -> Result<String> {
        Wanted::version(&self.program, self.command(None, &[], Network::None)?)
    }
}
