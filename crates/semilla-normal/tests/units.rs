//! [R112.2-9] The unit graph of cargo gives the units of a check build that get a record of the
//! driver: for each crate name, the count of the units of the graph is the count of the front
//! end records and of the record files that the build writes.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use semilla_normal::cargo::Configuration;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a file has a folder")).expect("the folder is made");
    std::fs::write(path, text).expect("the file is written");
}

/// Makes sure that the build of the workspace has a driver.
fn ensure_driver() {
    if semilla_normal::cargo::find_driver().is_ok() {
        return;
    }
    let status = Command::new("cargo")
        .args(["build", "-p", "semilla-mir"])
        .current_dir(semilla_host::toolchain::semilla_workspace())
        .status()
        .expect("cargo runs");
    assert!(status.success(), "cannot build the driver");
}

/// The count of the files of `out` with the end `suffix`, by crate name.
fn counts(out: &Path, suffix: &str) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(out).expect("the records folder").flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(suffix) {
            *found.entry(name.split('.').next().unwrap_or_default().to_string()).or_default() += 1;
        }
    }
    found
}

#[test]
fn the_unit_graph_of_cargo_gives_each_unit_that_gets_a_record() {
    ensure_driver();
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("semilla-normal-units");
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    write(
        &ws.join("Cargo.toml"),
        "[workspace]\nmembers = [\"core-part\", \"app\"]\nresolver = \"2\"\n",
    );
    write(
        &ws.join("core-part/Cargo.toml"),
        "[package]\nname = \"core-part\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n",
    );
    write(&ws.join("core-part/build.rs"), "fn main() {}\n");
    write(&ws.join("core-part/src/lib.rs"), "pub fn one() -> u32 { 1 }\n");
    write(
        &ws.join("core-part/tests/load.rs"),
        "#[test]\nfn loads() { assert_eq!(core_part::one(), 1); }\n",
    );
    write(&ws.join("core-part/benches/load.rs"), "fn main() {}\n");
    write(
        &ws.join("app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ncore-part = { path = \"../core-part\" }\n",
    );
    write(&ws.join("app/src/main.rs"), "fn main() { let _ = core_part::one(); }\n");
    let (out, target) = (root.join("records"), root.join("target"));
    let units = semilla_normal::cargo::units::record_units(&ws, &out, &target, &Configuration::DEV).expect("cargo gives the unit graph");
    // Cargo compiles nothing for the graph.
    assert!(counts(&out, ".jsonl").is_empty(), "{:?}", counts(&out, ".jsonl"));
    semilla_normal::run_cargo_check_delta_config(&ws, "n0", &out, &target, &Configuration::DEV).expect("the build passes");
    assert_eq!(
        units,
        BTreeMap::from([("app".to_string(), 2), ("core_part".to_string(), 2), ("load".to_string(), 2)]),
        "the library and its test build, the binary and its test build, the test target and the bench target; no build script"
    );
    assert_eq!(counts(&out, ".jsonl"), units, "the record files");
    assert_eq!(counts(&out, ".front.json"), units, "the front end records");
}
