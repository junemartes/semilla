//! The parts of one check build: its folders, its command, its sandbox, its timing lines, and
//! the error of a build that fails.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use super::{
    CheckRun, DRIVER_SPLITS, DriverSplit, FailedBuild, KNOWN_ENV, MISSING_DEPENDENCY, Mode, build_environment, error_text, known_keys_file,
    missing_dependency, outside_files, read_list,
};

/// The folders of one check build: the records folder, the target folder, and the folder of
/// the temporary files of the build (in the target folder).
pub(super) struct Folders {
    pub(super) out: PathBuf,
    pub(super) target_dir: PathBuf,
    pub(super) temporary: PathBuf,
}

impl Folders {
    /// Makes the folders. The temporary files of the build go to the target folder. `HOME` is
    /// the same folder: a program of the build that looks for a file of the user finds an empty
    /// folder.
    pub(super) fn create(out: &Path, target_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
        let out = std::fs::canonicalize(out)?;
        std::fs::create_dir_all(target_dir).with_context(|| format!("cannot create {}", target_dir.display()))?;
        let target_dir = std::fs::canonicalize(target_dir)?;
        let temporary = target_dir.join("tmp");
        std::fs::create_dir_all(&temporary)?;
        Ok(Self { out, target_dir, temporary })
    }

    /// The cargo command of the check build with its arguments and its environment.
    pub(super) fn command(&self, command: &mut Command, run: CheckRun<'_>, root: &Path, driver: &Path, forms: bool) {
        // `--offline`: the check build does not download (the sandbox stops the network). Without the
        // flag, cargo tries to update the registry for a tree with no lock file (a library that
        // ignores `Cargo.lock`), and the build fails. With the flag, cargo uses the packages in the
        // cargo cache of this machine.
        command.args(["check", "--workspace", "--quiet", "--offline"]);
        command.args(run.config.target_args());
        match run.mode {
            Mode::Plain => {}
            Mode::Json => drop(command.arg("--message-format=json")),
        }
        command.args(run.config.cargo_args());
        self.environment(command, run, root, driver, forms);
    }

    /// The target folder, the working folder, and the environment of a cargo command of the
    /// build: the check build and the doc test record of its tree (R123-12) get the same
    /// values, so cargo finds each unit of the check fresh for the run of rustdoc.
    pub(super) fn environment(&self, command: &mut Command, run: CheckRun<'_>, root: &Path, driver: &Path, forms: bool) {
        command.arg("--target-dir").arg(&self.target_dir).current_dir(run.workspace);
        // A new environment: no variable of the Semilla command goes to the build. So the records
        // of a tree depend only on the tree and on the settings in `settings_key`.
        build_environment(command, root, Some(&self.temporary));
        command
            .env("RUSTC_WORKSPACE_WRAPPER", driver)
            .env("SEMILLA_MIR_LEVEL", run.level)
            .env("SEMILLA_MIR_OUT", &self.out)
            .env("SEMILLA_MIR_RUN", run.nonce);
        // No file of an internal compiler error in the tree.
        command.env("RUSTC_ICE", "0");
        // [R75.2-1] The switch of the test of a model defect (design 75) goes to the driver.
        if let Ok(rule) = std::env::var("SEMILLA_TEST_RULE_OFF") {
            command.env("SEMILLA_TEST_RULE_OFF", rule);
        }
        if !forms {
            command.env("SEMILLA_MIR_FORMS", "off");
        }
        if run.trait_table {
            command.env("SEMILLA_TRAIT_TABLE", &self.out);
        }
        // [R93.3-1] The known keys of the store, at N0 only. Cargo does not track the variable, so
        // it changes no fingerprint of a unit.
        if let Some(file) = known_keys_file(&self.target_dir).filter(|_| run.level == "n0") {
            command.env(KNOWN_ENV, file);
        }
    }

    /// [R91.5-1] With the timing lines on, the driver writes one timing line for each member
    /// crate that it compiles, in the folder of the temporary files of the build (the sandbox
    /// lets the build write there). The variable changes no record: cargo does not track it.
    pub(super) fn timing_file(&self, command: &mut Command) -> Option<PathBuf> {
        let timing_file = std::env::var_os("SEMILLA_TIMING")
            .is_some()
            .then(|| self.temporary.join(format!("semilla-driver-timing-{}.txt", std::process::id())));
        if let Some(file) = &timing_file {
            let _ = std::fs::remove_file(file);
            command.env("SEMILLA_DRIVER_TIMING", file);
        }
        timing_file
    }

