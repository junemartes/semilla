//! The packages of JavaScript and TypeScript, with the program `npm`.
//!
//! Each `package.json` of a project names packages, and a lock file has the version of each of them.
//! Each package manager has its own form of the lock file. npm gets the other package managers as
//! packages, so only npm must be on the computer.
//!
//! The change set can choose the text of all these files, and an installation can run code: the
//! scripts of the project and of its packages, a hook of the package manager, or a different version
//! of the package manager. So Semilla writes the files for the installation itself (see
//! [`manifest`]), and no script runs. The programs run in the sandbox of a check build. They write
//! only the folder of the tree, their home folder, and the folder of the downloads, and they connect
//! only to the port of HTTPS.

mod declarations;
mod manager;
mod manifest;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use semilla_normal::sandbox::{Network, OpenCommand, Sandbox};

use self::declarations::Declarations;
use self::manager::{Installation, Manager};
use self::manifest::Manifest;
use super::described::Checkout;
use super::packages::{Installer, Packages};
use super::program::Workplace;
use super::wanted::Wanted;

/// The folder of the packages of a folder.
const PACKAGES: &str = "node_modules";

/// The time limit of one installation.
const LIMIT: Duration = Duration::from_mins(5);

/// The files of the computer that give the addresses of names, the certificates of servers, and the
/// settings of the encryption. With no access to the settings, the script engine does not start.
const NETWORK_FILES: [&str; 6] = [
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/nsswitch.conf",
    "/etc/ssl",
    "/etc/pki",
    "/etc/ca-certificates",
];

/// The first program of each script engine. Version 1 of yarn asks for the memory of its process. The
/// answer is in `/proc`, which has the command line of each program of the user, so the sandbox does
/// not let the engine read it.
const NO_MEMORY_COUNT: &str = "--import=data:text/javascript,process.memoryUsage=()=>({heapTotal:0})";

const NPM: Wanted = Wanted {
    name: "npm",
    setting: "SEMILLA_NPM",
    install: "Install Node.js",
};

/// npm, and the script engine that runs it.
#[derive(Clone, Debug)]
pub(super) struct Npm {
    node: PathBuf,
    /// The first script of npm.
    script: PathBuf,
    version: String,
}

impl Npm {
    /// The first script of npm, from the folder of its engine.
    const SCRIPT: &str = "../lib/node_modules/npm/bin/npm-cli.js";

    /// The program that `path` starts. npm is a script, and its engine is in the same folder. The
    /// path can lead to a script of a version manager, which starts npm in its own way.
    fn at(path: &Path) -> Result<Npm> {
        let real = |path: &Path| std::fs::canonicalize(path).with_context(|| format!("cannot find {}", path.display()));
        let own = path.with_file_name(Npm::SCRIPT);
        let mut npm = Npm {
            node: real(&path.with_file_name("node"))?,
            script: real(if own.is_file() { &own } else { path })?,
            version: String::new(),
        };
        npm.version = Wanted::version(path, npm.command(Sandbox::default())?)?;
        Ok(npm)
    }

    pub(super) fn search(named: Option<&OsStr>, folders: &OsStr) -> Result<Npm> {
        NPM.search(named, folders, |path| Npm::at(&path))
    }

    /// The command of npm in a sandbox, with no variable of this process.
    fn command(&self, mut sandbox: Sandbox) -> Result<OpenCommand> {
        let own = self.script.ancestors().find(|folder| folder.file_name() == Some(OsStr::new("npm")));
        sandbox.read.extend([own.unwrap_or(&self.script), &self.node].map(Path::to_path_buf));
        sandbox.read.extend(NETWORK_FILES.map(PathBuf::from));
        let command = sandbox.open(&self.node);
        let mut command = command.map_err(|cause| anyhow!("cannot start the sandbox for {}: {cause}", NPM.name))?;
        let engine = self.node.parent().unwrap_or(&self.node);
        let folders = std::env::join_paths([engine, Path::new("/usr/bin"), Path::new("/bin")])?;
        // npm does not start with no home folder. An installation has its own one.
        command.env_clear().env("PATH", folders).env("HOME", "/").arg(&self.script);
        Ok(command)
    }

