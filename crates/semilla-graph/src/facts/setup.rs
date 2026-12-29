//! How a server runs on this computer.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use semilla_normal::sandbox::{Network, OpenCommand, OwnGroup, Sandbox};

use super::program::Workplace;
use super::sources::Root;
use super::wanted::Wanted;

/// A program with all that it needs on this computer.
#[derive(Clone, Debug, Default)]
pub(super) struct Setup {
    pub(super) program: PathBuf,
    pub(super) arguments: Vec<OsString>,
    /// The variables of its environment. The home folder is not one of them.
    pub(super) environment: Vec<(&'static str, OsString)>,
    /// What it reads beside its program and its libraries.
    pub(super) read: Vec<PathBuf>,
    /// The library files of the program.
    pub(super) libraries: Vec<Root>,
    pub(super) own_group: OwnGroup,
    /// A folder with the state of one start. The next start needs it empty.
    pub(super) state: Option<PathBuf>,
}

impl Setup {
    /// The folders of the programs that a program can start.
    pub(super) const PATH: &str = "/usr/bin:/bin";

    /// The files of the computer that give the addresses of names, the certificates of servers, and
    /// the settings of the encryption.
    pub(super) const NETWORK: [&str; 6] = [
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/etc/ssl",
        "/etc/pki",
        "/etc/ca-certificates",
    ];

    /// The time limit of one installation.
    const LIMIT: Duration = Duration::from_mins(5);

    /// The command in a sandbox. It reads what the setup and `trees` name, it writes only `folders`,
    /// and the first one of them is its home folder. It gets no variable of this process.
    pub(super) fn command(&self, trees: Option<&Path>, folders: &[&Path], network: Network) -> Result<OpenCommand> {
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
    pub(super) fn version(program: &Path, argument: &str) -> Result<String> {
        let setup = Setup {
            program: program.to_path_buf(),
            arguments: vec![argument.into()],
            ..Setup::default()
        };
        setup.version_text()
    }

    /// The first line that the program of this setup gives.
    pub(super) fn version_text(&self) -> Result<String> {
        Wanted::version(&self.program, self.command(None, &[], Network::None)?)
    }

    /// Runs the installer `name` in `folder` until its end. It writes only `folder`, its home folder,
    /// and the folder of the downloads, and it connects only to the port of HTTPS.
    pub(super) fn install(&self, place: &Workplace, folder: &Path, name: &str) -> Result<()> {
        let mut setup = self.clone();
        setup.read.extend(Setup::NETWORK.map(PathBuf::from));
        let mut command = setup.command(None, &[&place.temporary, folder, &place.downloads], Network::Https)?;
        let log = place.log("installer");
        let output = log.create()?;
        command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        match command.start()?.wait(Setup::LIMIT)? {
            None => bail!("{name} did not end in {} seconds", Setup::LIMIT.as_secs()),
            Some(status) if status.success() => Ok(()),
            Some(status) => bail!("{name} failed ({status}):\n{}", log.end()),
        }
    }
}
