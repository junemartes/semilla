//! The program rust-analyzer: where it is, and how it starts.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use semilla_host::sandbox::{self, Network, OpenCommand, Sandbox};
use semilla_host::toolchain::{build_environment, cargo_home, read_list, toolchain, toolchain_root};
use semilla_tools::setup::Setup;
use semilla_tools::wanted::Wanted;
use serde_json::{Value, json};

use super::server::Start;
use super::text::cores;
use super::trees::{MANIFEST, Tree};

/// The name of the program.
const NAME: &str = "rust-analyzer";

/// The setting that names the program.
const SETTING: &str = "SEMILLA_RUST_ANALYZER";

/// The count of the syntax trees that rust-analyzer keeps. The questions go from file to file, so
/// a small count makes rust-analyzer parse each file many times.
const KEPT_TREES: u32 = 4096;

/// The profile of the build scripts and the macros. The build only makes them run, and a build
/// with no optimization ends first.
const PROFILE: &str = r#"[profile.dev]
opt-level = 0
debug = false
incremental = false
[profile.dev.package."*"]
opt-level = 0
debug = false
[profile.dev.build-override]
opt-level = 0
debug = false
"#;

/// rust-analyzer and the tool chain that it uses.
#[derive(Clone, Debug)]
pub struct Program {
    pub(super) path: PathBuf,
    /// The folder of the tool chain of the check build. It gives `cargo`, `rustc`, the library
    /// source, and the server of the procedural macros.
    pub(super) toolchain: PathBuf,
    /// The version text of the program.
    pub(super) version: String,
}

impl Program {
    /// Finds the program, in this order: the program that `SEMILLA_RUST_ANALYZER` names, the
    /// component of the tool chain of the check build, and the first program of the search path
    /// that gives its version.
    pub(super) fn installed() -> Result<Program> {
        let named = std::env::var_os(SETTING).filter(|path| !path.is_empty());
        let folders = std::env::var_os("PATH").unwrap_or_default();
        Program::search(named.as_deref(), &toolchain_root()?, &folders)
    }

    /// Finds the program with these inputs. A proxy of rustup is in the search path also when no
    /// tool chain has the component. It then gives no version, so it is not the program.
    pub(super) fn search(named: Option<&OsStr>, toolchain: &Path, folders: &OsStr) -> Result<Program> {
        if let Some(path) = named {
            let program = std::path::absolute(path).map_err(anyhow::Error::from);
            let program = program.and_then(|path| Program::at(&path, toolchain));
            return program.with_context(|| format!("{SETTING} names the program {}", path.display()));
        }
        let component = toolchain.join("bin").join(NAME);
        if component.is_file() {
            return Program::at(&component, toolchain);
        }
        std::env::split_paths(folders)
            .map(|folder| folder.join(NAME))
            .filter(|path| path.is_file())
            .find_map(|path| Program::at(&path, toolchain).ok())
            .with_context(Program::missing)
    }

    fn missing() -> String {
        format!(
            "cannot find {NAME}. Run `rustup component add {NAME} --toolchain {}`, or set {SETTING}",
            toolchain()
        )
    }

    /// The program at `path`, with the version that it gives.
    fn at(path: &Path, toolchain: &Path) -> Result<Program> {
        let sandbox = Sandbox {
            read: vec![path.to_path_buf(), toolchain.to_path_buf()],
            ..Sandbox::default()
        };
        let mut command = sandbox.open(path).map_err(|cause| anyhow!("cannot start the sandbox: {cause}"))?;
        build_environment(&mut command, toolchain, None);
        command.arg("--version");
        Ok(Program {
            path: path.to_path_buf(),
            toolchain: toolchain.to_path_buf(),
            version: Wanted::version(path, command)?,
        })
    }
}

/// The folder of one run, with a copy of each tree. The end of the value removes the copies. The
/// target folder and the downloads stay: the next run finds the built macros and the packages.
#[derive(Debug)]
pub(super) struct Workplace {
    /// The folder with the copies of the trees and with nothing else of the project.
    pub(super) trees: PathBuf,
    /// The copy of the old tree, and the copy of the new tree.
    pub(super) old: PathBuf,
    pub(super) new: PathBuf,
    /// The folder of the build scripts and the macros.
    target: PathBuf,
    /// The folder of the files that an installer gets.
    pub(super) downloads: PathBuf,
    /// The home folder and the temporary folder of the programs.
    pub(super) temporary: PathBuf,
    /// The library files whose text a server gives. No program writes here.
    pub(super) library: PathBuf,
    /// The folder of the indexes.
    pub(super) output: PathBuf,
    /// The folder of the settings and of the error texts. The sandbox lets no program write here,
    /// so no program can put a link in the place of a file that the collector writes.
    settings: PathBuf,
}

