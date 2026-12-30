//! The cargo commands that need no driver: the toolchain of a tree, the key of the build settings,
//! the configurations of a build, `cargo metadata`, and the build check of a step (a plain
//! `cargo check` of a tree). The program runs them for a step of Rust code with or without the
//! compiled level. The module also finds the driver binary: its path is a part of the key of the
//! build settings.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::toolchain::{beside_this_program, build_environment, cargo_home, outer_configs, read_list, rustup_home, toolchain, toolchain_root};

/// What the toolchain file of a tree names (`rust-toolchain.toml` or `rust-toolchain`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeToolchain {
    /// The key `channel`, or the one line of a file in the old form.
    Channel(String),
    /// The key `path`: the folder of a toolchain.
    Path(PathBuf),
}

/// The toolchain of the build check of a tree (design 53.2): the toolchain that cargo uses for
/// the author in this tree. It is not the toolchain of the driver ([`toolchain_root`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckToolchain {
    /// The folder of the toolchain. Semilla starts `bin/cargo` of this folder by its full path.
    pub root: PathBuf,
    /// The name and its source, for a message: "`stable` (the default of rustup)".
    pub name: String,
}

/// True if a folder has the programs of a toolchain.
fn is_toolchain(path: &Path) -> bool {
    path.join("bin/cargo").is_file() && path.join("bin/rustc").is_file()
}

/// Finds the toolchain of the build check (design 53.2), in this order:
///
/// 1. the toolchain file of the tree (`tree`: what the file names, and the name of the file);
/// 2. the variable `RUSTUP_TOOLCHAIN`;
/// 3. the default toolchain of rustup (`default_toolchain` in `settings.toml` of the rustup home);
/// 4. the `cargo` of `PATH`, if it is not a program of rustup.
///
/// Semilla starts no program of rustup, so it never downloads a toolchain. A toolchain that is
/// not on the machine is an error with the command that installs it.
///
/// # Errors
/// Returns an error when the toolchain is not on the machine. The error gives the command that installs it.
pub fn check_toolchain(tree: Option<(&TreeToolchain, &str)>) -> Result<CheckToolchain> {
    let variable = std::env::var("RUSTUP_TOOLCHAIN").ok().filter(|name| !name.is_empty());
    let home = rustup_home();
    let default = || {
        let text = std::fs::read_to_string(home.as_ref()?.join("settings.toml")).ok()?;
        let value = text.lines().find_map(|line| {
            line.trim()
                .strip_prefix("default_toolchain")?
                .trim()
                .strip_prefix('=')
                .map(|value| value.trim().trim_matches('"').to_string())
        })?;
        (!value.is_empty()).then_some(value)
    };
    let (name, source) = match tree {
        Some((TreeToolchain::Path(path), file)) => {
            if path.is_absolute() && is_toolchain(path) {
                return Ok(CheckToolchain {
                    root: std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
                    name: format!("`{}` (the file `{file}` of the tree)", path.display()),
                });
            }
            bail!(
                "the file `{file}` of the tree names the toolchain folder `{}`. The build check can use only an absolute path of a folder with `bin/cargo` and `bin/rustc`",
                path.display()
            );
        }
        Some((TreeToolchain::Channel(name), file)) => (name.clone(), format!("the file `{file}` of the tree")),
        None => match (variable, default()) {
            (Some(name), _) => (name, "the variable RUSTUP_TOOLCHAIN".to_string()),
            (None, Some(name)) => (name, "the default of rustup".to_string()),
            (None, None) => return path_toolchain(),
        },
    };
    // `RUSTUP_TOOLCHAIN` can be the path of a toolchain folder.
    if Path::new(&name).is_absolute() && is_toolchain(Path::new(&name)) {
        return Ok(CheckToolchain {
            root: std::fs::canonicalize(&name).unwrap_or_else(|_| PathBuf::from(&name)),
            name: format!("`{name}` ({source})"),
        });
    }
    let Some(home) = home else {
        bail!("cannot find the rustup home for the toolchain `{name}` ({source}): set RUSTUP_HOME or HOME to an absolute path")
    };
    let folder = home.join("toolchains");
    // The folder has the full name, or the name and the host of this machine
    // (`stable-x86_64-unknown-linux-gnu`). The name `nightly` must not find `nightly-2026-01-01-…`.
    let mut found: Vec<PathBuf> = vec![folder.join(&name)].into_iter().filter(|path| is_toolchain(path)).collect();
    if found.is_empty() {
        let start = format!("{name}-{}-", std::env::consts::ARCH);
        found = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.file_name().is_some_and(|file| file.to_string_lossy().starts_with(&start)) && is_toolchain(path))
            .collect();
        found.sort();
    }
    match found.as_slice() {
        [one] => Ok(CheckToolchain {
            root: std::fs::canonicalize(one).unwrap_or_else(|_| one.clone()),
            name: format!("`{name}` ({source})"),
        }),
        [] => bail!(
            "the toolchain `{name}` ({source}) is not on this machine: {} has no folder for it. The build check does not download a toolchain. Run `rustup toolchain install {name}`",
            folder.display()
        ),
        _ => bail!(
            "{} has more than one toolchain `{name}` ({source}): give the full name with the host",
            folder.display()
        ),
    }
}

/// The toolchain of the `cargo` program of `PATH`, for a machine with no rustup default. A
/// program of rustup is not a toolchain: it can download one.
fn path_toolchain() -> Result<CheckToolchain> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(cargo) = std::env::split_paths(&path)
        .map(|folder| folder.join("cargo"))
        .find(|file| file.is_file())
    else {
        bail!("cannot find a toolchain: rustup has no default toolchain, and `PATH` has no `cargo`. Run `rustup default stable`");
    };
    let real = std::fs::canonicalize(&cargo).unwrap_or_else(|_| cargo.clone());
    let proxy = real.file_name().is_some_and(|name| name == "rustup") || cargo.with_file_name("rustup").is_file();
    let root = real.parent().and_then(Path::parent).filter(|root| !proxy && is_toolchain(root));
    match root {
        Some(root) => Ok(CheckToolchain {
            root: root.to_path_buf(),
            name: format!("`{}` (the `cargo` of `PATH`)", cargo.display()),
        }),
        None if proxy => bail!(
            "cannot find a toolchain: `{}` is a program of rustup, and rustup has no default toolchain. Run `rustup default stable`",
            cargo.display()
        ),
        None => bail!("cannot find a toolchain: `{}` has no `rustc` in its folder", cargo.display()),
    }
}

