//! [R123-12] The doc test record of a tree: after the check build, rustdoc lists the doc tests of
//! each library of the workspace, with no build and no run of a doc test.
//!
//! The command is `cargo doc --workspace --no-deps --lib` with the configuration of the check
//! build and the rustdoc flags `-Zunstable-options --output-format=doctest` (cargo adds them to
//! the rustdoc flags of the tree). Cargo gives rustdoc the features, the `cfg` values, and the
//! `--extern` flags of each library, as it does for `cargo test --doc`. The command runs in the
//! sandbox of the check build, in its target folder, with its environment: each unit of the
//! check is fresh, so cargo compiles no code again. A doc unit has no output file, so cargo
//! runs rustdoc for each library in each run.
//!
//! Rustdoc prints one JSON object for each library (`format_version` 2). The file of a doc test
//! is in the folder of the package of its library, so the record of a library is the object
//! whose doc tests are in the folder of its package. The record of the library goes next to
//! the record file of its check unit (`k.lib.1a2b.jsonl` has `k.lib.1a2b.doctests.json`). A
//! library that rustdoc does not list, or that rustdoc lists with other features than the check
//! build, gets a gap record with the cause.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{CheckRun, check_build, error_text, find_driver, toolchain_root, unit_files};

/// The rustdoc flags of the doc test list, as a cargo configuration value.
const RUSTDOC_FLAGS: &str = r#"build.rustdocflags=["-Zunstable-options","--output-format=doctest"]"#;

/// [R123-12] The name of the doc test record of the record file of a unit (`k.lib.1a2b.jsonl`
/// has `k.lib.1a2b.doctests.json`).
#[must_use]
pub fn doctests_file(unit: &str) -> String {
    format!("{}.doctests.json", unit.strip_suffix(".jsonl").unwrap_or(unit))
}

/// One library of a member package in the messages of cargo.
#[derive(Debug, Default)]
struct Library {
    /// The folder of the package.
    folder: PathBuf,
    /// The features of the unit.
    features: Vec<String>,
    /// The record files of the check unit.
    records: Vec<String>,
}

/// The key of a library unit: the package, the target name, the features, and the record files.
/// A build can compile one library in two units (two feature sets, or a unit for the host):
/// each one has its own record file.
type Key = (String, String, Vec<String>, Vec<String>);

/// The libraries of the member packages in the messages of one cargo command, by their key.
struct Libraries(BTreeMap<Key, Library>);

impl Libraries {
    /// The library units of the members in the messages: each unit of the check build
    /// (`doc` false), or each doc unit of the doc run (`doc` true). A doc unit has no file of a
    /// compile: each file name of its message is in a `doc` folder.
    fn of(stdout: &str, workspace: &Path, doc: bool) -> Libraries {
        Libraries(
            stdout
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok().map(|message| (line, message)))
                .filter(|(_, message)| message["reason"] == "compiler-artifact" && message["profile"]["test"] != true)
                .filter_map(|(line, message)| Self::library(line, &message, workspace, doc))
                .collect(),
        )
    }

    /// The library of one message, or `None` for another unit.
    fn library(line: &str, message: &serde_json::Value, workspace: &Path, doc: bool) -> Option<(Key, Library)> {
        let target = &message["target"];
        let folder = Path::new(message["manifest_path"].as_str()?).parent()?.to_path_buf();
        let files: Vec<&str> = message["filenames"].as_array()?.iter().filter_map(serde_json::Value::as_str).collect();
        let doc_unit = files
            .iter()
            .all(|file| Path::new(file).components().any(|part| part.as_os_str() == "doc"));
        if !folder.starts_with(workspace) || doc_unit != doc {
            return None;
        }
        let features: Vec<String> = message["features"]
            .as_array()?
            .iter()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect();
        let records: Vec<String> = unit_files(line).into_iter().collect();
        let key = (
            message["package_id"].as_str()?.to_string(),
            target["name"].as_str()?.to_string(),
            features.clone(),
            records.clone(),
        );
        Some((key, Library { folder, features, records }))
    }

    /// The key of the library whose package folder holds a file (the deepest folder).
    fn holder(&self, file: &Path) -> Option<&Key> {
        self.0
            .iter()
            .filter(|(_, library)| file.starts_with(&library.folder))
            .max_by_key(|(_, library)| library.folder.components().count())
            .map(|(key, _)| key)
    }
}

