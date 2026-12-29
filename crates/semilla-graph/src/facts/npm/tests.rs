//! The installation of packages, with a program that plays the script engine of npm.

use std::path::Path;

use serde_json::{Value, json};

use super::Npm;
use super::declarations::Declarations;
use super::manager::Installation;
use super::manifest::{Manifest, Settings};
use crate::facts::TypeScript;
use crate::facts::described::Checkout;
use crate::facts::packages::{Installer, Problem};
use crate::facts::program::Workplace;
use crate::facts::tests::fake::script;
use crate::facts::tests::trees::{tree, write};

/// A tree whose files are all new.
fn checkout(files: &[(&str, &str)]) -> Checkout {
    let read = |files| Checkout::read::<TypeScript>(tree(files).path()).unwrap();
    let mut new = read(files);
    new.compare(&read(&[]));
    new
}

/// The folder and the manager of each main installation.
fn main(tree: &Checkout) -> Vec<(&str, &str)> {
    let all = Installation::main(Path::new(""), tree);
    all.iter().map(|install| (install.folder, install.manager.name)).collect()
}

const ONE: &str = r#"{ "dependencies": { "a": "1" } }"#;

#[test]
fn each_lock_file_has_its_package_manager() {
    let manager = |files: &[(&str, &str)]| {
        let tree = checkout(&[files, &[("package.json", ONE)]].concat());
        let all = Installation::main(Path::new(""), &tree);
        all[0].manager.arguments().collect::<Vec<_>>().join(" ")
    };
    assert!(manager(&[]).starts_with("install --ignore-scripts"));
    assert!(manager(&[("package-lock.json", "{}")]).starts_with("install --ignore-scripts"));
    assert!(manager(&[("pnpm-lock.yaml", "")]).starts_with("exec --yes --package pnpm@11"));
    assert!(manager(&[("yarn.lock", "# yarn lockfile v1")]).starts_with("exec --yes --package yarn@1"));
    assert!(manager(&[("yarn.lock", "__metadata:")]).starts_with("exec --yes --package @yarnpkg/cli-dist@4"));
}

/// A project can have some hundreds of examples, and each of them can be a project of its own.
#[test]
fn a_folder_with_a_lock_file_and_the_top_folder_have_an_installation() {
    let files = [
        ("package.json", ONE),
        ("yarn.lock", ""),
        ("web/package.json", ONE),
        ("web/package-lock.json", "{}"),
        ("web/part/package.json", ONE),
        ("none/package.json", "{}"),
        ("none/package-lock.json", "{}"),
    ];
    let mut tree = checkout(&files);
    assert_eq!(main(&tree), [("web", "npm"), ("", "yarn")], "the deepest folder is first");
    tree.changed.retain(|path| path.starts_with("web/part"));
    assert_eq!(main(&tree), [("web", "npm"), ("", "yarn")]);
    tree.changed.retain(|path| path.starts_with("none"));
    assert_eq!(main(&tree), [], "it has no packages");
    let two = checkout(&[("a/package.json", ONE), ("b/package.json", ONE)]);
    assert_eq!(main(&two), [("a", "npm"), ("b", "npm")], "no manifest is above them");
}

