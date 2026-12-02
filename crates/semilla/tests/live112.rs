//! Design 112.2: a fact that waits for the record of the compiler in a fast step gets its result
//! when the record is written, while the background check still runs.
//!
//! - [R112.2-9] `semilla status` reads the records of the live build: a fact that reads only the
//!   front end record has its result when each unit has its front end record; a fact that needs
//!   the type check has its result when each unit has its name record; a false fact rejects the
//!   session at that moment.
//! - [R112.2-12] `semilla status --wait` ends when a fact of phase 1 rejects its step, with the
//!   exit code of a rejected result.
//!
//! The test controls the moment with a wrapper of the driver (`SEMILLA_MIR_DRIVER`): the
//! wrapper stops each compile of the crate `shop` before and after the driver, while a gate file
//! is there.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The library of the three versions: the limit of `clamp` is 100, then 90, then 50.
fn library(limit: u32) -> String {
    format!("pub fn double(x: u32) -> u32 {{\n    x.wrapping_mul(2)\n}}\n\npub fn clamp(x: u32) -> u32 {{\n    x.min({limit})\n}}\n")
}

/// The intent file of the fast step: a `changed` fact that holds, a `changed` fact that is false,
/// a pair of code with no item for its scope, and a pair of code with a method name.
const INTENT: &str = "/// The limit.\nfn limit(s: &mut Step) {\n    s.new_construct(after::shop::clamp, \"a lower limit\", \"A lower limit.\");\n    s.new_construct(after::shop::double, \"no change\", \"No change.\");\n    s.rewritten_in(after::shop::nothing, |x: u32| x + 1, |x: u32| x + 2, \"No item.\");\n    s.rewritten(|x: u32| x.min(90), |x: u32| x.min(50), \"A lower limit.\");\n}\n";

/// The wrapper of the driver. Each compile of `shop` writes `at-<LEVEL>-<UNIT>-before`, waits
/// while `hold-<LEVEL>-<UNIT>-before` is there, runs the driver, then does the same with
/// `after`. `<LEVEL>` is `none` for a compile with no level of the driver.
const WRAPPER: &str = r#"#!/bin/sh
case " $* " in *" --crate-name shop "*) ;; *) exec "$DRIVER" "$@" ;; esac
case " $* " in *" --test "*) unit=test ;; *) unit=lib ;; esac
name="${SEMILLA_MIR_LEVEL:-none}-$unit"
touch "$GATE/at-$name-before"
while [ -e "$GATE/hold-$name-before" ]; do sleep 0.05; done
"$DRIVER" "$@"
code=$?
touch "$GATE/at-$name-after"
while [ -e "$GATE/hold-$name-after" ]; do sleep 0.05; done
exit $code
"#;

/// The gate folder and the wrapper of a test. The drop removes each hold file, so no compile
/// waits after the test (the drop of the test folder waits for the worker).
struct Gate {
    folder: PathBuf,
    wrapper: PathBuf,
}

impl Gate {
    /// The wrapper in `dir`. The build clears the environment, so the wrapper has the paths in
    /// its text.
    fn new(dir: &Path) -> Gate {
        let folder = dir.join("gate");
        std::fs::create_dir_all(&folder).unwrap();
        let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/semilla-mir-driver");
        let text = WRAPPER.replacen(
            "#!/bin/sh\n",
            &format!(
                "#!/bin/sh\nGATE='{}'\nDRIVER='{}'\n",
                folder.display(),
                driver.canonicalize().unwrap().display()
            ),
            1,
        );
        let wrapper = dir.join("driver.sh");
        std::fs::write(&wrapper, text).unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        Gate { folder, wrapper }
    }

