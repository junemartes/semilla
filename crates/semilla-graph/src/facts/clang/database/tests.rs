//! The database of the author, and the facts of a project with one.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::super::super::build::{Build, Origin};
use super::super::super::tests::servers::required;
use super::super::super::tests::trees::{tree, write};
use super::super::Clang;
use super::super::tests::names;
use super::{Database, Entry};
use crate::facts::{Analyzer, FactSource, Facts, LanguageServer};

const MAIN: &str = "#include <port/config.h>\n#include \"box.h\"\n#if SHOP\nint main() { return SIZE + box(); }\n#endif\n";

/// The folder of an author with the sources, a build in `build`, and a library in `other`.
struct Author {
    folder: TempDir,
    sources: TempDir,
}

impl Author {
    fn new() -> Author {
        let files = [
            ("src/main.cc", MAIN),
            ("include/box.h", "#pragma once\ninline int box() { return 1; }\n"),
            ("test/a.cc", "int a;\n"),
        ];
        let author = Author {
            folder: tree(&files),
            sources: tree(&files),
        };
        write(&author.path().join("build/include/port/config.h"), "#define SIZE 4\n");
        author
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    /// Writes a database with one command for `src/main.cc`.
    fn write(&self, file: &str, command: &str) {
        let top = self.path().display().to_string();
        let entry = json!({ "directory": format!("{top}/build"), "file": "../src/main.cc", "command": command.replace("TOP", &top) });
        write(&self.path().join(file), &Value::Array(vec![entry]).to_string());
    }

    fn build(&self) -> Build {
        let sources = self.sources.path();
        let database = Database::read(Origin {
            author: self.path(),
            trees: [sources, sources],
        });
        database.unwrap().map_or_default(|database| database.build().unwrap())
    }

    fn options(&self) -> Vec<String> {
        self.build().options.remove("src/main.cc").unwrap_or_default()
    }
}

#[test]
fn a_command_is_words_of_the_shell() {
    let words = |command: &str| {
        let entry = json!({ "directory": "/", "file": "a.c", "command": command });
        serde_json::from_value::<Entry>(entry).unwrap().words()
    };
    assert_eq!(
        words(r#"cc  -DA=\"x\" "-DB=\"y z\"" -DC='"$w"' -I"/a b"/c"#),
        ["cc", r#"-DA="x""#, r#"-DB="y z""#, r#"-DC="$w""#, "-I/a b/c"]
    );
}

/// A folder of the tree has the path in the copy. A folder that the build wrote, and a folder of a library,
/// keep their path on the computer.
#[test]
fn the_options_of_the_list_stay() {
    let author = Author::new();
    let top = author.path().display().to_string();
    let command = "c++ -DSHOP=1 -U OLD -I../include -ITOP/build/include -isystem TOP/none -isystem /usr/include -I.. -std=c++17 \
                   -fplugin=evil.so -Xclang -load -Xclang evil.so -include evil.h @more -O3 -o main.o -c ../src/main.cc";
    author.write("build/compile_commands.json", command);
    let written = format!("{top}/build/include");
    let wanted = [
        "-DSHOP=1",
        "-UOLD",
        "-I",
        "include",
        "-I",
        written.as_str(),
        "-isystem",
        "/usr/include",
        "-I",
        ".",
        "-std=c++17",
    ];
    assert_eq!(author.options(), wanted);
    let folders: Vec<(String, String)> = author
        .build()
        .folders
        .into_iter()
        .map(|root| (root.folder.display().to_string(), root.shown))
        .collect();
    assert_eq!(
        folders,
        [(written, "/generated/build/include".to_string())],
        "the server reads the folders of the system in any case"
    );
}

#[test]
fn a_page_does_not_show_the_home_folder() {
    let name = |folder: &str| Database::outside(Path::new(folder), Some(Path::new("/home/ann"))).unwrap();
    assert_eq!(name("/home/ann/libraries/include"), "/~/libraries/include");
    assert_eq!(name("/opt/include"), "/opt/include");
}

/// The change set can write a database too. It can name each folder of the computer.
#[test]
fn a_database_of_a_tree_gives_no_options() {
    let author = Author::new();
    author.write("build/compile_commands.json", "cc -DBUILD");
    assert_eq!(author.options(), ["-DBUILD"]);
    write(&author.sources.path().join("build/compile_commands.json"), "[]");
    assert_eq!(author.options(), [""; 0]);
}

/// A tree keeps its links, and a link can lead to a folder around it.
#[cfg(unix)]
#[test]
fn a_link_in_a_tree_is_a_folder_of_the_tree() {
    let author = Author::new();
    for (name, target) in [("again", "."), ("more", "."), ("headers", "include")] {
        std::os::unix::fs::symlink(target, author.sources.path().join(name)).unwrap();
    }
    author.write("build/compile_commands.json", "c++ -I../headers");
    assert_eq!(author.options(), ["-I", "headers"]);
}

#[test]
fn the_digest_changes_with_a_file_that_the_build_wrote() {
    let author = Author::new();
    author.write("compile_commands.json", "cc -ITOP/build/include");
    let first = author.build().digest;
    assert_eq!(author.build().digest, first);
    write(&author.path().join("build/include/port/config.h"), "#define SIZE 14\n");
    assert_ne!(author.build().digest, first);
}

/// A file with no command, such as a header, has the options of the nearest file with a command.
#[test]
fn the_nearest_file_gives_its_options() {
    let options = ["a/b/one.cc", "a/two.cc", "c/three.cc"].map(|path| (path.to_string(), vec![path.to_string()]));
    let build = Build {
        options: options.into(),
        ..Build::default()
    };
    let near = |path: &str| build.nearest(path).map(|(known, _)| known);
    assert_eq!(near("a/two.cc"), Some("a/two.cc"));
    assert_eq!(near("a/b/one.h"), Some("a/b/one.cc"));
    assert_eq!(near("c/d/e.h"), Some("c/three.cc"));
    assert_eq!(near("f.h"), Some("a/b/one.cc"));
    assert_eq!(Build::default().nearest("f.h"), None);
}

/// The real server reads a branch that a macro of the build selects, and a header that the build wrote.
#[test]
fn the_names_of_a_project_with_a_build() {
    let program = LanguageServer::<Clang>::find();
    assert!(program.is_ok() || !required(), "the tests require a language server: {program:?}");
    let Ok(program) = program else {
        return;
    };
    let author = Author::new();
    let run = |folder: Option<&Path>| {
        let work = tempfile::tempdir().unwrap();
        let source = FactSource {
            program: program.clone(),
            old: author.sources.path().to_path_buf(),
            new: author.sources.path().to_path_buf(),
            author: folder.map(Path::to_path_buf),
            old_files: BTreeSet::new(),
            project_code: false,
            work: work.path().to_path_buf(),
        };
        let facts: Facts = source.collect(|_| {}).unwrap();
        (source.key().unwrap(), facts)
    };
    let line = |facts: &Facts| {
        let names = names(facts, &facts.files["src/main.cc"]).into_iter();
        names.filter(|name| name.starts_with("4:")).collect::<Vec<_>>()
    };
    let (plain, facts) = run(None);
    assert_eq!(line(&facts), ["4:4 = clangd src/main.cc main()."], "the preprocessor leaves the line out");
    author.write("build/compile_commands.json", "c++ -DSHOP=1 -I../include -Iinclude -c ../src/main.cc");
    let (built, facts) = run(Some(author.path()));
    assert_eq!(
        line(&facts),
        ["4:4 = clangd src/main.cc main().", "4:20 library SIZE", "4:27 clangd box()."]
    );
    assert!(facts.library.files.contains_key("/generated/build/include/port/config.h"));
    assert_ne!(plain, built, "the stored facts of the two runs are not the same");
}