/// The part of a project has its packages after the main installation. An example has none.
#[test]
fn a_folder_with_no_packages_has_an_installation_of_its_own() {
    let files = [
        ("package.json", ONE),
        ("part/package.json", r#"{ "dependencies": { "a": "1", "kit": "workspace:*" } }"#),
        ("example/package.json", r#"{ "devDependencies": { "b": "1" } }"#),
        ("example/a.ts", ""),
    ];
    let mut tree = checkout(&files);
    let to = tempfile::tempdir().unwrap();
    write(&to.path().join("node_modules/a/package.json"), r#"{ "name": "a", "version": "1.0.0" }"#);
    let folders = |tree: &Checkout| {
        let all = Installation::others(to.path(), tree);
        all.iter().map(|install| install.folder.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(folders(&tree), ["example"]);
    tree.changed.retain(|path| !path.starts_with("example"));
    assert!(folders(&tree).is_empty(), "it has no changed file");
}

/// The files of a change set can name a script, a hook, a program, or a different server.
#[test]
fn an_installation_reads_only_names_and_versions() {
    let manifest = r#"{
        "name": "kit", "version": "1.0.0", "packageManager": "pnpm@1.0.0", "engines": { "pnpm": "3" },
        "scripts": { "preinstall": "touch a" }, "pnpm": { "pnpmfile": "a.cjs" }, "workspaces": ["parts/*"],
        "dependencies": {
            "a": "^1.0.0", "b": "npm:c@2 || 3", "part": "workspace:*", "near": "file:parts/near", "far": "file:../far",
            "d": "git+ssh://git@host/d.git", "e": "https://host/e.tgz", "f": "user/f", "g": "patch:g@1#a.patch"
        },
        "resolutions": { "a": "1.2.3", "x": "https://host/x.tgz" }
    }"#;
    let settings =
        "packages:\n- 'parts/*'\n# text\ncatalog:\n  a: 1\n\npnpmfile: a.cjs\nregistry: 'https://host'\n\"hooks\": a\n{ b: c }\noverrides:\n  a: 2\n";
    let tree = checkout(&[
        ("package.json", manifest),
        ("parts/near/package.json", "{}"),
        ("pnpm-lock.yaml", "lock"),
        ("pnpm-workspace.yaml", settings),
        (".npmrc", "node-options=--require ./a.cjs"),
        (".pnpmfile.cjs", ""),
        ("tsconfig.json", "{}"),
    ]);
    let to = tempfile::tempdir().unwrap();
    Installation::main(Path::new(""), &tree)[0].write(to.path()).unwrap();
    let text = |path: &str| std::fs::read_to_string(to.path().join(path)).unwrap();
    let written: Value = serde_json::from_str(&text("package.json")).unwrap();
    let expected = json!({
        "name": "kit", "version": "1.0.0", "workspaces": ["parts/*"],
        "dependencies": { "a": "^1.0.0", "b": "npm:c@2 || 3", "part": "workspace:*", "near": "file:parts/near" },
        "resolutions": { "a": "1.2.3" }
    });
    assert_eq!(written, expected);
    assert_eq!(
        text("pnpm-workspace.yaml"),
        "packages:\n- 'parts/*'\n# text\ncatalog:\n  a: 1\n\noverrides:\n  a: 2\n"
    );
    assert_eq!(text("pnpm-lock.yaml"), "lock");
    let mut names: Vec<_> = std::fs::read_dir(to.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["package.json", "parts", "pnpm-lock.yaml", "pnpm-workspace.yaml"]);
}

/// A line that is a part of a long value cannot start a setting.
#[test]
fn a_setting_with_a_different_form_is_not_there() {
    let kept = |text: &str| Settings(text).to_string();
    assert_eq!(kept("--- \npackages: [a,\npnpmfile: b\n]"), "packages: [a,\n");
    assert_eq!(kept(" pnpmfile: a\npackages:\n  - a"), "packages:\n  - a\n");
    assert_eq!(kept("? packages\n: a\n<<: *a\n'packages': a\n"), "");
}

/// A package with no types gets the package of the collection with the same first number.
#[test]
fn a_package_with_no_types_needs_its_declarations() {
    let tree = checkout(&[
        (
            "package.json",
            r#"{ "dependencies": { "own": "1", "with": "1", "old": "0", "@a/b": "4", "named": "1", "gone": "1" } }"#,
        ),
        ("a.js", "const fs = require('node:fs/promises')"),
    ]);
    let to = tempfile::tempdir().unwrap();
    let install = |name: &str, version: &str, rest: &str| {
        let text = format!(r#"{{ "name": "{name}", "version": "{version}"{rest} }}"#);
        write(&to.path().join("node_modules").join(name).join("package.json"), &text);
    };
    install("own", "1.0.0", r#", "types": "a.d.ts""#);
    install("with", "1.0.0", r#", "main": "lib/a.js""#);
    write(&to.path().join("node_modules/with/lib/a.d.ts"), "");
    install("old", "0.4.2", "");
    install("@a/b", "4.1.0", r#", "exports": { ".": "./a.js" }"#);
    install("named", "1.0.0", "");
    install("@types/named", "1.0.0", "");
    let manifest = |tree: &Checkout| Declarations::of(&[(to.path(), tree)]).manifest().map(|manifest| manifest.to_string());
    let written: Value = serde_json::from_str(&manifest(&tree).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({ "private": true, "optionalDependencies": { "@types/a__b": "4", "@types/node": "*", "@types/old": "0.4" } })
    );
    assert_eq!(manifest(&checkout(&[("a.js", "require('./fs')")])), None);
}

/// The script engine writes what it gets, and it plays an installation.
#[test]
fn the_packages_of_a_tree_have_names_with_their_versions() {
    let folder = tempfile::tempdir().unwrap();
    script(
        &folder.path().join("bin/node"),
        "#!/bin/sh\n[ \"$2\" = --version ] && echo 11 && exit\n[ -e fail ] && echo the cause >&2 && exit 1\n\
         mkdir -p node_modules/a node_modules/.pnpm/b@2/node_modules/@c/b\n\
         echo '{ \"name\": \"a\", \"version\": \"1.0.0\", \"types\": \"a.d.ts\" }' > node_modules/a/package.json\n\
         echo '{ \"name\": \"@c/b\", \"version\": \"2.0.0\" }' > node_modules/.pnpm/b@2/node_modules/@c/b/package.json\n\
         echo \"$2 $HOME $npm_config_cache\" > node_modules/run\n",
    );
    script(&folder.path().join("bin/npm"), "");
    let npm = Npm::search(Some(folder.path().join("bin/npm").as_os_str()), "".as_ref()).unwrap();
    assert_eq!(npm.version(), "npm 11");

    let place = Workplace::create(&folder.path().join("work")).unwrap();
    let tree = checkout(&[("package.json", ONE), ("a.ts", ""), ("web/package.json", ONE), ("web/yarn.lock", "")]);
    write(&place.new.join("web/fail"), "");
    let lines = std::cell::RefCell::new(Vec::new());
    let progress = |line: &str| lines.borrow_mut().push(line.to_string());
    let problems = npm.install(&place, &[(&place.new, &tree)], &progress).unwrap();
    let text = "npm did not get the packages of `web`.".to_string();
    assert_eq!(problems, [Problem { text, stays: false }]);
    let lines = lines.into_inner();
    assert_eq!(lines[0], "yarn gets the packages of `web`");
    assert!(
        lines[1].starts_with("no packages of `web`: yarn failed") && lines[1].ends_with("the cause"),
        "{lines:?}"
    );
    assert_eq!(lines[2..], ["npm gets the packages"]);

    let run = std::fs::read_to_string(place.new.join("node_modules/run")).unwrap();
    let expected = format!("install {} {}\n", place.temporary.display(), place.downloads.join("npm").display());
    assert_eq!(run, expected);
    let packages = Npm::packages(&place, &place.new, &tree);
    let path = |path: &str| packages.path(&place.new.join("node_modules").join(path));
    assert_eq!(path("a/a.d.ts").unwrap(), "/packages/a@1.0.0/a.d.ts");
    assert_eq!(path(".pnpm/b@2/node_modules/@c/b/x.js").unwrap(), "/packages/@c/b@2.0.0/x.js");
    assert_eq!(
        Manifest::installed(&place.new, "src/part", "a").unwrap().0,
        place.new.join("node_modules/a")
    );
}
