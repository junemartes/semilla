//! The full collector. The tests with the real rust-analyzer do nothing when it is missing.

use std::path::{Path, PathBuf};

use semilla_normal::sandbox;

use super::fake::Fake;
use super::trees::tree;
use crate::facts::{FactSource, Facts, Home, Program, ValueType};

const MANIFEST: &str = "[package]\nname = \"app\"\nedition = \"2024\"\n";

/// Two trees and a work folder.
struct Project {
    old: tempfile::TempDir,
    new: tempfile::TempDir,
    work: tempfile::TempDir,
}

impl Project {
    fn new(old: &[(&str, &str)], new: &[(&str, &str)]) -> Project {
        Project {
            old: tree(old),
            new: tree(new),
            work: tempfile::tempdir().unwrap(),
        }
    }

    /// Collects the facts with the real program.
    fn collect(&self, project_code: bool) -> Option<Facts> {
        let source = FactSource {
            program: Program::find().ok()?,
            old: self.old.path().to_path_buf(),
            new: self.new.path().to_path_buf(),
            old_files: ["src/lib.rs".to_string()].into(),
            project_code,
            work: self.work.path().to_path_buf(),
        };
        Some(source.collect(|_| {}).unwrap())
    }
}

/// The text and the type of each value.
fn values<'a>(text: &'a str, values: &'a [ValueType]) -> Vec<(&'a str, &'a str)> {
    let part = |value: &ValueType| &text[value.start as usize..value.end as usize];
    values.iter().map(|value| (part(value), value.text.as_str())).collect()
}

/// The facts have the names, the types of the values of the two trees, and the library items.
#[test]
fn the_facts_of_a_small_project() {
    let old = "pub fn title(name: &String) -> &str {\n    name.trim()\n}\n";
    let new = "pub fn title(name: &String) -> &str {\n    name.as_str()\n}\n";
    let project = Project::new(
        &[("Cargo.toml", MANIFEST), ("src/lib.rs", old)],
        &[("Cargo.toml", MANIFEST), ("src/lib.rs", new)],
    );
    let Some(facts) = project.collect(true) else {
        return;
    };
    assert_eq!(
        values(old, &facts.old_values["src/lib.rs"]),
        [("name", "&String"), ("name.trim()", "&str")]
    );
    assert_eq!(
        values(new, &facts.new_values["src/lib.rs"]),
        [("name", "&String"), ("name.as_str()", "&str")]
    );

    let file = &facts.files["src/lib.rs"];
    let names: Vec<_> = file
        .names
        .iter()
        .map(|name| (name.line, name.first, name.last, name.definition))
        .collect();
    // The first one is the module: it has no text.
    let wanted = [
        (1, 0, 0, true),
        (1, 7, 12, true),
        (1, 13, 17, true),
        (1, 20, 26, false),
        (2, 4, 8, false),
        (2, 9, 15, false),
    ];
    assert_eq!(names, wanted);
    let local = file.locals.values().next().unwrap();
    assert_eq!(local.text, "name: &String");
    assert_eq!(local.types.iter().map(|home| home.name.as_str()).collect::<Vec<_>>(), ["String"]);

    let function = facts.symbols.iter().find(|symbol| symbol.id.ends_with("as_str().")).unwrap();
    let Home::At { place, name } = &function.home else {
        panic!("{function:?}");
    };
    assert_eq!(name, "as_str");
    assert!(Path::new(&place.path).is_absolute());
    assert!(function.signature.ends_with("fn as_str(&self) -> &str"), "{function:?}");
    let item = facts.library.items.iter().find(|item| item.name == "as_str").unwrap();
    assert_eq!((item.path.as_str(), item.lines[1]), (place.path.as_str(), place.line));
    assert_eq!(item.owner.as_ref().unwrap().header, "impl String");
    assert!(facts.library.items.iter().any(|item| item.name == "String" && item.kind == "STRUCT"));
    assert!(facts.library.files[&place.path].text.contains("fn as_str"));
    assert_eq!(facts.limit, None);
}

/// A build script runs only with the permission of the caller.
#[test]
fn no_code_of_the_project_runs_without_the_permission() {
    let build = "fn main() {\n    std::fs::write(\"../target/build-script\", \"\").unwrap();\n}\n";
    let files = [("Cargo.toml", MANIFEST), ("build.rs", build), ("src/lib.rs", "pub fn a() {}\n")];
    let project = Project::new(&[], &files);
    let Some(facts) = project.collect(false) else {
        return;
    };
    let marker = project.work.path().join("target/build-script");
    assert!(!marker.exists());
    let limit = facts.limit.unwrap();
    assert!(limit.starts_with("rust-analyzer ran no build script and no procedural macro"), "{limit}");
    assert!(facts.files.contains_key("src/lib.rs"));
    if sandbox::missing().is_none() {
        assert_eq!(project.collect(true).unwrap().limit, None);
        assert!(marker.exists());
    }
}

/// rust-analyzer reports a problem when it reads a settings file with an unknown key.
#[test]
fn rust_analyzer_does_not_read_the_settings_of_the_project() {
    let files = [
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", "pub fn a() {}\n"),
        ("rust-analyzer.toml", "[procMacro]\nno-such-key = 1\n"),
    ];
    let facts = Project::new(&[], &files).collect(sandbox::missing().is_none());
    let limit = facts.and_then(|facts| facts.limit);
    assert!(limit.is_none_or(|limit| !limit.contains("did not load")));
}

/// Cargo cannot find the crate, because the collector has no network.
#[test]
fn a_project_with_a_missing_dependency_gives_facts_and_a_limit() {
    let manifest = format!("{MANIFEST}[dependencies]\nno-crate-has-this-name = \"1\"\n");
    let files = [
        ("Cargo.toml", manifest.as_str()),
        ("src/lib.rs", "pub fn a() -> u8 {\n    \"a\".len() as u8\n}\n"),
    ];
    let Some(facts) = Project::new(&[], &files).collect(true) else {
        return;
    };
    assert!(facts.files.contains_key("src/lib.rs"));
    let limit = facts.limit.unwrap();
    assert!(limit.starts_with("rust-analyzer did not load the full project: "), "{limit}");
}

/// The index program fails while the server runs.
#[test]
fn an_error_leaves_no_process_and_no_copy() {
    let fake = Fake::new("start; echo $$ > ../target/process; sleep 300", "sleep 1; exit 1");
    let project = Project::new(&[], &[("a.txt", "")]);
    let source = FactSource {
        program: fake.program.clone(),
        old: project.old.path().to_path_buf(),
        new: project.new.path().to_path_buf(),
        old_files: [].into(),
        project_code: true,
        work: fake.work(),
    };
    let error = source.collect(|_| {}).unwrap_err().to_string();
    assert!(error.starts_with("rust-analyzer cannot make the index"), "{error}");
    assert!(fake.process_ends());
    let left: Vec<PathBuf> = std::fs::read_dir(fake.work()).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(left.len(), 2, "the target folder and the settings folder: {left:?}");
}