impl Workplace {
    /// The time limit of one installation.
    const LIMIT: Duration = Duration::from_mins(5);

    /// Makes the folders in `work`. No copy of a former run stays.
    pub(super) fn create(work: &Path) -> Result<Workplace> {
        let context = || format!("cannot make the work folder {}", work.display());
        std::fs::create_dir_all(work).with_context(context)?;
        let work = std::fs::canonicalize(work).with_context(context)?;
        let trees = work.join("trees");
        let place = Workplace {
            old: trees.join("old"),
            new: trees.join("new"),
            trees,
            target: work.join("target"),
            downloads: work.join("downloads"),
            temporary: work.join("tmp"),
            library: work.join("library"),
            output: work.join("out"),
            settings: work.join("settings"),
        };
        place.clear();
        [
            &place.trees,
            &place.target,
            &place.downloads,
            &place.temporary,
            &place.library,
            &place.output,
            &place.settings,
        ]
        .into_iter()
        .try_for_each(std::fs::create_dir_all)
        .with_context(context)?;
        std::fs::write(place.profile(), PROFILE).with_context(context)?;
        Ok(place)
    }

    /// The file with the text [`PROFILE`].
    fn profile(&self) -> PathBuf {
        self.settings.join("cargo.toml")
    }

    /// Copies a tree to the folder `to`. Cargo must find a lock file: it makes a full one from
    /// an empty one, in the temporary folder.
    pub(super) fn copy(tree: &Tree, to: &Path, code: bool) -> Result<()> {
        const LOCK: &str = "Cargo.lock";
        tree.copy(to, code)?;
        if tree.has(MANIFEST) && !tree.has(LOCK) {
            std::fs::write(to.join(LOCK), "").with_context(|| format!("cannot write the lock file in {}", to.display()))?;
        }
        Ok(())
    }

    /// The file for the errors of one process, by its name.
    pub(super) fn log(&self, name: impl AsRef<Path>) -> Log {
        Log(self.settings.join(name).with_extension("log"))
    }

    /// Runs the installer `name` in `folder`. A failed run is an error.
    pub(super) fn install(&self, setup: &Setup, folder: &Path, name: &str) -> Result<()> {
        let (status, text) = self.attempt(setup, folder, name)?;
        if !status.success() {
            bail!("{name} failed ({status}):\n{text}");
        }
        Ok(())
    }

    /// Runs the installer `name` in `folder` until its end, and gives the end of its output. It writes only
    /// `folder`, its home folder, and the folder of the downloads, and it connects only to the port of HTTPS.
    pub(super) fn attempt(&self, setup: &Setup, folder: &Path, name: &str) -> Result<(ExitStatus, String)> {
        let mut setup = setup.clone();
        setup.read.extend(Setup::NETWORK.map(PathBuf::from));
        let mut command = setup.command(None, &[&self.temporary, folder, &self.downloads], Network::Https)?;
        let log = self.log("installer");
        let output = log.create()?;
        command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        match command.start()?.wait(Workplace::LIMIT)? {
            None => bail!("{name} did not end in {} seconds", Workplace::LIMIT.as_secs()),
            Some(status) => Ok((status, log.end())),
        }
    }