/// Finds the driver binary: `SEMILLA_MIR_DRIVER`, else next to the current executable (or one
/// folder up, for test binaries in `target/debug/deps`), else `target/debug` of the semilla
/// workspace.
///
/// # Errors
/// Returns an error when no driver binary is at one of these places.
pub fn find_driver() -> Result<PathBuf> {
    const NAME: &str = "semilla-mir-driver";
    if let Some(path) = std::env::var_os("SEMILLA_MIR_DRIVER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        bail!("SEMILLA_MIR_DRIVER is {}, but that file does not exist", path.display());
    }
    beside_this_program(NAME).context("cannot find semilla-mir-driver. Run `cargo build -p semilla-mir`, or set SEMILLA_MIR_DRIVER")
}

/// The key of a stored result of the build check (design 53.2): [`settings_key`] with no driver,
/// and the identity of the toolchain of the check (its folder, and the size and the time of its
/// compiler binary). So a different toolchain runs the check again.
#[must_use]
pub fn check_settings_key(build_base: &Path, toolchain: &CheckToolchain) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    settings_key(build_base, None).hash(&mut hasher);
    let rustc = toolchain.root.join("bin/rustc");
    std::fs::canonicalize(&rustc).unwrap_or_else(|_| rustc.clone()).hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(&rustc) {
        meta.len().hash(&mut hasher);
        meta.modified().ok().hash(&mut hasher);
    }
    format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff)
}

/// [R88.6-1] The count of the cargo commands that this process started (a timing line reads
/// it).
pub static CARGO_RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The key of the build settings that are not in the tree: the cargo configuration files of the
/// parent folders of the build folder and of the cargo home, the path of the cargo home, the
/// toolchain (its name, its folder, and its compiler binary), the MIR driver binary (its path,
/// its size, and its time), and the state of the sandbox. A cached record is valid only for the
/// same key. So a record that a different driver or a different toolchain wrote is never read
/// (batch 5h), and a record of a build with a missing limit of the sandbox is never read by a
/// command with the full sandbox (batch 5v, part D).
#[must_use]
pub fn settings_key(build_base: &Path, driver: Option<&Path>) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for file in outer_configs(build_base) {
        if let Ok(text) = std::fs::read(&file) {
            file.hash(&mut hasher);
            text.hash(&mut hasher);
        }
    }
    toolchain().hash(&mut hasher);
    let file_state = |file: &Path, hasher: &mut std::collections::hash_map::DefaultHasher| {
        std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()).hash(hasher);
        if let Ok(meta) = std::fs::metadata(file) {
            meta.len().hash(hasher);
            meta.modified().ok().hash(hasher);
        }
    };
    if let Some(driver) = driver {
        file_state(driver, &mut hasher);
    }
    // Batch 5v: the folders that the environment of the command selects, and the sandbox.
    match toolchain_root() {
        Ok(root) => file_state(&root.join("bin/rustc"), &mut hasher),
        Err(_) => "no toolchain".hash(&mut hasher),
    }
    cargo_home().hash(&mut hasher);
    crate::sandbox::missing().map(|missing| missing.key()).hash(&mut hasher);
    format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff)
}

/// The target triple of the check build: the host of the toolchain. The check build gives no
/// `--target` to cargo. The answer is empty if `rustc` does not run.
pub fn host_target() -> String {
    static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let Ok(root) = toolchain_root() else { return String::new() };
        let mut command = Command::new(root.join("bin/rustc"));
        build_environment(&mut command, &root, None);
        let output = command.arg("-vV").output();
        let text = output.map_or_default(|output| String::from_utf8_lossy(&output.stdout).to_string());
        text.lines().find_map(|line| line.strip_prefix("host: ")).unwrap_or("").trim().to_string()
    })
    .clone()
}

/// The feature selection of a build configuration (design 8.12).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Features {
    /// The default features of each package.
    Default,
    /// `--no-default-features`.
    NoDefault,
    /// `--all-features`.
    All,
    /// The default features and a list (`--features a,b`). The list is sorted.
    Listed(Vec<String>),
    /// A list with no default features (`--no-default-features --features a,b`; batch 5u,
    /// part C). The list is sorted. Semilla adds this form for a proof that needs a state with
    /// a default feature off.
    NoDefaultListed(Vec<String>),
}

/// One build configuration of a check build (batch 5s, A1): a cargo profile and a feature
/// selection, for the target of this machine.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Configuration {
    /// True for the `release` profile of the workspace. False for the `dev` profile.
    pub release: bool,
    pub features: Features,
    /// True for the smaller build (batch 5t, part C): the libraries and the binaries only
    /// (`--lib --bins`). False for the build of each target (`--all-targets`). Semilla uses
    /// the smaller build only if the build of each target fails before the step.
    pub narrow: bool,
}

impl Configuration {
    /// The `dev` profile with the default features.
    pub const DEV: Configuration = Configuration {
        release: false,
        features: Features::Default,
        narrow: false,
    };

    /// The end of the name of a smaller build.
    pub const NARROW: &'static str = " (libraries and binaries only)";

    /// A configuration with the build of each target.
    #[must_use]
    pub fn new(release: bool, features: Features) -> Configuration {
        Configuration {
            release,
            features,
            narrow: false,
        }
    }

    /// The smaller build of this configuration: the libraries and the binaries only.
    #[must_use]
    pub fn narrowed(&self) -> Configuration {
        Configuration {
            narrow: true,
            ..self.clone()
        }
    }

