//! The full collector. The tests with the real rust-analyzer do nothing when it is missing. With
//! `SEMILLA_RUST_ANALYZER_TESTS=required`, a missing program fails these tests.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use semilla_normal::sandbox;

use super::fake::Fake;
use super::trees::{tree, write};
use crate::facts::{FactSource, Facts, FileNames, Home, Meaning, Name, Program, ValueType};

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
        Some(self.source(real_program()?, project_code).collect(|_| {}).unwrap())
    }

    fn source(&self, program: Program, project_code: bool) -> FactSource<Program> {
        FactSource {
            program,
            old: self.old.path().to_path_buf(),
            new: self.new.path().to_path_buf(),
            author: None,
            old_files: ["src/lib.rs".to_string()].into(),
            project_code,
            work: self.work.path().to_path_buf(),
        }
    }
}

/// The real rust-analyzer, or `None` when it is missing and the tests do not require it.
fn real_program() -> Option<Program> {
    let program = Program::installed();
    let required = std::env::var("SEMILLA_RUST_ANALYZER_TESTS").is_ok_and(|value| value == "required");
    assert!(program.is_ok() || !required, "the tests require rust-analyzer: {program:?}");
    program.ok()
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
    assert_eq!(facts.limit.is_some(), sandbox::missing().is_some(), "{:?}", facts.limit);
}

/// The names with a text in one file: the line, the columns, the symbol text, and the definition.
fn names<'a>(facts: &'a Facts, file: &'a FileNames) -> Vec<(u32, [u32; 2], &'a str, bool)> {
    let names = file.names.iter().filter(|name| name.first < name.last);
    let id = |name: &Name| match name.meaning {
        Meaning::Item(symbol) => facts.symbols[symbol as usize].id.as_str(),
        Meaning::Local(local) => file.locals[&local].text.as_str(),
    };
    names
        .map(|name| (name.line, [name.first, name.last], id(name), name.definition))
        .collect()
}

/// A removed line follows the same rules as an added line. So a name has the same symbol in the
/// two trees, on each line.
#[test]
fn a_name_in_the_old_tree_has_the_symbol_of_the_new_tree() {
    let old = "macro_rules! one { () => { 1 } }\n#[derive(Clone)]\nstruct A<T>(T);\nimpl<T> A<T> {\n    fn size(&self) -> usize { one!() }\n}\npub fn a(b: &[u8]) -> Vec<char> {\n    let _ = A(1u8).clone().size();\n    std::str::from_utf8(b).unwrap_or(\"\").chars().collect()\n}\n";
    let new = format!("//! The items have a different line.\n{old}");
    let files = |text| [("Cargo.toml", MANIFEST), ("src/lib.rs", text)];
    let Some(facts) = Project::new(&files(old), &files(&new)).collect(true) else {
        return;
    };
    let mut moved = names(&facts, &facts.old_files["src/lib.rs"]);
    for (line, ..) in &mut moved {
        *line += 1;
    }
    assert_eq!(moved, names(&facts, &facts.files["src/lib.rs"]));
    let ids: BTreeSet<&str> = facts.symbols.iter().map(|symbol| symbol.id.as_str()).collect();
    assert_eq!(ids.len(), facts.symbols.len());
}

/// An item that only the old tree uses has its own symbol, in the form of the index. The facts
/// have no text of the old tree, so an item of that tree has no home.
#[test]
fn an_item_that_only_the_old_tree_uses_has_its_own_symbol() {
    let old = "fn gone() -> ! { loop {} }\npub fn a(b: &str) -> usize {\n    if b.is_empty() { gone() }\n    b.len()\n}\n";
    let files = |text| [("Cargo.toml", MANIFEST), ("src/lib.rs", text)];
    let Some(facts) = Project::new(&files(old), &files("pub fn a() {}\n")).collect(true) else {
        return;
    };
    let symbol = |end: &str| facts.symbols.iter().find(|symbol| symbol.id.ends_with(end)).unwrap();
    let gone = symbol(" 0.0.0 lib/gone().");
    let nowhere = Home::Nowhere { name: "gone".to_string() };
    assert_eq!((gone.signature.as_str(), &gone.home), ("fn gone() -> !", &nowhere));
    let len = symbol("library/core lib/str/impl#[str]len().");
    assert!(len.signature.ends_with("fn len(&self) -> usize"), "{len:?}");
    assert!(matches!(&len.home, Home::At { place, .. } if facts.library.files.contains_key(&place.path)));
    assert!(facts.library.items.iter().any(|item| item.name == "len"));
}

/// The error has the cause, and not the place in the code of rust-analyzer.
#[test]
fn a_defect_in_the_manifest_is_the_text_of_the_error() {
    let Some(program) = real_program() else {
        return;
    };
    let project = Project::new(&[], &[("Cargo.toml", "[package\n"), ("src/lib.rs", "")]);
    let error = project.source(program, true).collect(|_| {}).unwrap_err().to_string();
    assert!(error.contains("Cargo.toml:1:9") && !error.contains("anyhow::Error"), "{error}");
}

/// A change can repair the manifest. The new tree has its facts then.
#[test]
fn an_old_tree_with_a_defect_in_its_manifest_gives_the_facts_of_the_new_tree() {
    let text = "pub fn a(b: &str) -> usize {\n    b.len()\n}\n";
    let old = [("Cargo.toml", "[package\n"), ("src/lib.rs", text)];
    let Some(facts) = Project::new(&old, &[("Cargo.toml", MANIFEST), ("src/lib.rs", text)]).collect(true) else {
        return;
    };
    assert!(facts.symbols.iter().any(|symbol| symbol.id.ends_with("impl#[str]len().")));
    assert!(facts.old_files.is_empty());
    let limit = facts.limit.unwrap();
    assert!(limit.contains("rust-analyzer did not load the full project: "), "{limit}");
}