    fn clear(&self) {
        for folder in [&self.trees, &self.temporary, &self.library, &self.output] {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

impl Drop for Workplace {
    fn drop(&mut self) {
        self.clear();
    }
}

/// How rust-analyzer runs on one pair of trees.
#[derive(Debug)]
pub(super) struct Launch<'a> {
    pub(super) program: &'a Program,
    pub(super) place: Workplace,
    /// Why no code of the project runs, or `None` when the sandbox is full and the caller lets
    /// the code run.
    pub(super) no_code: Option<String>,
}

impl Launch<'_> {
    /// Why rust-analyzer must run no code of the project.
    pub(super) fn no_code(project_code: bool) -> Option<String> {
        if project_code {
            sandbox::missing().map(|missing| missing.state())
        } else {
            Some("this command runs no code of the project".to_string())
        }
    }

    /// The text for the reviewer about the facts that are missing. `problem` is the problem of
    /// the load of the project.
    pub(super) fn limit(&self, problem: Option<String>) -> Option<String> {
        let code = self.no_code.as_ref().map(|cause| {
            format!("rust-analyzer ran no build script and no procedural macro: {cause}. Names and types from generated code can be missing.")
        });
        let load = problem.map(|problem| {
            let first = problem.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
            format!("rust-analyzer did not load the full project: {}", first.trim())
        });
        let texts: Vec<String> = code.into_iter().chain(load).collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    /// The command of rust-analyzer in the sandbox. It reads the copies of the trees, the tool
    /// chain, and the sources of the libraries. It writes only the target folder, the temporary
    /// folder, and the output folder.
    pub(super) fn command(&self) -> Result<OpenCommand> {
        let place = &self.place;
        let mut read = read_list(&place.new, &self.program.toolchain);
        read.extend([&self.program.path, &place.old, &place.settings].map(PathBuf::clone));
        let sandbox = Sandbox {
            folders: vec![place.target.clone(), place.temporary.clone(), place.output.clone()],
            read,
            ..Sandbox::default()
        };
        let mut command = sandbox
            .open(&self.program.path)
            .map_err(|cause| anyhow!("cannot start the sandbox for {NAME}: {cause}"))?;
        self.environment(&mut command);
        command.current_dir(&place.new);
        Ok(command)
    }

    /// The environment of a check build, with the programs of the tool chain by their full paths.
    ///
    /// rust-analyzer starts the `cargo` of its cargo home first, and that is a proxy of rustup. So
    /// its own cargo home is an empty folder, and [`Launch::settings`] gives the cargo home of the
    /// user to cargo. An empty wrapper is no wrapper: no program that a configuration names runs
    /// in place of the compiler.
    fn environment(&self, command: &mut Command) {
        let toolchain = &self.program.toolchain;
        build_environment(command, toolchain, Some(&self.place.temporary));
        command
            .env("CARGO_HOME", &self.place.temporary)
            .env("CARGO", toolchain.join("bin/cargo"))
            .env("RUSTC", toolchain.join("bin/rustc"))
            .env("RUSTUP_TOOLCHAIN", toolchain)
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .env("CARGO_NET_OFFLINE", "true")
            // rust-analyzer adds a backtrace after the cause of an error, and the end of the log
            // must have the cause.
            .env("RUST_BACKTRACE", "0");
    }

    /// The settings of rust-analyzer.
    ///
    /// The index program always runs the command of the build scripts, and it has no setting that
    /// stops it. So with no code of the project, that command is a command of the compiler that
    /// builds nothing. With no build, rust-analyzer finds no macro library to load.
    fn settings(&self) -> Value {
        let code = self.no_code.is_none();
        let toolchain = &self.program.toolchain;
        let nothing = json!([toolchain.join("bin/rustc"), "--version"]);
        json!({
            "cargo": {
                "sysroot": toolchain,
                "targetDir": self.place.target,
                "configPath": self.place.profile(),
                "extraEnv": cargo_home().map(|home| json!({ "CARGO_HOME": home })),
                "buildScripts": { "enable": code, "overrideCommand": (!code).then_some(nothing) },
            },
            "procMacro": { "enable": code },
            "checkOnSave": false,
            "cachePriming": { "enable": false },
            "files": { "watcher": "server" },
            "numThreads": cores(),
            "lru": { "capacity": KEPT_TREES },
            "hover": { "memoryLayout": { "enable": false }, "dropGlue": { "enable": false } },
        })
    }

    /// The start of the server of the two trees.
    pub(super) fn server(&self) -> Result<Start> {
        Ok(Start {
            command: self.command()?,
            log: self.place.log("server"),
            settings: self.settings(),
        })
    }

    /// Writes the settings to a file for one index program, by the name of its tree.
    pub(super) fn settings_file(&self, tree: &OsStr) -> Result<PathBuf> {
        let file = self.place.settings.join(tree).with_extension("json");
        std::fs::write(&file, self.settings().to_string()).with_context(|| format!("cannot write {}", file.display()))?;
        Ok(file)
    }
}

/// The error texts of a process.
#[derive(Clone, Debug)]
pub(super) struct Log(PathBuf);

impl Log {
    /// The count of the last lines that an error shows.
    const SHOWN: usize = 8;

    pub(super) fn create(&self) -> Result<std::fs::File> {
        std::fs::File::create(&self.0).with_context(|| format!("cannot write {}", self.0.display()))
    }

    /// The last lines, for an error.
    pub(super) fn end(&self) -> String {
        let text = std::fs::read(&self.0).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let mut lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).rev().take(Log::SHOWN).collect();
        lines.reverse();
        lines.join("\n")
    }
}