    /// Puts a hold file for each name, and removes the marks of earlier compiles.
    fn hold(&self, names: &str) {
        for entry in std::fs::read_dir(&self.folder).unwrap().flatten() {
            if entry.file_name().to_string_lossy().starts_with("at-") {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
        for name in names.split_whitespace() {
            std::fs::write(self.folder.join(format!("hold-{name}")), "").unwrap();
        }
    }

    /// Removes the hold files of `open`, then waits until each compile of `reach` is at its
    /// gate.
    fn step(&self, open: &str, reach: &str) {
        for name in open.split_whitespace() {
            std::fs::remove_file(self.folder.join(format!("hold-{name}"))).unwrap();
        }
        let start = Instant::now();
        while !reach.split_whitespace().all(|name| self.folder.join(format!("at-{name}")).exists()) {
            assert!(start.elapsed() < Duration::from_secs(600), "no compile is at the gates {reach}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Runs `semilla` in the repository with the wrapper.
    fn run(&self, repo: &Path, args: &[&str]) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_semilla"))
            .current_dir(repo)
            .args(args)
            .env("SEMILLA_MIR_DRIVER", &self.wrapper)
            .env("SEMILLA_CACHE_DIR", repo.parent().unwrap().join("cache"))
            // The sandbox of the build hides the gate folder from the wrapper.
            .env("SEMILLA_NO_SANDBOX", "1")
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        (output.status.code().unwrap_or(-1), text)
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        for entry in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("hold-") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// The line of the fact `aN` in the output of `semilla status`.
fn fact(text: &str, name: &str) -> String {
    let start = format!("{name} ");
    text.lines()
        .find(|line| line.trim_start().split_once(' ').is_some_and(|(_, rest)| rest.starts_with(&start)))
        .unwrap_or_else(|| panic!("no line of {name}:\n{text}"))
        .trim()
        .to_string()
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(repo).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository whose commit has the limit 100, after a full step to the limit 90; the work tree
/// has the limit 50 and the intent file.
fn repo(dir: &Path, gate: &Gate) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(repo.join(".semilla/intent")).unwrap();
    std::fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(repo.join(".gitignore"), "/target\n/.semilla/\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), library(100)).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base"]);
    std::fs::write(repo.join("src/lib.rs"), library(90)).unwrap();
    let (code, out) = gate.run(&repo, &["step", "first"]);
    assert_eq!(code, 0, "{out}");
    std::fs::write(repo.join("src/lib.rs"), library(50)).unwrap();
    std::fs::write(repo.join(".semilla/intent/step.rs"), INTENT).unwrap();
    repo
}

#[test]
fn a_waiting_fact_gets_its_result_when_its_record_is_written_while_the_build_runs() {
    let dir = common::TestDir::new();
    let gate = Gate::new(dir.path());
    let repo = repo(dir.path(), &gate);
    // The background check builds the records of the new tree (level `n0`: the library and its
    // test unit), then it builds the step with no level of the driver.
    gate.hold("n0-lib-before n0-test-before n0-lib-after n0-test-after none-lib-before");
    let (code, out) = gate.run(&repo, &["step", "limit", "--fast", "--intent", ".semilla/intent/step.rs"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("a2): waits for the front end;"), "{out}");
    // No unit has its front end record: each fact waits, and the session is not rejected.
    gate.step("", "n0-lib-before n0-test-before");
    let (_, status) = gate.run(&repo, &["status"]);
    for name in ["a1", "a2", "a3", "a4"] {
        assert!(fact(&status, name).starts_with('…'), "{status}");
    }
    assert!(status.contains("the front end record of 0 of 2 unit(s)"), "{status}");
    assert!(!status.contains("result: rejected"), "{status}");
    // Negative: a wait with no rejection ends at its time limit.
    let (code, status) = gate.run(&repo, &["status", "--wait", "2"]);
    assert_eq!(code, 0, "{status}");
    assert!(!status.contains("the wait ends"), "{status}");
    // Each unit has its front end record, and no compile ended: the facts that read only the
    // front end record have their result, the false fact rejects the session, and the pair of
    // code with a method name waits for the name record.
    gate.step("n0-lib-before n0-test-before", "n0-lib-after n0-test-after");
    let (_, status) = gate.run(&repo, &["status"]);
    assert!(fact(&status, "a1").starts_with("✓ a1 change: `shop::clamp`"), "{status}");
    assert!(fact(&status, "a2").starts_with("✗ a2 change: `shop::double`"), "{status}");
    assert!(fact(&status, "a3").contains("not placed"), "{status}");
    assert!(!fact(&status, "a3").contains("waits for the front end"), "{status}");
    assert!(fact(&status, "a4").starts_with('…'), "{status}");
    assert!(fact(&status, "a4").contains("it needs the name record of the compiler"), "{status}");
    assert!(
        status.contains("the front end record of 2 of 2 unit(s), the name record of 0 of 2 unit(s)"),
        "{status}"
    );
    assert!(status.contains("result: rejected"), "{status}");
    // The wait ends at the rejection, while the build still runs (a wait to the time limit
    // fails the test).
    let start = Instant::now();
    let (code, status) = gate.run(&repo, &["status", "--wait", "120"]);
    assert!(start.elapsed() < Duration::from_secs(60), "the wait did not end at the rejection");
    assert_eq!(code, 1, "{status}");
    assert!(status.starts_with("session: phase 2 runs in the background"), "{status}");
    assert!(status.contains("the wait ends: a fact of phase 1 rejects its step"), "{status}");
    // Each unit has its name record, and the background check still runs: the pair of code holds.
    gate.step("n0-lib-after n0-test-after", "none-lib-before");
    let (_, status) = gate.run(&repo, &["status"]);
    assert!(status.starts_with("session: phase 2 runs in the background"), "{status}");
    assert!(fact(&status, "a4").starts_with("✓ a4 same: rewrite"), "{status}");
    // The end of the check gives the same results.
    gate.step("none-lib-before", "");
    let start = Instant::now();
    let (code, status) = loop {
        let (code, status) = gate.run(&repo, &["status"]);
        if !status.starts_with("session: phase 2 runs") || start.elapsed() > Duration::from_secs(600) {
            break (code, status);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(code, 1, "{status}");
    assert!(status.starts_with("session: ready, rejected"), "{status}");
    assert!(fact(&status, "a1").starts_with('✓') && fact(&status, "a4").starts_with('✓'), "{status}");
    assert!(fact(&status, "a2").starts_with('✗'), "{status}");
}
