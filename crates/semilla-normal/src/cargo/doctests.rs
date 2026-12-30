//! [R123-12] The doc test record of a tree: after the check build, rustdoc lists the doc tests of
//! each library of the workspace, with no build and no run of a doc test.
//!
//! [R123-16] The record of a library is the list of the doc tests that `cargo test --doc` runs
//! in the checked configuration. Cargo gives the doc test unit of each library and its
//! features: the unit graph of `cargo test --doc` (with the configuration of the check build;
//! no build). Cargo resolves the features of a doc test unit with the dev-dependencies, as for
//! the check build of each target, and `cargo doc` resolves them without the
//! dev-dependencies. So the doc run selects each library of the unit graph and gives it the
//! features of its doc test unit: `cargo doc --no-deps --lib -p ID … --no-default-features
//! --features NAME/FEATURE,…` (the package names come from `cargo metadata`), with the rustdoc
//! flags `-Zunstable-options --output-format=doctest` (cargo adds them to the rustdoc flags of
//! the tree). Cargo gives rustdoc the `cfg` values and the `--extern` flags of each library.
//! The command runs in the sandbox of the check build, in its target folder, with its
//! environment: each unit of the check is fresh, so cargo compiles no code again. A doc unit has
//! no output file, so cargo runs rustdoc for each library in each run. Rustdoc sets `cfg(doc)`
//! and `cfg(doctest)` in this mode as in `cargo test --doc`, and cargo gives rustdoc no flag of
//! the profile in the two commands, so the profile does not change the list.
//!
//! Rustdoc prints one JSON object for each library (`format_version` 2). The file of a doc test
//! is in the folder of the package of its library, so the record of a library is the object
//! whose doc tests are in the folder of its package. The record of the library goes next to
//! the record file of each check unit of the library (`k.lib.1a2b.jsonl` has
//! `k.lib.1a2b.doctests.json`): `cargo test --doc` has one doc test unit for a library, also
//! when the check build compiles the library in two units. A unit with no doc test unit in
//! the unit graph (a binary, or a library with `doctest = false`) gets the empty list: cargo
//! runs no doc test of it. A library that rustdoc does not list, or that rustdoc lists with
//! other features than its doc test unit, gets a gap record with the cause.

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

/// The record of a library with no doc test.
const EMPTY: &str = r#"{"format_version":2,"doctests":[]}"#;

/// [R123-16] The doc test units of `cargo test --doc` in its unit graph: the package ID, the
/// target name, and the features of each unit.
struct TestUnits(Vec<(String, String, Vec<String>)>);

impl TestUnits {
    /// The units of mode `doctest` in the unit graph (the output of `--unit-graph`).
    fn of(graph: &str) -> TestUnits {
        let graph: serde_json::Value = serde_json::from_str(graph).unwrap_or_default();
        TestUnits(
            graph["units"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|unit| unit["mode"] == "doctest")
                .filter_map(|unit| {
                    let features = unit["features"]
                        .as_array()?
                        .iter()
                        .filter_map(|f| f.as_str().map(str::to_string))
                        .collect();
                    Some((
                        unit["pkg_id"].as_str()?.to_string(),
                        unit["target"]["name"].as_str()?.to_string(),
                        features,
                    ))
                })
                .collect(),
        )
    }

    /// The doc test unit of a library, by its package and its target name.
    fn unit(&self, package: &str, target: &str) -> Option<&[String]> {
        self.0
            .iter()
            .find(|(id, name, _)| id == package && name == target)
            .map(|(_, _, features)| features.as_slice())
    }