    /// The short fixed name: `dev`, `release`, `dev, no default features`,
    /// `release, all features`, `dev, features a,b`. The name of a smaller build ends with
    /// [`Configuration::NARROW`].
    #[must_use]
    pub fn name(&self) -> String {
        let profile = if self.release { "release" } else { "dev" };
        let name = match &self.features {
            Features::Default => profile.to_string(),
            Features::NoDefault => format!("{profile}, no default features"),
            Features::All => format!("{profile}, all features"),
            Features::Listed(list) => format!("{profile}, features {}", list.join(",")),
            Features::NoDefaultListed(list) => format!("{profile}, no default features, features {}", list.join(",")),
        };
        if self.narrow { format!("{name}{}", Configuration::NARROW) } else { name }
    }

    /// The suffix of each folder name of the configuration. It is empty for `dev`.
    #[must_use]
    pub fn suffix(&self) -> String {
        let profile = if self.release { "-release" } else { "" };
        let features = match &self.features {
            Features::Default => String::new(),
            Features::NoDefault => "-nd".to_string(),
            Features::All => "-all".to_string(),
            Features::Listed(list) | Features::NoDefaultListed(list) => {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                list.hash(&mut hasher);
                let start = if matches!(self.features, Features::Listed(_)) { "" } else { "-nd" };
                format!("{start}-f{:012x}", hasher.finish() & 0xffff_ffff_ffff)
            }
        };
        format!("{profile}{features}{}", if self.narrow { "-lb" } else { "" })
    }

    /// The cargo arguments that select the targets of the build.
    #[must_use]
    pub fn target_args(&self) -> &'static [&'static str] {
        if self.narrow { &["--lib", "--bins"] } else { &["--all-targets"] }
    }

    /// The cargo arguments that select the configuration.
    #[must_use]
    pub fn cargo_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.release {
            args.push("--release".to_string());
        }
        args.extend(self.features.cargo_args());
        args
    }
}

impl Features {
    /// The cargo arguments that select the features.
    #[must_use]
    pub fn cargo_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        match self {
            Features::Default => {}
            Features::NoDefault => args.push("--no-default-features".to_string()),
            Features::All => args.push("--all-features".to_string()),
            Features::Listed(list) => {
                args.push("--features".to_string());
                args.push(list.join(","));
            }
            Features::NoDefaultListed(list) => {
                args.push("--no-default-features".to_string());
                args.push("--features".to_string());
                args.push(list.join(","));
            }
        }
        args
    }
}

/// The `error` lines of a cargo output, each with a few lines of context, so that the real cause
/// is not lost under the warnings. Without an `error` line, the last lines.
#[must_use]
pub fn first_errors(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().collect();
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("error") {
            out.extend(lines[index..lines.len().min(index + 8)].iter().copied());
            out.push("");
            if out.len() > 48 {
                break;
            }
        }
    }
    if out.is_empty() {
        out = lines[lines.len().saturating_sub(30)..].to_vec();
    }
    out.join("\n")
}

/// The packages and the targets of a workspace, as cargo sees them: the output of
/// `cargo metadata --no-deps --offline --format-version 1`. The command reads the manifests and
/// the cargo configuration of the folder. It builds nothing and runs no code of the folder: with
/// `--no-deps`, cargo does not start the compiler, so it starts no program that a configuration
/// file names (batch 5i, A2: tested with `build.rustc` and `build.rustc-wrapper`). The command
/// runs in the sandbox with an empty write set.
///
/// # Errors
/// Returns an error when the sandbox cannot start, when cargo fails, or when its output is not JSON.
pub fn cargo_metadata(workspace: &Path) -> Result<serde_json::Value> {
    metadata_command(workspace, Graph::NoDeps, &[], &crate::sandbox::Sandbox::default())
}

/// The packages of a workspace with the dependency graph for the feature selection
/// `features`: the output of `cargo metadata --offline --format-version 1` with the feature
/// arguments of the selection. The node of each package in `resolve.nodes` has the features
/// that cargo turns on for the selection (design 115).
///
/// This command starts the compiler (`rustc -vV`), so it starts the program that
/// `build.rustc` or `build.rustc-wrapper` of a configuration file of the tree names. The caller
/// must not use it on a tree whose configuration files are not trusted (batch 5i, A1).
///
/// The command runs in the sandbox with an empty write set. Cargo must write a lock file when
/// the tree has none. Then the command runs on a copy of the tree in `scratch` (hard links), and
/// its write set is the lock file of the copy. The paths of the result are then paths of the copy:
/// use them relative to `workspace_root`.
///
/// A tree with a lock file: the command has `--locked`, so cargo does not write the lock file.
/// A lock file that does not agree with the manifests gives the error [`StaleLock`].
///
/// # Errors
/// Returns [`StaleLock`] for a lock file that does not agree with the manifests,
/// [`MissingFeatures`] for a selection with a feature that no package has, and the errors of
/// [`cargo_metadata`].
pub fn cargo_metadata_full(workspace: &Path, scratch: &Path, features: &Features) -> Result<serde_json::Value> {
    let args = features.cargo_args();
    if workspace.join("Cargo.lock").is_file() {
        return metadata_command(workspace, Graph::Locked, &args, &crate::sandbox::Sandbox::default());
    }
    let _ = std::fs::remove_dir_all(scratch);
    link_tree(workspace, scratch).with_context(|| format!("cannot copy {} to {}", workspace.display(), scratch.display()))?;
    let lock = scratch.join("Cargo.lock");
    std::fs::write(&lock, "")?;
    let result = metadata_command(
        scratch,
        Graph::Full,
        &args,
        &crate::sandbox::Sandbox {
            files: vec![lock],
            ..crate::sandbox::Sandbox::default()
        },
    );
    let _ = std::fs::remove_dir_all(scratch);
    result
}