/// The doc test run of one tree after its check build.
pub(super) struct DocRun<'a> {
    pub(super) run: CheckRun<'a>,
    /// The messages of the check build.
    pub(super) check: &'a str,
}

impl DocRun<'_> {
    /// Runs rustdoc and writes the record of each library of the check build. An error of the
    /// run is no error of the check: each library gets a gap record with the cause.
    pub(super) fn record(&self) -> std::io::Result<()> {
        let workspace = std::fs::canonicalize(self.run.workspace).unwrap_or_else(|_| self.run.workspace.to_path_buf());
        let libraries = Libraries::of(self.check, &workspace, false);
        let started = std::time::Instant::now();
        let output = self.rustdoc();
        // [R91.5-1] With the timing lines on, the time of the run of rustdoc.
        if std::env::var_os("SEMILLA_TIMING").is_some() {
            eprintln!("timing: the doc test record of rustdoc: {:.2} s", started.elapsed().as_secs_f64());
        }
        let records = match output {
            Ok(stdout) => Self::split(&libraries, &Libraries::of(&stdout, &workspace, true), &stdout, &workspace),
            Err(cause) => libraries.0.keys().map(|key| (key.clone(), Err(cause.clone()))).collect(),
        };
        libraries.0.iter().try_for_each(|(key, library)| {
            let text = match records.get(key) {
                Some(Ok(output)) => output.clone(),
                Some(Err(cause)) => serde_json::json!({ "gap": cause }).to_string(),
                None => serde_json::json!({ "gap": "rustdoc did not document the library" }).to_string(),
            };
            library
                .records
                .iter()
                .try_for_each(|name| std::fs::write(self.run.out.join(doctests_file(name)), &text))
        })
    }

    /// The output of rustdoc for each library of the check: the JSON object of its doc tests,
    /// or the cause of a gap.
    fn split(check: &Libraries, doc: &Libraries, stdout: &str, workspace: &Path) -> BTreeMap<Key, Result<String, String>> {
        let outputs: Vec<&str> = stdout.lines().filter(|line| line.starts_with("{\"format_version\"")).collect();
        let first_file = |line: &str| -> Option<PathBuf> {
            let value = serde_json::from_str::<serde_json::Value>(line).ok()?;
            Some(workspace.join(value["doctests"].get(0)?["file"].as_str()?))
        };
        let placed: BTreeMap<&Key, &str> = outputs
            .iter()
            .filter_map(|line| first_file(line).map(|file| (doc.holder(&file), *line)))
            .filter_map(|(key, line)| Some((key?, line)))
            .collect();
        let listed = outputs.iter().filter(|line| first_file(line).is_some()).count();
        check
            .0
            .iter()
            .map(|(key, library)| {
                let documented = doc.0.iter().find(|(found, _)| found.0 == key.0 && found.1 == key.1);
                let result = match documented {
                    None => Err("rustdoc did not document the library".to_string()),
                    Some((_, documented)) if documented.features != library.features => Err(format!(
                        "rustdoc documented the library with the features [{}], and the check build compiled it with [{}]",
                        documented.features.join(", "),
                        library.features.join(", ")
                    )),
                    Some(_) if listed != placed.len() => Err("rustdoc listed a doc test outside the folder of each package".to_string()),
                    Some((found, _)) => Ok(placed
                        .get(found)
                        .map_or_else(|| r#"{"format_version":2,"doctests":[]}"#.to_string(), |line| (*line).to_string())),
                };
                (key.clone(), result)
            })
            .collect()
    }

    /// The messages of the cargo command of the doc tests, or the cause of an error.
    fn rustdoc(&self) -> Result<String, String> {
        let driver = find_driver().map_err(|error| format!("{error:#}"))?;
        let root = toolchain_root().map_err(|error| format!("{error:#}"))?;
        let folders = check_build::Folders::create(self.run.out, self.run.target_dir).map_err(|error| format!("{error:#}"))?;
        let mut command = folders
            .sandbox(self.run.workspace, &root, &driver)
            .map_err(|error| format!("{error:#}"))?;
        command.args([
            "doc",
            "--workspace",
            "--no-deps",
            "--lib",
            "--quiet",
            "--offline",
            "--message-format=json",
            "--config",
            RUSTDOC_FLAGS,
        ]);
        command.args(self.run.config.cargo_args());
        folders.environment(&mut command, self.run, &root, &driver, true);
        let output = crate::sandbox::run_and_stop(&mut command).map_err(|error| format!("cannot run cargo: {error}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(stdout)
        } else {
            let text = error_text(&stdout, &String::from_utf8_lossy(&output.stderr));
            Err(format!(
                "`cargo doc` failed: {}",
                text.lines().find(|line| !line.trim().is_empty()).unwrap_or("").trim()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message of cargo for one library unit.
    fn message(name: &str, file: &str, features: &str) -> String {
        format!(
            r#"{{"reason":"compiler-artifact","package_id":"path+file:///w/crates/{name}#0.1.0","manifest_path":"/w/crates/{name}/Cargo.toml","target":{{"kind":["lib"],"crate_types":["lib"],"name":"{name}"}},"profile":{{"test":false}},"features":[{features}],"filenames":[{file}]}}"#
        )
    }

    #[test]
    fn each_library_gets_the_output_of_rustdoc_whose_doc_tests_are_in_its_folder() {
        let workspace = Path::new("/w");
        let check = [
            message("a", r#""/t/debug/deps/liba-1a2b.rmeta""#, ""),
            message("b", r#""/t/debug/deps/libb-3c4d.rmeta""#, ""),
        ]
        .join("\n");
        let tests = r#"{"format_version":2,"doctests":[{"file":"crates/b/src/lib.rs","line":1}]}"#;
        let empty = r#"{"format_version":2,"doctests":[]}"#;
        let doc = [message("a", "", ""), message("b", "", ""), tests.to_string(), empty.to_string()].join("\n");
        let check = Libraries::of(&check, workspace, false);
        assert_eq!(
            check.0.values().map(|library| library.records.clone()).collect::<Vec<_>>(),
            [["a.lib.1a2b.jsonl"], ["b.lib.3c4d.jsonl"]]
        );
        let split = DocRun::split(&check, &Libraries::of(&doc, workspace, true), &doc, workspace);
        let results: Vec<_> = split.values().cloned().collect();
        assert_eq!(results, [Ok(empty.to_string()), Ok(tests.to_string())]);
        // Two units of one library with two feature sets: each one has its record, and the unit
        // whose features rustdoc did not document gets a gap.
        let two = [
            message("b", r#""/t/debug/deps/libb-3c4d.rmeta""#, ""),
            message("b", r#""/t/debug/deps/libb-5e6f.rmeta""#, r#""x""#),
        ]
        .join("\n");
        let doc = [message("b", "", ""), tests.to_string()].join("\n");
        let split = DocRun::split(
            &Libraries::of(&two, workspace, false),
            &Libraries::of(&doc, workspace, true),
            &doc,
            workspace,
        );
        assert_eq!(split.len(), 2);
        assert_eq!(split.values().filter(|result| result.is_err()).count(), 1);
        // Negative: a library with other features, and a library that rustdoc does not list,
        // get a gap.
        let doc = [message("b", "", r#""x""#), tests.to_string()].join("\n");
        let split = DocRun::split(&check, &Libraries::of(&doc, workspace, true), &doc, workspace);
        let results: Vec<_> = split.values().cloned().collect();
        assert_eq!(
            results,
            [
                Err("rustdoc did not document the library".to_string()),
                Err("rustdoc documented the library with the features [x], and the check build compiled it with []".to_string())
            ]
        );
    }
}