/// The type of a macro call tells if the program stops there. The range is the full call.
#[test]
fn each_macro_call_has_its_type() {
    let new = "pub fn a(b: bool) -> u8 {\n    if b {\n        todo!()\n    }\n    assert!(b);\n    println!(\"{b}\");\n    let _ = format!(\"c\");\n    panic!(\"d\");\n}\n";
    let Some(facts) = Project::new(&[], &[("Cargo.toml", MANIFEST), ("src/lib.rs", new)]).collect(true) else {
        return;
    };
    let wanted = [
        ("todo!()", "!"),
        ("assert!(b)", "()"),
        ("println!(\"{b}\")", "()"),
        ("format!(\"c\")", "String"),
        ("panic!(\"d\")", "!"),
    ];
    assert_eq!(values(new, &facts.new_values["src/lib.rs"]), wanted);
}

/// A library can use a keyword as a name. The `r#` is a part of the columns and not of the name.
/// The library is in the target folder, because the sandbox lets rust-analyzer read that folder.
#[test]
fn a_raw_name_in_a_library_has_its_link() {
    let project = Project::new(&[], &[("src/lib.rs", "pub fn a() -> u8 {\n    kit::again(1)\n}\n")]);
    let kit = project.work.path().canonicalize().unwrap().join("target/kit");
    write(&kit.join("Cargo.toml"), &MANIFEST.replace("app", "kit"));
    let library = "pub fn again(r#in: u8) -> u8 {\n    r#match(r#in)\n}\n\npub fn r#match(one: u8) -> u8 {\n    one\n}\n";
    write(&kit.join("src/lib.rs"), library);
    let manifest = format!("{MANIFEST}[dependencies]\nkit = {{ path = {kit:?} }}\n");
    write(&project.new.path().join("Cargo.toml"), &manifest);
    let Some(facts) = project.collect(true) else {
        return;
    };
    let path = kit.join("src/lib.rs").display().to_string();
    let id = format!("library {path}/5/9 match().");
    let symbol = u32::try_from(facts.symbols.iter().position(|symbol| symbol.id == id).unwrap()).unwrap();
    let names = &facts.library.files[&path].names.names;
    let names: Vec<_> = names
        .iter()
        .map(|name| (name.line, name.first, name.last, name.meaning, name.definition))
        .collect();
    let wanted = [
        (1, 13, 17, Meaning::Local(0), true),
        (2, 4, 11, Meaning::Item(symbol), false),
        (2, 12, 16, Meaning::Local(0), false),
    ];
    assert_eq!(names, wanted);
    let items: Vec<_> = facts.library.items.iter().map(|item| (item.name.as_str(), item.lines)).collect();
    assert_eq!(items, [("again", [1, 1, 3]), ("match", [5, 5, 7])]);
}

/// `try` is a keyword since the edition 2018. The macro `try!` of an older project has its link.
#[test]
fn a_name_that_is_a_keyword_of_a_later_edition_has_its_link() {
    let manifest = MANIFEST.replace("2024", "2015");
    let new = "pub fn a(b: Result<u8, u8>) -> Result<u8, u8> {\n    Ok(try!(b))\n}\n";
    let Some(facts) = Project::new(&[], &[("Cargo.toml", &manifest), ("src/lib.rs", new)]).collect(true) else {
        return;
    };
    let symbol = facts.symbols.iter().find(|symbol| symbol.id.ends_with("`r#try`!")).unwrap();
    assert!(matches!(&symbol.home, Home::At { name, .. } if name == "try"), "{symbol:?}");
}

/// A build script runs only with the permission of the caller.
#[test]
fn no_code_of_the_project_runs_without_the_permission() {
    let build = "fn main() {\n    std::fs::write(\"../../target/build-script\", \"\").unwrap();\n}\n";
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
    assert!(limit.contains("rust-analyzer did not load the full project: "), "{limit}");
}

/// The program does not start: it does not end, and the test has no time for it.
#[test]
fn a_tree_with_no_manifest_gives_an_error_at_once() {
    let fake = Fake::new("sleep 300", "sleep 300");
    let project = Project::new(&[], &[("src/lib.rs", "")]);
    let error = project.source(fake.program.clone(), true).collect(|_| {}).unwrap_err();
    assert_eq!(format!("{error:#}"), "the tree has no Cargo.toml");
}

/// The index program fails while the server runs.
#[test]
fn an_error_leaves_no_process_and_no_copy() {
    let fake = Fake::new("start; echo $$ > ../../target/process; sleep 300", "sleep 1; exit 1");
    let project = Project::new(&[], &[("Cargo.toml", MANIFEST)]);
    let source = FactSource {
        work: fake.work(),
        ..project.source(fake.program.clone(), true)
    };
    let error = source.collect(|_| {}).unwrap_err().to_string();
    assert!(error.starts_with("rust-analyzer cannot make the index"), "{error}");
    assert!(fake.process_ends());
    let left: Vec<PathBuf> = std::fs::read_dir(fake.work()).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(left.len(), 3, "the target folder, the downloads, and the settings folder: {left:?}");
}