/// Copies a folder tree with hard links (a copy of the data when a link is not possible).
fn link_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            link_tree(&source, &target)?;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(&source)?, &target)?;
        } else if std::fs::hard_link(&source, &target).is_err() {
            std::fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// The lock file of a tree does not agree with the manifests of the tree: cargo must change the
/// lock file before it can build the tree. Semilla does not write a file of a tree.
#[derive(Debug)]
pub struct StaleLock {
    /// The folder of the tree.
    pub folder: std::path::PathBuf,
}

impl std::fmt::Display for StaleLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`Cargo.lock` does not agree with the manifests in {}", self.folder.display())
    }
}

impl std::error::Error for StaleLock {}

/// A feature selection with features that cargo does not find in the packages of the tree. The
/// names are the names of the selection that the error of cargo gives: `feature`, or
/// `package/feature`.
#[derive(Debug)]
pub struct MissingFeatures {
    /// The names, in the order of cargo.
    pub names: Vec<String>,
    /// The first error lines of cargo.
    pub text: String,
}

impl MissingFeatures {
    /// The missing features in the error text of `cargo metadata`, or `None` for a different
    /// error. Cargo gives three forms: "none of the selected packages contains these features:
    /// a, b" and "the package 'p' does not contain this feature: a" for a feature of the
    /// selection, and "depends on `m` with feature `f` but `m` does not have that feature" for a
    /// feature of a member that a member depends on.
    #[must_use]
    pub fn of(stderr: &str) -> Option<MissingFeatures> {
        let mut names = Vec::new();
        for line in stderr.lines() {
            // "none of the selected packages contains …" for a selection of more packages, and
            // "the package 'p' does not contain …" for a selection of one package.
            let rest = line.strip_prefix("error: none of the selected packages contains ").or_else(|| {
                line.strip_prefix("error: the package '")
                    .and_then(|rest| rest.split_once("' does not contain "))
                    .map(|(_, rest)| rest)
            });
            let selected = ["this feature: ", "these features: "]
                .iter()
                .find_map(|mark| rest.and_then(|rest| rest.strip_prefix(mark)));
            if let Some(list) = selected {
                names.extend(list.split(", ").map(str::to_string));
            } else if let Some((head, _)) = line
                .split_once("` but `")
                .filter(|(_, rest)| rest.ends_with("` does not have that feature."))
            {
                let (package, feature) = head.split_once("` with feature `").map_or(("", ""), |(start, feature)| {
                    (start.rsplit_once(" on `").map_or("", |(_, package)| package), feature)
                });
                names.push(format!("{package}/{feature}"));
            }
        }
        (!names.is_empty()).then(|| MissingFeatures {
            names,
            text: first_errors(stderr),
        })
    }
}

impl std::fmt::Display for MissingFeatures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cargo does not find the features {}: {}", self.names.join(", "), self.text)
    }
}

impl std::error::Error for MissingFeatures {}

/// The part of the dependency data that `cargo metadata` gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Graph {
    /// The packages of the workspace only. Cargo does not start the compiler.
    NoDeps,
    /// The full graph. Cargo can write the lock file.
    Full,
    /// The full graph from the lock file of the tree. Cargo does not write the lock file.
    Locked,
}

fn metadata_command(workspace: &Path, graph: Graph, args: &[String], sandbox: &crate::sandbox::Sandbox) -> Result<serde_json::Value> {
    metadata_command_with(&toolchain_root()?, workspace, graph, args, sandbox)
}

/// As [`metadata_command`], with the cargo of the toolchain folder `root`.
fn metadata_command_with(
    root: &Path,
    workspace: &Path,
    graph: Graph,
    args: &[String],
    sandbox: &crate::sandbox::Sandbox,
) -> Result<serde_json::Value> {
    CARGO_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let workspace_real = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let sandbox = crate::sandbox::Sandbox {
        folders: sandbox.folders.clone(),
        files: sandbox.files.clone(),
        read: read_list(&workspace_real, root),
        ..crate::sandbox::Sandbox::default()
    };
    let mut command = sandbox
        .command(root.join("bin/cargo"))
        .map_err(|cause| anyhow::anyhow!("cannot start the sandbox for `cargo metadata`: {cause}"))?;
    command.arg("metadata");
    match graph {
        Graph::NoDeps => drop(command.arg("--no-deps")),
        Graph::Full => {}
        Graph::Locked => drop(command.arg("--locked")),
    }
    command.args(["--offline", "--format-version", "1"]).args(args).current_dir(workspace);
    // A new environment (batch 5v, part A): no variable of the Semilla command goes to cargo.
    build_environment(&mut command, root, None);
    let output = crate::sandbox::run_and_stop(&mut command).context("cannot run cargo")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Only this command gives `--locked`, so only the lock file rule of cargo names the flag.
        // A package that is not in the cargo cache gives a different error (`--offline`).
        if graph == Graph::Locked
            && stderr
                .lines()
                .any(|line| line.starts_with("error") && line.contains("lock file") && line.contains("--locked was passed"))
        {
            return Err(anyhow::Error::new(StaleLock {
                folder: workspace.to_path_buf(),
            }));
        }
        if let Some(missing) = MissingFeatures::of(&stderr) {
            return Err(anyhow::Error::new(missing));
        }
        bail!("cargo cannot read the manifests in {}:\n{}", workspace.display(), first_errors(&stderr));
    }
    serde_json::from_slice(&output.stdout).context("the output of `cargo metadata` is not JSON")
}

/// The text for a check build that stops because a dependency is not in the cargo cache. The
/// step output uses it to tell that a code change is not necessary.
pub const MISSING_DEPENDENCY: &str = "Semilla has no result for the bodies: the check build does not download (cargo runs with `--offline`), and a dependency is not in the cargo cache of this machine. Run `cargo fetch` in the repository, then run the command again. A code change is not necessary.";

/// True if the error text of cargo says that cargo cannot get a dependency. The list has the
/// texts of cargo for a package that is not in the cache and for a registry that cargo cannot
/// read. Each other error stays a failed build.
#[must_use]
pub fn missing_dependency(text: &str) -> bool {
    [
        "failed to download",
        "unable to update registry",
        "failed to load source for dependency",
        "no matching package named",
        "you're using offline mode (--offline)",
        "--offline was specified",
    ]
    .iter()
    .any(|mark| text.contains(mark))
}

