//! [R112.2-9] The units of a check build that get a record of the driver, from the unit graph
//! of cargo (`--unit-graph`): the build plan of the run, with no compile.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::{CheckRun, Configuration, Mode, check_build, driver_fingerprint, find_driver, toolchain_root};

/// The count of the units of each crate name that the driver writes a record for in the check
/// build of a tree: the units of the packages of the workspace in the unit graph of cargo for
/// the same arguments as the build. A build script has no record (`unit_files`), so it has no
/// count.
pub type UnitCounts = BTreeMap<String, usize>;

/// The unit graph of the check build of `workspace` in a configuration, with the command, the
/// folders, and the sandbox of the build. Cargo compiles nothing.
///
/// # Errors
/// Returns an error when cargo cannot give the graph.
pub fn record_units(workspace: &Path, out: &Path, target_dir: &Path, config: &Configuration) -> Result<UnitCounts> {
    let driver = find_driver()?;
    let fingerprint = driver_fingerprint(&driver)?;
    let root = toolchain_root()?;
    let folders = check_build::Folders::create(out, target_dir)?;
    let mut command = folders.sandbox(workspace, &root, &driver)?;
    let run = CheckRun {
        workspace,
        level: "n0",
        out,
        target_dir,
        nonce: &fingerprint,
        mode: Mode::Plain,
        config,
        trait_table: false,
    };
    folders.command(&mut command, run, &root, &driver, true);
    command.args(["-Z", "unstable-options", "--unit-graph"]);
    let output = crate::sandbox::run_and_stop(&mut command).context("cannot run cargo")?;
    if !output.status.success() {
        bail!("cargo gives no unit graph: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    counts(&String::from_utf8_lossy(&output.stdout))
}

/// The target of a unit of the unit graph.
#[derive(serde::Deserialize)]
struct Target {
    kind: Vec<String>,
    name: String,
}

impl Target {
    /// The crate name of the target (`-` becomes `_`).
    fn crate_name(&self) -> String {
        self.name.replace('-', "_")
    }

    /// True for a target that a crate can depend on: a library or a proc-macro crate.
    fn is_library(&self) -> bool {
        self.kind.iter().any(|kind| matches!(kind.as_str(), "lib" | "rlib" | "proc-macro"))
    }
}

/// One dependency of a unit: the index of the unit that it names.
#[derive(serde::Deserialize)]
struct Dependency {
    index: usize,
}

/// One unit of the unit graph: its package, its target, and its dependencies.
#[derive(serde::Deserialize)]
struct Unit {
    pkg_id: String,
    target: Target,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

/// The unit graph of cargo: the units and the indexes of the root units.
#[derive(serde::Deserialize)]
struct Graph {
    units: Vec<Unit>,
    roots: Vec<usize>,
}

impl Graph {
    /// The graph of the text of cargo (a line of a warning can come before it).
    fn parse(text: &str) -> Result<Graph> {
        let start = text.find('{').unwrap_or_default();
        serde_json::from_str(&text[start..]).context("cargo gives no unit graph")
    }

    /// The packages of the root units: the packages of the workspace that the build selects.
    fn members(&self) -> BTreeSet<&str> {
        self.roots
            .iter()
            .filter_map(|index| self.units.get(*index))
            .map(|unit| unit.pkg_id.as_str())
            .collect()
    }
}

/// The counts of a unit graph text: each unit of a package of a root unit (the packages of the
/// workspace that the build selects), with no build script, by its crate name.
///
/// # Errors
/// Returns an error when the text is no unit graph.
pub fn counts(text: &str) -> Result<UnitCounts> {
    let graph = Graph::parse(text)?;
    let members = graph.members();
    let mut counts = UnitCounts::new();
    for unit in graph
        .units
        .iter()
        .filter(|unit| members.contains(unit.pkg_id.as_str()) && !unit.target.kind.iter().any(|kind| kind == "custom-build"))
    {
        *counts.entry(unit.target.crate_name()).or_default() += 1;
    }
    Ok(counts)
}

/// [R126-1] The crates that the second build of the old tree gives a new identity: each member
/// of `names`, and each library or proc-macro crate that the unit of such a member depends on
/// (also through another such crate, also a crate of the registry), by the unit graph of the
/// build. The second build compiles each of them again, and its crate hash is a fact of that
/// compile: the copy of a dependency of the first build has another hash, so the library of the
/// second build loads only the crates of the second build.
///
/// # Errors
/// Returns an error when the text is no unit graph.
pub fn renamed_closure(text: &str, names: &[String]) -> Result<Vec<String>> {
    let graph = Graph::parse(text)?;
    let members = graph.members();
    let library = |index: &usize| {
        graph
            .units
            .get(*index)
            .filter(|unit| unit.target.is_library())
            .map(|unit| unit.target.crate_name())
    };
    let member = |index: &usize| graph.units.get(*index).is_some_and(|unit| members.contains(unit.pkg_id.as_str()));
    let mut open: Vec<usize> = (0..graph.units.len())
        .filter(|index| member(index) && library(index).is_some_and(|name| names.contains(&name)))
        .collect();
    let mut seen: BTreeSet<usize> = open.iter().copied().collect();
    while let Some(index) = open.pop() {
        open.extend(
            graph.units[index]
                .dependencies
                .iter()
                .map(|dependency| dependency.index)
                .filter(|next| library(next).is_some() && seen.insert(*next)),
        );
    }
    let mut found: BTreeSet<String> = seen.iter().filter_map(library).collect();
    found.extend(names.iter().cloned());
    Ok(found.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit of the graph: its package, its target kinds, and its name.
    fn unit(package: &str, kind: &str, name: &str) -> serde_json::Value {
        serde_json::json!({"pkg_id": package, "target": {"kind": [kind], "name": name}, "mode": "check"})
    }

    #[test]
    fn the_units_with_a_record_are_the_units_of_the_selected_packages_with_no_build_script() {
        let graph = serde_json::json!({
            "version": 1,
            "units": [
                unit("path+file:///w/k#0.1.0", "lib", "my-k"),
                unit("path+file:///w/k#0.1.0", "lib", "my-k"),
                unit("path+file:///w/k#0.1.0", "test", "it"),
                unit("path+file:///w/k#0.1.0", "custom-build", "build-script-build"),
                unit("registry+https://x#dep@1.0.0", "lib", "dep"),
            ],
            "roots": [0, 1, 2],
        });
        let found = counts(&format!("warning: a line before the graph\n{graph}")).expect("a unit graph");
        assert_eq!(found, UnitCounts::from([("my_k".to_string(), 2), ("it".to_string(), 1)]));
        assert!(counts("no graph").is_err());
    }

    /// A unit of the graph with its dependencies (the indexes of other units).
    fn unit_with(package: &str, kind: &str, name: &str, dependencies: &[usize]) -> serde_json::Value {
        let mut found = unit(package, kind, name);
        found["dependencies"] = dependencies
            .iter()
            .map(|index| serde_json::json!({"index": index, "extern_crate_name": "x"}))
            .collect();
        found
    }

    #[test]
    fn the_second_build_renames_each_crate_of_the_workspace_that_a_renamed_member_depends_on() {
        let graph = serde_json::json!({
            "version": 1,
            "units": [
                unit_with("path+file:///w/k#0.1.0", "lib", "k", &[1, 3]),
                unit_with("path+file:///w/k_macros#0.1.0", "proc-macro", "k_macros", &[2, 4]),
                unit_with("path+file:///w/base#0.1.0", "lib", "my-base", &[]),
                unit_with("registry+https://x#dep@1.0.0", "lib", "dep", &[]),
                unit_with("path+file:///w/k_macros#0.1.0", "custom-build", "build-script-build", &[]),
                unit_with("path+file:///w/user#0.1.0", "lib", "user", &[0]),
                unit_with("path+file:///w/alone#0.1.0", "lib", "alone", &[]),
            ],
            "roots": [0, 1, 2, 5, 6],
        });
        let text = graph.to_string();
        let names = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<String>>();
        // The proc-macro crate, the library below it, and the crate of the registry; no build
        // script, and no member that depends on the renamed member.
        assert_eq!(
            renamed_closure(&text, &names(&["k"])).expect("a unit graph"),
            names(&["dep", "k", "k_macros", "my_base"])
        );
        assert_eq!(renamed_closure(&text, &names(&["alone"])).expect("a unit graph"), names(&["alone"]));
        assert_eq!(renamed_closure(&text, &[]).expect("a unit graph"), Vec::<String>::new());
        assert!(renamed_closure("no graph", &names(&["k"])).is_err());
    }
}