    /// The command of an installation in `folder`. The downloads stay for the next run.
    fn installer(&self, place: &Workplace, folder: &Path) -> Result<OpenCommand> {
        let (home, downloads) = (&place.temporary, &place.downloads);
        let mut command = self.command(Sandbox {
            folders: [folder, home, downloads].map(Path::to_path_buf).into(),
            network: Network::Https,
            ..Sandbox::default()
        })?;
        command
            .current_dir(folder)
            .env("HOME", home)
            .env("TMPDIR", home)
            .env("NODE_OPTIONS", NO_MEMORY_COUNT)
            .env("npm_config_cache", downloads.join("npm"))
            .env("npm_config_globalconfig", "/dev/null")
            .env("npm_config_update_notifier", "false")
            .env("npm_config_prefer_offline", "true")
            .env("npm_config_fetch_retries", "1")
            .env("npm_config_fetch_retry_mintimeout", "1000")
            .env("XDG_CACHE_HOME", downloads)
            .env("XDG_DATA_HOME", downloads)
            .env("YARN_GLOBAL_FOLDER", downloads.join("berry"))
            .env("YARN_NODE_LINKER", "node-modules")
            .env("YARN_ENABLE_SCRIPTS", "false")
            .env("YARN_ENABLE_TELEMETRY", "false")
            .env("YARN_ENABLE_IMMUTABLE_INSTALLS", "false");
        Ok(command)
    }

    fn run(&self, place: &Workplace, folder: &Path, manager: &Manager) -> Result<()> {
        let mut command = self.installer(place, folder)?;
        let log = place.log("installer");
        let output = log.create()?;
        command
            .args(manager.arguments())
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        match command.start()?.wait(LIMIT)? {
            None => bail!("{} did not end in {} seconds", manager.name, LIMIT.as_secs()),
            Some(status) if status.success() => Ok(()),
            Some(status) => bail!("{} failed ({status}):\n{}", manager.name, log.end()),
        }
    }

    /// Gets the declarations of the packages that have none.
    fn declare(&self, place: &Workplace, trees: &[(&Path, &Checkout)]) -> Result<()> {
        let Some(manifest) = Declarations::of(trees).manifest() else {
            return Ok(());
        };
        Checkout::write_file(&place.trees.join(Manifest::NAME), &manifest.to_string())?;
        self.run(place, &place.trees, &Manager::DECLARATIONS)
    }
}

impl Installer for Npm {
    const USES_NETWORK: bool = true;

    fn find() -> Result<Npm> {
        let (named, folders) = NPM.places();
        Npm::search(named.as_deref(), &folders)
    }

    fn version(&self) -> String {
        format!("{} {}", NPM.name, self.version)
    }

    fn is_manifest(name: &str) -> bool {
        name == Manifest::NAME || Manager::reads(name)
    }

    fn install(&self, place: &Workplace, trees: &[(&Path, &Checkout)], progress: &impl Fn(&str)) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let mut run = |part: String, result: Result<()>| {
            if let Err(error) = result {
                progress(&format!("no {part}: {error:#}"));
                problems.push(format!("{} did not get the {part}.", NPM.name));
            }
        };
        // The second list of a tree depends on the packages of the first one, and it comes after them.
        let lists = trees
            .iter()
            .flat_map(|tree| [Installation::main, Installation::others].map(|list| (tree, list)));
        let all = lists.flat_map(|((folder, tree), list)| list(folder, tree).into_iter().map(move |install| (folder, install)));
        for (folder, install) in all {
            let part = install.part();
            progress(&format!("{} gets the {part}", install.manager.name));
            let folder = folder.join(install.folder);
            run(part, install.write(&folder).and_then(|()| self.run(place, &folder, install.manager)));
        }
        run("types of the packages with no types".into(), self.declare(place, trees));
        Ok(problems)
    }

    fn packages(folder: &Path, tree: &Checkout) -> Packages {
        let mut found = Packages::default();
        let folders = Manifest::all(tree).map(|(own, _)| folder.join(own));
        let above = folder.parent().map(Path::to_path_buf);
        folders.chain(above).for_each(|folder| Npm::add(&folder.join(PACKAGES), &mut found));
        found
    }
}

impl Npm {
    /// Adds the packages in a folder of packages. A link leads to a package of the tree, or to a
    /// package that has its own folder in the store of the package manager: `.pnpm/a@1/node_modules/a`.
    fn add(folder: &Path, found: &mut Packages) {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        folders.for_each(|entry| {
            let (path, name) = (entry.path(), entry.file_name());
            match name.as_encoded_bytes().first() {
                Some(b'@') => Npm::add(&path, found),
                Some(b'.') => {
                    let store = std::fs::read_dir(path).into_iter().flatten().flatten();
                    store.for_each(|entry| Npm::add(&entry.path().join(PACKAGES), found));
                }
                _ => {
                    Npm::add(&path.join(PACKAGES), found);
                    if let Some((name, version)) = Manifest::read(&path).as_ref().and_then(Manifest::identity) {
                        found.add(path, name, version);
                    }
                }
            }
        });
    }
}