/// One error of the compiler in a build check: the target of cargo, and the text.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildError {
    /// The package ID of the target, as cargo writes it.
    pub package: String,
    /// The kinds of the target (`lib`, `bin`, `test`, `example`, `bench`, `custom-build`).
    pub kinds: Vec<String>,
    /// The name of the target.
    pub name: String,
    /// The text of the error, with the file and the line.
    pub text: String,
}

impl BuildError {
    /// True if the error can be an error of the build unit `unit`, in the words of cargo: for
    /// example `` `demo` (lib test) `` or `` `demo` (test "api") ``.
    #[must_use]
    pub fn in_unit(&self, unit: &str) -> bool {
        let Some((package, rest)) = unit.strip_prefix('`').and_then(|rest| rest.split_once("` (")) else {
            return false;
        };
        if !(self.package.contains(&format!("/{package}#"))
            || self.package.contains(&format!("#{package}@"))
            || self.package.starts_with(&format!("{package} ")))
        {
            return false;
        }
        let rest = rest.trim_end_matches(')');
        let kind = rest.split(' ').next().unwrap_or_default();
        match rest.split('"').nth(1) {
            Some(name) => self.name == name && self.kinds.iter().any(|found| found == kind),
            None if kind == "build" => self.kinds.iter().any(|found| found == "custom-build"),
            None => !self
                .kinds
                .iter()
                .any(|found| ["bin", "test", "example", "bench", "custom-build"].contains(&found.as_str())),
        }
    }
}

/// The result of the build check of one tree (design 53).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildRun {
    /// The build units that do not build, in the words of cargo: `` `demo` (lib test) ``. The
    /// list is empty if the tree builds.
    pub failed: Vec<String>,
    /// The errors of the compiler.
    pub errors: Vec<BuildError>,
    /// The `error` lines of cargo that name no build unit.
    pub other: String,
    /// The build units that cargo built in a run with a failure (the `compiler-artifact`
    /// messages), in the words of cargo. Empty if the tree builds.
    #[serde(default)]
    pub built: Vec<String>,
    /// Each build unit of the target list of the tree (`cargo metadata`), for a run with a
    /// failure. Empty if the tree builds, or if cargo cannot read the manifests.
    #[serde(default)]
    pub targets: Vec<String>,
}

/// The state of a build unit in the build check of one tree (design 53.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitState {
    /// Cargo built the unit. For a tree that builds, this is the state of each unit: a unit
    /// that the tree does not have is a new unit, with the same effect.
    Builds,
    /// The unit does not build.
    Fails,
    /// The tree has the unit, but cargo did not check it: a unit that it needs does not build.
    NotChecked,
    /// The tree does not have the unit.
    Absent,
}

impl BuildRun {
    /// The state of a build unit in this run. The facts are the failed list, the
    /// `compiler-artifact` messages, and the target list of the tree. If cargo started no build
    /// (a manifest that it cannot read), no unit of the tree was checked.
    #[must_use]
    pub fn state(&self, unit: &str) -> UnitState {
        let has = |list: &[String]| list.iter().any(|known| known == unit);
        if has(&self.failed) {
            UnitState::Fails
        } else if self.failed.is_empty() || has(&self.built) {
            UnitState::Builds
        } else if has(&self.targets) || self.failed.iter().any(|failed| failed == NO_UNIT) {
            UnitState::NotChecked
        } else {
            UnitState::Absent
        }
    }
}

/// The name of a build unit in the words of cargo, from the package name, the kinds and the
/// name of the target, and the test mode: `` `demo` (lib test) ``, `` `demo` (test "api") ``.
fn unit_name(package: &str, kinds: &[&str], name: &str, test: bool) -> String {
    let kind = kinds
        .iter()
        .copied()
        .find(|kind| ["bin", "test", "bench", "example", "custom-build"].contains(kind))
        .unwrap_or("lib");
    let mode = if test && !["test", "bench", "custom-build"].contains(&kind) {
        " test"
    } else {
        ""
    };
    match kind {
        "lib" => format!("`{package}` (lib{mode})"),
        "custom-build" => format!("`{package}` (build script)"),
        _ => format!("`{package}` ({kind} \"{name}\"{mode})"),
    }
}

/// The name of the unit of a build script that runs.
fn script_run(package: &str) -> String {
    format!("`{package}` (build script run)")
}

/// The package name in a package ID of cargo: `path+file:///work/demo#0.1.0`,
/// `registry+https://…#serde@1.0.0`, or the old form `demo 0.1.0 (path+file:///work/demo)`.
fn package_name(id: &str) -> String {
    if let Some((name, _)) = id.split_once(' ') {
        return name.to_string();
    }
    let (source, tail) = id.rsplit_once('#').unwrap_or((id, ""));
    match tail.split_once('@') {
        Some((name, _)) => name.to_string(),
        None => source.rsplit('/').next().unwrap_or(source).to_string(),
    }
}

/// The build units that cargo built: the `compiler-artifact` messages, and the build scripts
/// that ran (`build-script-executed`). `names` has the package name of each package ID of the
/// workspace.
fn built_units(stdout: &str, names: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let mut units = std::collections::BTreeSet::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(id) = message.get("package_id").and_then(|id| id.as_str()) else {
            continue;
        };
        let package = names.get(id).cloned().unwrap_or_else(|| package_name(id));
        match message.get("reason").and_then(|reason| reason.as_str()) {
            Some("compiler-artifact") => {
                let Some(target) = message.get("target") else { continue };
                let kinds: Vec<&str> = target
                    .get("kind")
                    .and_then(|kinds| kinds.as_array())
                    .map_or_default(|kinds| kinds.iter().filter_map(|kind| kind.as_str()).collect());
                let name = target.get("name").and_then(|name| name.as_str()).unwrap_or_default();
                let test = message
                    .get("profile")
                    .and_then(|profile| profile.get("test"))
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                units.insert(unit_name(&package, &kinds, name, test));
            }
            Some("build-script-executed") => drop(units.insert(script_run(&package))),
            _ => {}
        }
    }
    units.into_iter().collect()
}

