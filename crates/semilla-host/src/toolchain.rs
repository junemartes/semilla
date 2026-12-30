//! The toolchain of Semilla and the environment of each program that Semilla starts with it:
//! the name and the folder of the toolchain, the cargo home, the environment of a build command,
//! and the paths that a build command can read. The check build, the build check of a step, and
//! the language server of Rust start their programs with these values.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;

/// The toolchain file of the semilla workspace. The driver links to this exact nightly, so the
/// checked workspace must use the same toolchain (the metadata of its crates must match).
const TOOLCHAIN_FILE: &str = include_str!("../../../rust-toolchain.toml");

/// Returns the toolchain name of the driver: `SEMILLA_TOOLCHAIN` if it is set, else the channel in
/// the semilla `rust-toolchain.toml`.
///
/// # Panics
/// Panics if the `rust-toolchain.toml` of Semilla has no channel. The build includes that file, so a test finds this defect.
#[must_use]
pub fn toolchain() -> String {
    if let Ok(name) = std::env::var("SEMILLA_TOOLCHAIN") {
        return name;
    }
    TOOLCHAIN_FILE
        .lines()
        .find_map(|line| {
            let value = line.trim().strip_prefix("channel")?.trim().strip_prefix('=')?.trim();
            Some(value.trim_matches('"').to_string())
        })
        .expect("rust-toolchain.toml has a channel")
}

/// The program `name` of Semilla: next to the current executable (or one folder up, for test
/// binaries in `target/debug/deps`), else in `target/debug` of the semilla workspace.
#[must_use]
pub fn beside_this_program(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    let near = dir.into_iter().chain(dir.and_then(Path::parent)).map(Path::to_path_buf);
    near.chain([semilla_workspace().join("target/debug")])
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

/// The cargo home folder of the builds: `CARGO_HOME` if it is an absolute path, else
/// `$HOME/.cargo`. The path is part of the key of the settings of a build: a different cargo home
/// has different results.
#[must_use]
pub fn cargo_home() -> Option<PathBuf> {
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let home = absolute("CARGO_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cargo")))?;
    Some(std::fs::canonicalize(&home).unwrap_or(home))
}

/// The folder of the toolchain of the driver (the sysroot). Semilla starts `bin/cargo` and
/// `bin/rustc` of this folder by their full paths, so no program of `PATH` and no rustup proxy
/// decides the compiler (batch 5v, part A).
///
/// The folder is `toolchains/<name>` of the rustup home (`RUSTUP_HOME` if it is an absolute
/// path, else `$HOME/.rustup`), or the one folder there whose name starts with `<name>-`. The
/// path, and the size and the time of `bin/rustc`, are part of the key of the settings of a build.
///
/// # Errors
/// Returns an error when the rustup home or the toolchain folder is not found.
pub fn toolchain_root() -> Result<PathBuf> {
    static ROOT: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let name = toolchain();
        let Some(home) = rustup_home() else {
            return Err("cannot find the rustup home: set RUSTUP_HOME or HOME to an absolute path".to_string());
        };
        let folder = home.join("toolchains");
        let is_toolchain = |path: &Path| path.join("bin/cargo").is_file() && path.join("bin/rustc").is_file();
        let mut found: Vec<PathBuf> = vec![folder.join(&name)].into_iter().filter(|path| is_toolchain(path)).collect();
        if found.is_empty() {
            let start = format!("{name}-");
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
            [one] => Ok(std::fs::canonicalize(one).unwrap_or_else(|_| one.clone())),
            [] => Err(format!(
                "cannot find the toolchain `{name}` in {}. Run `rustup toolchain install {name}`, or set RUSTUP_HOME",
                folder.display()
            )),
            _ => Err(format!(
                "{} has more than one toolchain `{name}`: set SEMILLA_TOOLCHAIN to the full name",
                folder.display()
            )),
        }
    })
    .clone()
    .map_err(|text| anyhow::anyhow!(text))
}

/// The rustup home: `RUSTUP_HOME` if it is an absolute path, else `$HOME/.rustup`.
#[must_use]
pub fn rustup_home() -> Option<PathBuf> {
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    absolute("RUSTUP_HOME").or_else(|| absolute("HOME").map(|home| home.join(".rustup")))
}

/// The root folder of the semilla workspace (where this crate was compiled).
#[must_use]
pub fn semilla_workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The new environment of a command of a build (batch 5v, part A). The command starts from an
/// empty environment. No variable of the Semilla command goes to the build. The values:
///
/// - `PATH`: the `bin` folder of the toolchain, then `/usr/local/bin:/usr/bin:/bin`.
/// - `CARGO_HOME`: [`cargo_home`]. The path is part of the key of the settings of a build.
/// - `LD_LIBRARY_PATH`: the `lib` folder of the toolchain (the driver needs it).
/// - `HOME` and `TMPDIR`: `scratch`, a folder that the build can write.
pub fn build_environment(command: &mut Command, root: &Path, scratch: Option<&Path>) {
    command.env_clear();
    command.env("PATH", crate::sandbox::build_path(&root.join("bin")));
    command.env("LD_LIBRARY_PATH", root.join("lib"));
    if let Some(home) = cargo_home() {
        command.env("CARGO_HOME", home);
    }
    if let Some(scratch) = scratch {
        command.env("HOME", scratch).env("TMPDIR", scratch);
    }
}

/// The paths that each build command can read (batch 5v, part C): the build folder, the
/// toolchain folder, the registry and the git folders of the cargo home, and each cargo
/// configuration file outside the tree. The sandbox adds the system folders.
#[must_use]
pub fn read_list(workspace: &Path, root: &Path) -> Vec<PathBuf> {
    let mut list = vec![workspace.to_path_buf(), root.to_path_buf()];
    if let Some(home) = cargo_home() {
        list.extend([home.join("registry"), home.join("git")]);
    }
    list.extend(outer_configs(workspace));
    list
}

/// Each cargo configuration file outside the tree that a build in `build_base` reads: the files
/// `.cargo/config.toml` and `.cargo/config` of `build_base` and of each parent folder, and the
/// two files of the cargo home. Only the files that exist are in the list. The sandbox lets a
/// build read exactly these files, and the key of the settings of a build has the content of each
/// of them.
#[must_use]
pub fn outer_configs(build_base: &Path) -> Vec<PathBuf> {
    let mut configs: Vec<PathBuf> = build_base
        .ancestors()
        .flat_map(|dir| [dir.join(".cargo/config.toml"), dir.join(".cargo/config")])
        .collect();
    if let Some(home) = cargo_home() {
        configs.extend([home.join("config.toml"), home.join("config")]);
    }
    configs.retain(|file| file.is_file());
    configs.dedup();
    configs
}
