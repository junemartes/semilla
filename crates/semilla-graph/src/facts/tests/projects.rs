//! The description of a project that Semilla writes for a language server.

use serde_json::{Value, json};

use super::trees::tree;
use crate::facts::described::{Checkout, Described, Project};
use crate::facts::{Python, TypeScript};

fn projects<T: Described>(files: &[(&str, &str)]) -> Vec<Project> {
    let folder = tree(files);
    T::projects(folder.path(), &Checkout::read::<T>(folder.path()).unwrap())
}

impl Project {
    /// The text of one file of the description.
    fn text(&self, path: &str) -> &str {
        &self.config.iter().find(|(known, _)| known == path).unwrap().1
    }

    fn json(&self, path: &str) -> Value {
        serde_json::from_str(self.text(path)).unwrap()
    }

    fn paths(&self, path: &str) -> Value {
        self.json(path)["compilerOptions"]["paths"].clone()
    }
}

/// The description takes only the aliases of the project. An option such as `plugins` can name a
/// program.
#[test]
fn a_folder_with_aliases_is_a_project() {
    let web = r#"{
        // The aliases of the page.
        "extends": "../base.json",
        "compilerOptions": { "plugins": [{ "name": "a" }], "paths": { "@/*": ["./src/*"], }, },
    }"#;
    let all = projects::<TypeScript>(&[
        (
            "tsconfig.json",
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["lib/*"], "~": ["lib/a.ts"] } } }"#,
        ),
        ("web/tsconfig.app.json", web),
        ("web/src/a.ts", ""),
        ("lib/a.ts", ""),
        ("lib/a.txt", ""),
        ("bad/tsconfig.json", "{"),
    ]);
    let [project] = all.as_slice() else {
        panic!("one server knows all the projects");
    };
    assert_eq!(project.files, ["lib/a.ts", "web/src/a.ts"]);
    let top = project.json("tsconfig.json");
    assert_eq!(
        (&top["files"], &top["references"]),
        (&json!(["./lib/a.ts"]), &json!([{ "path": "./web" }]))
    );
    assert_eq!(
        project.paths("tsconfig.json"),
        json!({ "*": ["./*"], "@/*": ["./lib/*"], "~": ["./lib/a.ts"] })
    );
    let web = project.json("web/tsconfig.json");
    assert_eq!(
        (&web["files"], &web["references"]),
        (&json!(["./src/a.ts"]), &json!([{ "path": "./.." }]))
    );
    assert_eq!(web["compilerOptions"]["plugins"], Value::Null);
    assert_eq!(
        project.paths("web/tsconfig.json"),
        json!({ "*": ["./../*"], "@/*": ["./src/*"], "~": ["./../lib/a.ts"] })
    );
}

/// The tree has no output of a build, so a package of the tree leads to its sources.
#[test]
fn a_package_of_the_tree_leads_to_its_sources() {
    let one = r#"{ "name": "@kit/one", "exports": { ".": { "types": "./dist/index.d.ts" }, "./part": "./dist/part.mjs" } }"#;
    let all = projects::<TypeScript>(&[
        ("packages/one/package.json", one),
        ("packages/one/src/index.ts", ""),
        ("packages/two/package.json", r#"{ "name": "two", "main": "lib/two.js" }"#),
        ("a/package.json", r#"{ "name": "same" }"#),
        ("b/package.json", r#"{ "name": "same" }"#),
    ]);
    let paths = all[0].paths("tsconfig.json");
    let first = |name: &str| paths[name][0].clone();
    assert_eq!(first("@kit/one"), "./packages/one/src/index");
    assert_eq!(first("@kit/one/part"), "./packages/one/src/part");
    assert_eq!(first("@kit/one/*"), "./packages/one/src/*");
    assert_eq!(
        paths["two"],
        json!([
            "./packages/two/src/index",
            "./packages/two/src/two",
            "./packages/two/lib/two.js",
            "./packages/two/index"
        ])
    );
    assert_eq!(paths["same"], Value::Null, "two packages have this name");
}

/// The declaration of a module is a script with no import. It would take the place of the sources
/// that an alias gives.
#[test]
fn a_declaration_does_not_hide_the_sources() {
    let module = "declare module 'kit' {\n    export const a: number\n}\n";
    let import = format!("import 'b'\n{module}");
    let all = projects::<TypeScript>(&[
        ("kit/package.json", r#"{ "name": "kit" }"#),
        ("a.d.ts", module),
        ("b.d.ts", &import),
        ("c.d.ts", "declare module 'other' {}\n"),
    ]);
    assert_eq!(all[0].json("tsconfig.json")["files"], json!(["./b.d.ts", "./c.d.ts"]));
}

/// The options of a description of Python, by their names.
fn options(project: &Project) -> Vec<(&str, Value)> {
    let lines = project.text("ty.toml").lines().filter_map(|line| line.split_once(" = "));
    lines.map(|(name, value)| (name, serde_json::from_str(value).unwrap())).collect()
}

fn option(project: &Project, name: &str) -> Value {
    options(project).into_iter().find(|(known, _)| *known == name).unwrap().1
}

/// The environment has no package, so the answers do not depend on this computer.
#[test]
fn the_import_roots_of_python() {
    let all = projects::<Python>(&[
        ("app/__init__.py", ""),
        ("app/part/__init__.py", ""),
        ("app/part/a.py", ""),
        ("libs/kit/src/kit/__init__.py", ""),
        ("libs/kit/src/one.py", ""),
        ("tests/json/__init__.py", ""),
        ("run.py", ""),
        ("pyproject.toml", "[tool.ty.environment]\nroot = [\"other\"]\n"),
    ]);
    let [project] = all.as_slice() else {
        panic!("no two roots have a package with one name");
    };
    assert_eq!(option(project, "root"), json!([".", "libs/kit/src"]), "`json` is a standard module");
    let environment = option(project, "python");
    assert!(
        environment.as_str().unwrap().ends_with(".environment"),
        "a folder beside the tree: {environment}"
    );
    assert_eq!(option(project, "python-platform"), "all");
    assert_eq!(option(project, "exclude"), json!([]));
}

/// A module at the top can have a relative import when the top folder is a package.
#[test]
fn the_top_folder_can_be_a_package_of_python() {
    let all = projects::<Python>(&[("__init__.py", ""), ("a.py", ""), ("part/__init__.py", ""), ("src/kit/__init__.py", "")]);
    let root = |file: &str| option(all.iter().find(|project| project.files.iter().any(|path| path == file)).unwrap(), "root");
    assert_eq!(all.len(), 2);
    assert_eq!(root("a.py"), json!(["..", ".", "src"]));
    assert_eq!(root("part/__init__.py"), json!(["..", ".", "src"]));
    assert_eq!(root("src/kit/__init__.py"), json!([".", "src"]));
}

/// Two members of a workspace have the package `tests`. The file of one of them reads its own one.
#[test]
fn two_packages_with_one_name_are_two_projects() {
    let all = projects::<Python>(&[
        ("a/tests/__init__.py", ""),
        ("b/tests/__init__.py", ""),
        ("b/tests/one.py", ""),
        ("run.py", ""),
    ]);
    let found = |file: &str| all.iter().find(|project| project.files.iter().any(|path| path == file)).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(option(found("b/tests/one.py"), "root"), json!(["b", ".", "a"]));
    assert_eq!(option(found("b/tests/one.py"), "exclude"), json!(["a/tests"]));
    assert_eq!(option(found("a/tests/__init__.py"), "exclude"), json!(["b/tests"]));
    assert_eq!(option(found("run.py"), "exclude"), json!([]));
}