/// The package names by package ID, and each build unit that `cargo check --all-targets` has
/// for the target list of a workspace (the output of `cargo metadata --no-deps`).
#[must_use]
pub fn target_units(metadata: &serde_json::Value) -> (std::collections::BTreeMap<String, String>, Vec<String>) {
    let mut names = std::collections::BTreeMap::new();
    let mut units = std::collections::BTreeSet::new();
    for package in metadata.get("packages").and_then(|packages| packages.as_array()).into_iter().flatten() {
        let Some(package_name) = package.get("name").and_then(|name| name.as_str()) else {
            continue;
        };
        if let Some(id) = package.get("id").and_then(|id| id.as_str()) {
            names.insert(id.to_string(), package_name.to_string());
        }
        for target in package.get("targets").and_then(|targets| targets.as_array()).into_iter().flatten() {
            let kinds: Vec<&str> = target
                .get("kind")
                .and_then(|kinds| kinds.as_array())
                .map_or_default(|kinds| kinds.iter().filter_map(|kind| kind.as_str()).collect());
            let name = target.get("name").and_then(|name| name.as_str()).unwrap_or_default();
            units.insert(unit_name(package_name, &kinds, name, false));
            // A target with the test mode has a second unit. A build script has the unit of its run.
            if target.get("test").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                units.insert(unit_name(package_name, &kinds, name, true));
            }
            if kinds.contains(&"custom-build") {
                units.insert(script_run(package_name));
            }
        }
    }
    (names, units.into_iter().collect())
}

/// The name of the failed unit of a tree that cargo cannot start to build (design 53): for
/// example a manifest that cargo cannot read.
pub const NO_UNIT: &str = "`workspace` (cargo starts no build)";

/// The build units of the lines `error: could not compile ...` of cargo, and each package
/// with a build script that fails when it runs.
fn failed_units(stderr: &str) -> Vec<String> {
    let mut units: Vec<String> = stderr
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("error: could not compile "))
        .filter_map(|rest| rest.find(") ").map(|end| rest[..=end].to_string()))
        .collect();
    let scripts = stderr
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("error: failed to run custom build command for `"));
    units.extend(scripts.filter_map(|rest| rest.split([' ', '`']).next()).map(script_run));
    units.sort();
    units.dedup();
    units
}

/// The errors of the compiler in the JSON messages of cargo. An error text shows one time.
fn build_errors(stdout: &str) -> Vec<BuildError> {
    let mut errors: Vec<BuildError> = Vec::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message.get("reason").and_then(|r| r.as_str()) != Some("compiler-message") {
            continue;
        }
        let Some(diagnostic) = message.get("message") else { continue };
        if diagnostic
            .get("level")
            .and_then(|l| l.as_str())
            .is_none_or(|level| !level.starts_with("error"))
        {
            continue;
        }
        let Some(text) = diagnostic
            .get("rendered")
            .and_then(|r| r.as_str())
            .or_else(|| diagnostic.get("message").and_then(|m| m.as_str()))
        else {
            continue;
        };
        let text = text.trim_end();
        // The summary "aborting due to N previous errors" is not a cause.
        if text.contains("aborting due to") {
            continue;
        }
        let target = message.get("target");
        let word = |key: &str| {
            target
                .and_then(|target| target.get(key))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string()
        };
        let kinds = target
            .and_then(|target| target.get("kind"))
            .and_then(|kinds| kinds.as_array())
            .map_or_default(|kinds| kinds.iter().filter_map(|kind| kind.as_str().map(str::to_string)).collect());
        let error = BuildError {
            package: message.get("package_id").and_then(|id| id.as_str()).unwrap_or_default().to_string(),
            kinds,
            name: word("name"),
            text: text.to_string(),
        };
        // A library and its test build give the same error two times.
        if !errors
            .iter()
            .any(|known| known.text == error.text && known.package == error.package && known.kinds == error.kinds && known.name == error.name)
        {
            errors.push(error);
        }
    }
    errors
}