    /// The cargo arguments of the doc run: each package of a unit, and the features of each
    /// unit with the name of its package (`names`: the package names by package ID).
    fn doc_args(&self, names: &BTreeMap<String, String>) -> Vec<String> {
        let features: Vec<String> = self
            .0
            .iter()
            .filter_map(|(id, _, features)| Some((names.get(id)?, features)))
            .flat_map(|(name, features)| features.iter().map(move |feature| format!("{name}/{feature}")))
            .collect();
        let packages = self.0.iter().flat_map(|(id, _, _)| ["-p".to_string(), id.clone()]);
        let features = (!features.is_empty()).then(|| ["--features".to_string(), features.join(",")]);
        std::iter::once("--no-default-features".to_string())
            .chain(packages)
            .chain(features.into_iter().flatten())
            .collect()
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
        let records = self.records(&libraries, &workspace);
        // [R91.5-1] With the timing lines on, the time of the commands of the record.
        if std::env::var_os("SEMILLA_TIMING").is_some() {
            eprintln!("timing: the doc test record of rustdoc: {:.2} s", started.elapsed().as_secs_f64());
        }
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

    /// [R123-16] The record of each library of the check: the doc test units of cargo, the
    /// package names, and the run of rustdoc with the features of each doc test unit.
    fn records(&self, libraries: &Libraries, workspace: &Path) -> BTreeMap<Key, Result<String, String>> {
        let mut graph = vec!["test", "--doc", "--workspace", "--unit-graph", "-Zunstable-options"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        graph.extend(self.run.config.cargo_args());
        let doc = |units: &TestUnits| -> Result<String, String> {
            if units.0.is_empty() {
                return Ok(String::new());
            }
            let metadata = super::cargo_metadata(self.run.workspace).map_err(|error| format!("{error:#}"))?;
            let mut args = ["doc", "--no-deps", "--lib", "--message-format=json", "--config", RUSTDOC_FLAGS]
                .map(str::to_string)
                .to_vec();
            args.extend(self.run.config.release.then(|| "--release".to_string()));
            args.extend(units.doc_args(&super::target_units(&metadata).0));
            self.cargo(&args, false)
        };
        // [R123-18] Code under `cfg(doctest)` can use a dev-dependency, and `cargo doc` gives
        // rustdoc no dev-dependency: when the doc run fails, `cargo test --doc` lists the doc
        // tests. It has the dev-dependencies and compiles each unit of the doc tests (the
        // `rlib` files), and each unit of its messages is a unit of the doc test units.
        let test_doc = || -> Result<String, String> {
            let mut args = ["test", "--doc", "--workspace", "--message-format=json", "--config", RUSTDOC_FLAGS]
                .map(str::to_string)
                .to_vec();
            args.extend(self.run.config.cargo_args());
            self.cargo(&args, true)
        };
        let run = self
            .cargo(&graph, false)
            .map(|graph| TestUnits::of(&graph))
            .and_then(|units| match doc(&units) {
                Ok(stdout) => Ok((units, stdout, true)),
                Err(cause) => test_doc()
                    .map(|stdout| (units, stdout, false))
                    .map_err(|second| format!("{cause}; then {second}")),
            });
        match run {
            Ok((units, stdout, doc)) => Self::split(libraries, &units, &Libraries::of(&stdout, workspace, doc), &stdout, workspace),
            Err(cause) => libraries.0.keys().map(|key| (key.clone(), Err(cause.clone()))).collect(),
        }
    }

    /// The output of rustdoc for each library of the check: the JSON object of its doc tests,
    /// or the cause of a gap. A unit with no doc test unit of cargo gets the empty list.
    fn split(check: &Libraries, units: &TestUnits, doc: &Libraries, stdout: &str, workspace: &Path) -> BTreeMap<Key, Result<String, String>> {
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
            .keys()
            .map(|key| {
                let documented = doc.0.iter().find(|(found, _)| found.0 == key.0 && found.1 == key.1);
                let result = match (units.unit(&key.0, &key.1), documented) {
                    (None, _) => Ok(EMPTY.to_string()),
                    (Some(_), None) => Err("rustdoc did not document the library".to_string()),
                    (Some(features), Some((_, documented))) if documented.features != features => Err(format!(
                        "rustdoc documented the library with the features [{}], and `cargo test --doc` tests it with [{}]",
                        documented.features.join(", "),
                        features.join(", ")
                    )),
                    (Some(_), Some(_)) if listed != placed.len() => Err("rustdoc listed a doc test outside the folder of each package".to_string()),
                    (Some(_), Some((found, _))) => Ok(placed.get(found).map_or_else(|| EMPTY.to_string(), |line| (*line).to_string())),
                };
                (key.clone(), result)
            })
            .collect()
    }

    /// The standard output of a cargo command in the sandbox and the environment of the check
    /// build, or the cause of an error. With `compile` true the command compiles units that the
    /// check build does not have (`cargo test --doc`): they get no driver, so they write no
    /// record into the records folder.
    fn cargo(&self, args: &[String], compile: bool) -> Result<String, String> {
        let driver = find_driver().map_err(|error| format!("{error:#}"))?;
        let root = toolchain_root().map_err(|error| format!("{error:#}"))?;
        let folders = check_build::Folders::create(self.run.out, self.run.target_dir).map_err(|error| format!("{error:#}"))?;
        let mut command = folders
            .sandbox(self.run.workspace, &root, &driver)
            .map_err(|error| format!("{error:#}"))?;
        command.args(args).args(["--quiet", "--offline"]);
        folders.environment(&mut command, self.run, &root, &driver, true);
        if compile {
            command.env_remove("RUSTC_WORKSPACE_WRAPPER");
        }
        let output = semilla_host::sandbox::run_and_stop(&mut command).map_err(|error| format!("cannot run cargo: {error}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(stdout)
        } else {
            let text = error_text(&stdout, &String::from_utf8_lossy(&output.stderr));
            Err(format!(
                "`cargo {}` failed: {}",
                args.first().map_or("", String::as_str),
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

    /// The unit graph of `cargo test --doc` with one doc test unit for each pair of a library
    /// and its features.
    fn graph(units: &[(&str, &str)]) -> TestUnits {
        let units: Vec<String> = units
            .iter()
            .map(|(name, features)| {
                format!(r#"{{"pkg_id":"path+file:///w/crates/{name}#0.1.0","target":{{"name":"{name}"}},"mode":"doctest","features":[{features}]}}"#)
            })
            .chain([r#"{"pkg_id":"path+file:///w/crates/a#0.1.0","target":{"name":"a"},"mode":"check","features":["y"]}"#.to_string()])
            .collect();
        TestUnits::of(&format!(r#"{{"version":1,"units":[{}]}}"#, units.join(",")))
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
        let doc = [message("a", "", ""), message("b", "", ""), tests.to_string(), EMPTY.to_string()].join("\n");
        let check = Libraries::of(&check, workspace, false);
        assert_eq!(
            check.0.values().map(|library| library.records.clone()).collect::<Vec<_>>(),
            [["a.lib.1a2b.jsonl"], ["b.lib.3c4d.jsonl"]]
        );
        let units = graph(&[("a", ""), ("b", "")]);
        let split = DocRun::split(&check, &units, &Libraries::of(&doc, workspace, true), &doc, workspace);
        let results: Vec<_> = split.values().cloned().collect();
        assert_eq!(results, [Ok(EMPTY.to_string()), Ok(tests.to_string())]);
        // Two units of one library with two feature sets: `cargo test --doc` has one doc test
        // unit for the library, and each check unit gets its list.
        let two = [
            message("b", r#""/t/debug/deps/libb-3c4d.rmeta""#, ""),
            message("b", r#""/t/debug/deps/libb-5e6f.rmeta""#, r#""x""#),
        ]
        .join("\n");
        let doc = [message("b", "", r#""x""#), tests.to_string()].join("\n");
        let split = DocRun::split(
            &Libraries::of(&two, workspace, false),
            &graph(&[("b", r#""x""#)]),
            &Libraries::of(&doc, workspace, true),
            &doc,
            workspace,
        );
        assert_eq!(
            split.values().cloned().collect::<Vec<_>>(),
            [Ok(tests.to_string()), Ok(tests.to_string())]
        );
        // A library with no doc test unit (`doctest = false`) gets the empty list.
        let split = DocRun::split(&check, &graph(&[("b", "")]), &Libraries::of(&doc, workspace, true), &doc, workspace);
        assert_eq!(split.values().next(), Some(&Ok(EMPTY.to_string())));
        // Negative: a library with other features than its doc test unit, and a library that
        // rustdoc does not list, get a gap.
        let doc = [message("b", "", r#""x""#), tests.to_string()].join("\n");
        let split = DocRun::split(&check, &units, &Libraries::of(&doc, workspace, true), &doc, workspace);
        let results: Vec<_> = split.values().cloned().collect();
        assert_eq!(
            results,
            [
                Err("rustdoc did not document the library".to_string()),
                Err("rustdoc documented the library with the features [x], and `cargo test --doc` tests it with []".to_string())
            ]
        );
    }

    #[test]
    fn the_doc_run_gives_each_library_the_features_of_its_doc_test_unit() {
        let names: BTreeMap<String, String> = [("a", "tank"), ("b", "probe")]
            .map(|(id, name)| (format!("path+file:///w/crates/{id}#0.1.0"), name.to_string()))
            .into();
        let args = graph(&[("a", r#""default","gauge""#), ("b", "")]).doc_args(&names);
        assert_eq!(
            args,
            [
                "--no-default-features",
                "-p",
                "path+file:///w/crates/a#0.1.0",
                "-p",
                "path+file:///w/crates/b#0.1.0",
                "--features",
                "tank/default,tank/gauge"
            ]
        );
        // Negative: no feature gives no `--features` argument.
        assert!(!graph(&[("b", "")]).doc_args(&names).contains(&"--features".to_string()));
    }
}