    /// The sandbox (design 27). A build script and a proc macro of the tree run in this build.
    /// They write only the cargo target folder and the records folder. They read only these
    /// folders, the build folder, the toolchain, the cargo registry, the system folders, and the
    /// driver. They make no socket.
    pub(super) fn sandbox(&self, workspace: &Path, root: &Path, driver: &Path) -> Result<semilla_host::sandbox::BuildCommand> {
        let workspace_real = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
        let mut read = read_list(&workspace_real, root);
        read.push(driver.to_path_buf());
        let mut sandbox = semilla_host::sandbox::Sandbox {
            folders: vec![self.target_dir.clone(), self.out.clone()],
            read,
            ..semilla_host::sandbox::Sandbox::default()
        };
        // A tree with no lock file: cargo must write one. Semilla makes an empty file, and the build
        // can write this one file. The next build of this folder starts from the files of its tree.
        let lock = workspace.join("Cargo.lock");
        if !lock.exists() && std::fs::write(&lock, "").is_ok() {
            sandbox.files.push(lock);
        }
        sandbox
            .command(root.join("bin/cargo"))
            .map_err(|cause| anyhow::anyhow!("cannot start the sandbox for the check build: {cause}"))
    }

    /// Keeps the timing lines of the driver for the build of this target folder.
    pub(super) fn record_timing(&self, file: &Path, started: std::time::SystemTime) {
        let lines = std::fs::read_to_string(file).unwrap_or_default();
        let _ = std::fs::remove_file(file);
        // The time of each member crate: the compile that ends last sets the end of the build.
        for line in lines.lines() {
            let words: Vec<&str> = line.split(' ').collect();
            if let [_, name, start, end, before, driver, ..] = words.as_slice() {
                let seconds = |text: &str| text.parse::<f64>().unwrap_or_default() / 1e9;
                eprintln!(
                    "[timing] the compile of {name}: {:.2} s (rustc before the driver {:.2} s, the driver {:.2} s)",
                    seconds(end) - seconds(start),
                    seconds(before),
                    seconds(driver)
                );
            }
        }
        let split = DriverSplit::of(&lines, started, std::time::SystemTime::now());
        DRIVER_SPLITS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((self.target_dir.clone(), split));
    }
}

/// The error of a check build that fails, with a hint for a read or a write that the sandbox
/// stops.
pub(super) fn check_failure(run: CheckRun<'_>, output: &std::process::Output) -> anyhow::Error {
    let CheckRun {
        workspace, level, config, ..
    } = run;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let text = error_text(&stdout, &String::from_utf8_lossy(&output.stderr));
    // A dependency that cargo cannot get is not a defect of the code of the tree.
    if missing_dependency(&text) {
        return anyhow::anyhow!(
            "cargo cannot get a dependency for the check build in {} (level {level}, configuration `{}`):\n{text}\n\n{MISSING_DEPENDENCY}",
            workspace.display(),
            config.name()
        );
    }
    // A read or a write that the sandbox stops shows as "Permission denied".
    let limits = semilla_host::sandbox::missing().map_or_default(|missing| missing.limits);
    let hint = if limits.contains(&semilla_host::sandbox::Limit::Write) || !text.contains("Permission denied") {
        String::new()
    } else if let Some(outside) = outside_files(&text) {
        format!("\n\n{outside}")
    } else {
        "\n\nThe check build runs in a sandbox: it writes only its build folder, it reads only the tree, the toolchain, and the cargo registry, and it does not download. Possible causes: a dependency is not in the cargo cache of this machine (run `cargo fetch` in the repository); `Cargo.lock` does not agree with a manifest (update it, and put it in the step); a build script or a proc macro writes a file outside `OUT_DIR`, or reads a file outside the tree.".to_string()
    };
    let targets = if config.narrow {
        "the body check builds the libraries and the binaries"
    } else {
        "the body check builds all targets, so the test code must compile too"
    };
    let text = format!(
        "cargo check failed in {} (level {level}, configuration `{}`); {targets}:\n{text}{hint}",
        workspace.display(),
        config.name()
    );
    anyhow::Error::new(FailedBuild { text, stdout })
}