/// Runs the build check of a tree (design 53): `cargo check` for each target of the workspace,
/// with the toolchain of the tree ([`check_toolchain`]), and with the new environment and the
/// sandbox of a check build. The MIR driver does not run. `--keep-going` gives each build unit
/// that does not build.
///
/// `Ok` is a result of the code: the units that do not build, and their errors. `Err` is a
/// check that cannot run: no sandbox, a dependency that is not in the cargo cache, or a disk
/// with no space.
///
/// # Errors
/// Returns an error when the check cannot run (see above).
pub fn build_check(workspace: &Path, target_dir: &Path, toolchain: &CheckToolchain) -> Result<BuildRun> {
    let root = toolchain.root.clone();
    std::fs::create_dir_all(target_dir).with_context(|| format!("cannot create {}", target_dir.display()))?;
    let target_dir = std::fs::canonicalize(target_dir)?;
    let temporary = target_dir.join("tmp");
    std::fs::create_dir_all(&temporary).with_context(|| format!("cannot create {}", temporary.display()))?;
    CARGO_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // The sandbox of a check build (design 27): the build writes only its target folder.
    let workspace_real = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let mut sandbox = crate::sandbox::Sandbox {
        folders: vec![target_dir.clone()],
        read: read_list(&workspace_real, &root),
        ..crate::sandbox::Sandbox::default()
    };
    // A tree with no lock file: cargo must write one, as in a check build of phase 2.
    let lock = workspace.join("Cargo.lock");
    if !lock.exists() && std::fs::write(&lock, "").is_ok() {
        sandbox.files.push(lock);
    }
    let mut command = sandbox
        .command(root.join("bin/cargo"))
        .map_err(|cause| anyhow::anyhow!("cannot start the sandbox for the build check: {cause}"))?;
    command.args([
        "check",
        "--workspace",
        "--quiet",
        "--offline",
        "--all-targets",
        "--keep-going",
        "--message-format=json",
    ]);
    command.arg("--target-dir").arg(&target_dir).current_dir(workspace);
    build_environment(&mut command, &root, Some(&temporary));
    let output = crate::sandbox::run_and_stop(&mut command).with_context(|| format!("cannot run {}", root.join("bin/cargo").display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(BuildRun::default());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let errors = build_errors(&stdout);
    let all = format!(
        "{stderr}\n{}",
        errors.iter().map(|error| error.text.as_str()).collect::<Vec<_>>().join("\n")
    );
    // The causes that are not a defect of the code of the tree.
    if missing_dependency(&all) {
        bail!(
            "a dependency is not in the cargo cache of this machine, and the build check does not download (cargo runs with `--offline`). Run `cargo fetch` in the repository.\n{}",
            first_errors(&stderr)
        );
    }
    if all.contains("No space left on device") {
        bail!(
            "the disk has no space for the build folder {}.\n{}",
            target_dir.display(),
            first_errors(&stderr)
        );
    }
    let mut failed = failed_units(&stderr);
    // A cargo before version 1.74 does not have the option.
    if failed.is_empty() && errors.is_empty() && stderr.contains("--keep-going") {
        bail!(
            "the cargo of the toolchain {} does not have the option `--keep-going` (cargo 1.74 or later has it).\n{}",
            toolchain.name,
            first_errors(&stderr)
        );
    }
    if failed.is_empty() && errors.is_empty() && all.contains("Permission denied") {
        bail!(
            "the sandbox of the build stops a read or a write (the build writes only {}).\n{}",
            target_dir.display(),
            first_errors(&stderr)
        );
    }
    if failed.is_empty() {
        failed.push(NO_UNIT.to_string());
    }
    let other: Vec<&str> = stderr
        .lines()
        .filter(|line| !line.trim_start().starts_with("error: could not compile "))
        .collect();
    let mut other = if other.iter().any(|line| line.starts_with("error")) {
        first_errors(&other.join("\n")).trim_end().to_string()
    } else {
        String::new()
    };
    // A file outside the tree that the sandbox does not let the build read.
    if let Some(outside) = outside_files(&all) {
        other = format!("{other}\n{outside}").trim_start().to_string();
    }
    // The facts for the state of each unit (design 53.4): the units that cargo built, and the
    // target list of the tree. `cargo metadata --no-deps` starts no compiler and runs no code.
    let (names, targets) = metadata_command_with(&root, workspace, Graph::NoDeps, &[], &crate::sandbox::Sandbox::default())
        .map_or_default(|metadata| target_units(&metadata));
    let built = built_units(&stdout, &names);
    Ok(BuildRun {
        failed,
        errors,
        other,
        built,
        targets,
    })
}

/// The text for a file that a build cannot read (batch 5v, part C): the paths of the error
/// lines `couldn't read `<path>`: Permission denied`, and the rule.
#[must_use]
pub fn outside_files(text: &str) -> Option<String> {
    let mut files: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("Permission denied"))
        .filter_map(|line| {
            line.split_once("couldn't read `")
                .or_else(|| line.split_once("couldn't read "))
                .map(|(_, rest)| rest)
        })
        .filter_map(|rest| rest.split_once("`: ").or_else(|| rest.split_once(": ")).map(|(path, _)| path))
        .collect();
    files.sort_unstable();
    files.dedup();
    if files.is_empty() {
        return None;
    }
    let list = files.iter().map(|file| format!("`{file}`")).collect::<Vec<_>>().join(", ");
    Some(format!(
        "The file {list} is outside the build folder. A check build reads only the files of the tree, the toolchain, and the cargo registry. Put the file in the tree, and name it with a path relative to the source file."
    ))
}

#[cfg(test)]
mod build_check_tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(std::string::ToString::to_string).collect()
    }

    #[test]
    fn a_unit_has_the_name_that_cargo_gives() {
        assert_eq!(unit_name("shop", &["lib"], "shop", false), "`shop` (lib)");
        assert_eq!(unit_name("shop", &["rlib", "cdylib"], "shop", true), "`shop` (lib test)");
        assert_eq!(unit_name("shop", &["proc-macro"], "shop", false), "`shop` (lib)");
        assert_eq!(unit_name("shop", &["bin"], "tool", false), "`shop` (bin \"tool\")");
        assert_eq!(unit_name("shop", &["bin"], "tool", true), "`shop` (bin \"tool\" test)");
        assert_eq!(unit_name("shop", &["test"], "api", true), "`shop` (test \"api\")");
        assert_eq!(unit_name("shop", &["bench"], "speed", true), "`shop` (bench \"speed\")");
        assert_eq!(unit_name("shop", &["example"], "demo", false), "`shop` (example \"demo\")");
        assert_eq!(unit_name("shop", &["custom-build"], "build-script-build", false), "`shop` (build script)");
        assert_eq!(package_name("path+file:///work/shop#0.1.0"), "shop");
        assert_eq!(package_name("path+file:///work/dir#shop@0.1.0"), "shop");
        assert_eq!(package_name("registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0"), "serde");
        assert_eq!(package_name("shop 0.1.0 (path+file:///work/shop)"), "shop");
    }

    // rule+ R53.4-1 R53.4-2 R53.4-3 R53.4-4 R53.4-9
    // rule- R53.4-1 R53.4-2 R53.4-3 R53.4-4 R53.4-9
    #[test]
    fn the_state_of_a_unit_comes_from_the_facts_of_the_cargo_run() {
        // The base tree of design 53.4: the library does not build, so cargo does not check
        // the integration test. The build script builds and runs.
        let id = "path+file:///work/dir#0.1.0";
        let metadata = serde_json::json!({"packages": [{"id": id, "name": "shop", "targets": [
            {"kind": ["lib"], "name": "shop", "test": true},
            {"kind": ["test"], "name": "api", "test": true},
            {"kind": ["example"], "name": "demo", "test": false},
            {"kind": ["custom-build"], "name": "build-script-build", "test": false},
        ]}]});
        let (names, targets) = target_units(&metadata);
        assert_eq!(
            targets,
            words(&[
                "`shop` (build script run)",
                "`shop` (build script)",
                "`shop` (example \"demo\")",
                "`shop` (lib test)",
                "`shop` (lib)",
                "`shop` (test \"api\")"
            ])
        );
        let artifact = |kind: &str, name: &str, test: bool| {
            serde_json::json!({"reason": "compiler-artifact", "package_id": id, "target": {"kind": [kind], "name": name}, "profile": {"test": test}})
                .to_string()
        };
        let stdout = [
            artifact("custom-build", "build-script-build", false),
            serde_json::json!({"reason": "build-script-executed", "package_id": id}).to_string(),
            serde_json::json!({"reason": "build-finished", "success": false}).to_string(),
        ]
        .join("\n");
        // The package name comes from the target list: the folder name `dir` is not the name.
        let built = built_units(&stdout, &names);
        assert_eq!(built, words(&["`shop` (build script run)", "`shop` (build script)"]));
        let run = BuildRun {
            failed: words(&["`shop` (lib test)", "`shop` (lib)"]),
            built,
            targets,
            ..Default::default()
        };
        assert_eq!(run.state("`shop` (lib)"), UnitState::Fails);
        // The failed list comes from the lines "could not compile" of cargo (R53.4-1).
        assert_eq!(
            failed_units(
                "error: could not compile `shop` (lib) due to 1 previous error\nerror: could not compile `shop` (lib test) due to 2 previous errors\n"
            ),
            run.failed
        );
        // Negative: an error line of a different kind and a warning line name no target.
        assert_eq!(
            failed_units("error: expected one of `!` or `::`, found `x`\nwarning: `shop` (lib) generated 1 warning\n"),
            Vec::<String>::new()
        );
        assert_eq!(run.state("`shop` (build script)"), UnitState::Builds);
        assert_eq!(run.state("`shop` (test \"api\")"), UnitState::NotChecked);
        assert_eq!(run.state("`shop` (example \"demo\")"), UnitState::NotChecked);
        // The tree does not have this target: a step that adds it makes its error.
        assert_eq!(run.state("`shop` (test \"new\")"), UnitState::Absent);
        // A tree that builds: each unit builds.
        assert_eq!(BuildRun::default().state("`shop` (test \"api\")"), UnitState::Builds);
        // Cargo started no build: no unit of the tree was checked.
        let no_build = BuildRun {
            failed: words(&[NO_UNIT]),
            ..Default::default()
        };
        assert_eq!(no_build.state("`shop` (lib)"), UnitState::NotChecked);
        assert_eq!(no_build.state(NO_UNIT), UnitState::Fails);
        // A stored result of batch 9a4 has no such lists: the state is not `NotChecked`.
        let old: BuildRun = serde_json::from_str(r#"{"failed":["`shop` (lib)"],"errors":[],"other":""}"#).unwrap();
        assert_eq!(old.state("`shop` (test \"api\")"), UnitState::Absent);
    }

    /// A folder with the two programs of a toolchain. `rustc` has the given content.
    fn toolchain_folder(root: &Path, rustc: &str) {
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/cargo"), "").unwrap();
        std::fs::write(root.join("bin/rustc"), rustc).unwrap();
    }

    #[test]
    fn the_key_of_a_stored_result_has_the_identity_of_the_toolchain() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        toolchain_folder(&one, "a");
        toolchain_folder(&two, "a");
        let key = |root: &Path| {
            check_settings_key(
                dir.path(),
                &CheckToolchain {
                    root: root.to_path_buf(),
                    name: String::new(),
                },
            )
        };
        let first = key(&one);
        assert_eq!(first, key(&one));
        // A different folder is a different toolchain.
        assert_ne!(first, key(&two));
        // A new compiler binary in the same folder (an update of `stable`) is a different toolchain.
        std::fs::write(one.join("bin/rustc"), "a longer file").unwrap();
        assert_ne!(first, key(&one));
    }

    #[test]
    fn a_toolchain_path_of_the_tree_must_be_an_absolute_toolchain_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("custom");
        toolchain_folder(&root, "a");
        let found = check_toolchain(Some((&TreeToolchain::Path(root.clone()), "rust-toolchain.toml"))).unwrap();
        assert_eq!(found.root, std::fs::canonicalize(&root).unwrap());
        assert!(found.name.contains("the file `rust-toolchain.toml` of the tree"), "{}", found.name);
        for path in [PathBuf::from("custom"), dir.path().join("no-such-folder")] {
            let error = check_toolchain(Some((&TreeToolchain::Path(path), "rust-toolchain.toml")))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("can use only an absolute path of a folder with `bin/cargo` and `bin/rustc`"),
                "{error}"
            );
        }
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::MissingFeatures;

    /// [R115.2-1] The features that cargo does not find come from the error of cargo.
    #[test]
    fn the_missing_features_come_from_the_error_of_cargo() {
        let names = |text: &str| MissingFeatures::of(text).map(|missing| missing.names);
        let one = "error: none of the selected packages contains this feature: m/nope\nselected packages: m, top\n";
        assert_eq!(names(one), Some(vec!["m/nope".to_string()]));
        let two = "error: none of the selected packages contains these features: fast2, nope\nhelp: there is a similarly named feature: fast\n";
        assert_eq!(names(two), Some(vec!["fast2".to_string(), "nope".to_string()]));
        let member =
            "error: failed to select a version for `m`.\npackage `top` depends on `m` with feature `nope` but `m` does not have that feature.\n";
        assert_eq!(names(member), Some(vec!["m/nope".to_string()]));
        let single = "error: the package 'depot' does not contain this feature: nosuch\n";
        assert_eq!(names(single), Some(vec!["nosuch".to_string()]));
        assert_eq!(names("error: failed to parse manifest at `/x/Cargo.toml`\n"), None);
    }
}
