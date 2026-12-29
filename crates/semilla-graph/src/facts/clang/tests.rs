//! The names and the project of C and C++. The tests with the real server do nothing when it is
//! missing (see [`collect`]).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::super::build::Build;
use super::super::hover::Hover;
use super::super::tests::servers::collect;
use super::super::tool::Tool as _;
use super::super::{Facts, FileNames, Home, Meaning};
use super::Clang;
use super::commands::Commands;
use super::headers::Headers;

const HEADER: &str = "#pragma once\n#include <string>\n#define TWICE(x) ((x) * 2)\nnamespace shop {\n/// A box.\nclass Box {\n public:\n  \
                      explicit Box(int size) : size_(size) {}\n  static Box of(int size);\n  static Box of(const std::string& text);\n  \
                      int size() const;\n private:\n  int size_;\n};\nenum class Color { Red };\n/** The sum. */\nint sum(const Box&, const Box&);\n}\n";

const BODY: &str = "#include \"box.h\"\nnamespace shop {\nstatic int help(int a) { return a; }\nBox Box::of(int size) { return Box(size); }\n\
                    Box Box::of(const std::string& text) { return Box(text.size()); }\nint Box::size() const { return size_; }\n\
                    int sum(const Box& one, const Box& two) { return help(one.size()) + two.size(); }\n}\n";

const MAIN: &str = "#include <vector>\n#include \"kit/box.h\"\n#include \"missing.h\"\nstatic int help() { return TWICE(2); }\nint main() {\n  \
                    auto box = shop::Box::of(\"é\"); std::vector<shop::Box> all;\n  all.push_back(box);\n  auto twice = [&](int n) { return n + box.size(); };\n  \
                    for (const auto& each : all) twice(each.size() + help());\n  return shop::sum(box, all[0]) + int(shop::Color::Red);\n}\n";

/// The facts of a project with a header, a source file for it, and a program.
fn facts() -> Option<Facts> {
    let old = "#include \"kit/box.h\"\nint main() { return shop::Box::of(1).size(); }\n";
    let files = |main| [("src/kit/box.h", HEADER), ("src/kit/box.cc", BODY), ("app/main.cc", main)];
    collect::<Clang>(&files(old), &files(MAIN), &["app/main.cc"])
}

/// The names of a file, without the digests of the symbols. Two computers can have different versions
/// of a library, so a name of a library shows only its text.
pub(super) fn names(facts: &Facts, file: &FileNames) -> Vec<String> {
    let is_digest = |word: &&str| word.len() == 16 && word.bytes().all(|byte| byte.is_ascii_hexdigit());
    let library = |meaning| {
        let Meaning::Item(number) = meaning else { return None };
        match &facts.symbols[number as usize].home {
            Home::At { name, .. } => Some(name),
            _ => None,
        }
    };
    let names = facts.meanings(file).into_iter().zip(&file.names).map(|(text, name)| {
        let words = text.split(' ').filter(|word| !is_digest(word));
        let known = library(name.meaning).map(|word| format!("{}:{} library {word}", name.line, name.first));
        known.unwrap_or_else(|| words.collect::<Vec<_>>().join(" "))
    });
    names.collect()
}

/// A declaration, a definition in a different file, and a use have one symbol.
#[test]
fn the_names_of_a_cpp_project() {
    let Some(facts) = facts() else {
        return;
    };
    let file = &facts.files["app/main.cc"];
    assert_eq!(
        names(&facts, file),
        [
            "1:10 = #include <vector>",
            "2:14 = #include \"kit/box.h\"",
            "3:10 = #include \"missing.h\"",
            "4:11 = clangd app/main.cc help().",
            "4:27 clangd src/kit/box.h TWICE!",
            "5:4 = clangd app/main.cc main().",
            "6:7 = Box box",
            "6:13 clangd shop/",
            "6:19 clangd shop/Box#",
            "6:24 clangd shop/Box#of().",
            "6:34 library std",
            "6:39 library vector",
            "6:46 clangd shop/",
            "6:52 clangd shop/Box#",
            "6:57 = std::vector<shop::Box> all",
            "7:2 std::vector<shop::Box> all",
            "7:6 library push_back",
            "7:16 Box box",
            "8:7 = auto twice = [&](int n)",
            "8:23 = int n",
            "8:35 int n",
            "8:39 Box box",
            "8:43 clangd shop/Box#size().",
            "9:19 = shop::Box const & each",
            "9:26 std::vector<shop::Box> all",
            "9:31 auto twice = [&](int n)",
            "9:37 shop::Box const & each",
            "9:42 clangd shop/Box#size().",
            "9:51 clangd app/main.cc help().",
            "10:9 clangd shop/",
            "10:15 clangd shop/sum().",
            "10:19 Box box",
            "10:24 std::vector<shop::Box> all",
            "10:38 clangd shop/",
            "10:44 clangd shop/Color#",
            "10:51 clangd shop/Color#Red."
        ]
    );
    assert_eq!(
        names(&facts, &facts.files["src/kit/box.cc"]),
        [
            "1:10 = #include \"box.h\"",
            "2:10 clangd shop/",
            "3:11 = clangd src/kit/box.cc shop/help().",
            "3:20 = int a",
            "3:32 int a",
            "4:0 clangd shop/Box#",
            "4:4 clangd shop/Box#",
            "4:9 = clangd shop/Box#of().",
            "4:16 = int size",
            "4:31 clangd shop/Box#",
            "4:35 int size",
            "5:0 clangd shop/Box#",
            "5:4 clangd shop/Box#",
            "5:9 = clangd shop/Box#of().",
            "5:18 library std",
            "5:23 library string",
            "5:31 = const std::string & text",
            "5:46 clangd shop/Box#",
            "5:50 const std::string & text",
            "5:55 library size",
            "6:4 clangd shop/Box#",
            "6:9 = clangd shop/Box#size().",
            "6:31 clangd shop/Box#size_.",
            "7:4 = clangd shop/sum().",
            "7:14 clangd shop/Box#",
            "7:19 = const Box & one",
            "7:30 clangd shop/Box#",
            "7:35 = const Box & two",
            "7:49 clangd src/kit/box.cc shop/help().",
            "7:54 const Box & one",
            "7:58 clangd shop/Box#size().",
            "7:68 const Box & two",
            "7:72 clangd shop/Box#size()."
        ]
    );
}

/// The header has the documentation, and the other file has the names of the parameters.
#[test]
fn the_texts_of_a_cpp_project() {
    let Some(facts) = facts() else {
        return;
    };
    let file = &facts.files["app/main.cc"];
    let of_project = |(_, path): &(_, &str)| !path.starts_with('/');
    let types: Vec<(&str, &str)> = Facts::types(file).into_iter().filter(of_project).collect();
    assert_eq!(types, [("Box", "src/kit/box.h"); 2]);
    let limit = facts.limit.as_deref().unwrap();
    assert!(limit.starts_with("clangd does not find each file that the project includes"), "{limit}");

    let sum = facts.symbols.iter().find(|symbol| symbol.id.ends_with("shop/sum().")).unwrap();
    assert_eq!(sum.signature, "int sum(const Box &one, const Box &two)");
    assert_eq!((sum.docs.as_deref(), &sum.home), (Some("The sum."), &Home::Index));
    let header = names(&facts, &facts.files["src/kit/box.h"]);
    assert!(header.contains(&"17:4 clangd shop/sum().".to_string()), "{header:?}");
    assert_eq!(facts.signature("shop/Box#size_."), "int size_");
    let old = names(&facts, &facts.old_files["app/main.cc"]);
    assert!(old.contains(&"2:37 clangd shop/Box#size().".to_string()), "{old:?}");
}

/// A source file can write the prototype of a function in a different source file. Two programs can
/// each have a function with one name, and then a prototype means none of them.
#[test]
fn a_prototype_in_a_source_file_has_the_symbol_of_the_definition() {
    let user = "int run(int n);\nvoid stop(void);\nint main(void) { stop(); return run(1); }\n";
    let body = "int run(int n) { return n; }\nvoid stop(void) { }\n";
    let files = [("app/main.c", user), ("src/run.c", body), ("test/stop.c", "void stop(void) { }\n")];
    let Some(facts) = collect::<Clang>(&files, &files, &["app/main.c", "src/run.c", "test/stop.c"]) else {
        return;
    };
    let items = |path: &str| -> Vec<String> {
        let names = names(&facts, &facts.files[path]).into_iter();
        names.filter(|name| name.contains("run().") || name.contains("stop().")).collect()
    };
    assert_eq!(
        items("app/main.c"),
        [
            "1:4 clangd src/run.c run().",
            "2:5 = clangd app/main.c stop().",
            "3:17 clangd app/main.c stop().",
            "3:32 clangd src/run.c run()."
        ]
    );
    assert_eq!(items("src/run.c"), ["1:4 = clangd src/run.c run().", "2:5 = clangd src/run.c stop()."]);
    assert_eq!(items("test/stop.c"), ["1:5 = clangd test/stop.c stop()."]);
}

/// The compiler tells what an item is when the syntax tree of a header does not.
#[test]
fn the_identity_of_an_item_gives_its_symbol_text() {
    let text = |id: &str, name: &str| Clang::symbol_text(id, name);
    let item = |id: &str, name: &str| text(id, name).unwrap();
    assert_eq!(item("c:@N@std@N@__cxx11@ST>3#T#T#T@basic_string@F@size#1", "size"), "size().");
    assert_eq!(item("c:@N@std@FT@>2#T#Tswap#&t0.0#S0_#v#", "swap"), "swap().");
    assert_eq!(item("c:@N@kit@ST>1#T@List@F@List#*$@N@kit@S@Arena#", "List<T>"), "List().");
    assert_eq!(item("c:@N@kit@S@Box@F@operator<#&1S1_#1", "operator<"), "operator<().");
    assert_eq!(item("c:@N@std@ST>2#T#T@vector", "vector"), "vector#");
    assert_eq!(item("c:c.h@T@cache_t", "cache_t"), "cache_t#");
    assert_eq!(item("c:@N@std", "std"), "std/");
    assert_eq!(item("c:@N@shop@S@Box@FI@size_", "size_"), "size_.");
    assert_eq!(item("c:@total", "total"), "total.");
    assert_eq!(text("c:a.cc@28@F@run#I#@status", "status"), None);
    assert_eq!(text("c:@N@std@UD@free", "free"), None);
}

/// Two programs can each have a `main`, and two files can each have a `static` function.
#[test]
fn an_item_of_a_header_has_one_symbol_in_all_files() {
    assert!(Clang::is_shared("c:@N@shop@F@sum#", "kit/box.h"));
    assert!(Clang::is_shared("c:@N@std@S@string", "/include/c++/14/string"));
    assert!(!Clang::is_shared("c:@F@main#", "app/main.cc"));
    assert!(!Clang::is_shared("c:box.h@N@shop@limit", "kit/box.h"));
}

#[test]
fn the_text_of_a_name() {
    let text = |hover: &str, name: &str| {
        let hover = Hover::new(hover);
        (
            Clang::signature(&hover, name),
            Clang::documentation(&hover).unwrap_or_default().to_string(),
        )
    };
    let shown = |signature: &str, docs: &str| (signature.to_string(), docs.to_string());
    assert_eq!(
        text(
            "### variable `at`\n\n---\nType: `size_t (aka unsigned long)`\n\n---\n```cpp\n// In run\nsize_t at = 0\n```",
            "at"
        ),
        shown("size_t at", "")
    );
    assert_eq!(
        text(
            "### param `all`\n\n---\nType: `const std::map<int, int>::value_type & (aka const int &)`\n\n---\n```cpp\nauto &all\n```",
            "all"
        ),
        shown("const int & all", "")
    );
    assert_eq!(
        text(
            "### variable `run`\n\n---\nType: `void (*)(int)`\n\n---\n```cpp\nvoid (*run)(int)\n```",
            "run"
        ),
        shown("void (*)(int) run", "")
    );
    assert_eq!(
        text(
            "### instance-method `size`\n\nprovided by `\"kit/box.h\"`\n\n---\n→ `int`\n\nParameters:\n\n- `int from`\n\nThe size.\n\nParameters: none.\n\n---\n\
             ```cpp\n// In Box\npublic: int size(int from) const\n```",
            "size"
        ),
        shown("int size(int from) const", "The size.\n\nParameters: none.")
    );
    assert_eq!(
        text(
            "### class `Box`\n\n---\nSize: 4 bytes\n\nA box.\n\n---\n```cpp\n// In namespace shop\nclass Box {}\n```",
            "Box"
        ),
        shown("class Box", "A box.")
    );
    assert_eq!(
        text(
            "### macro `TWICE`\n\n---\n```cpp\n#define TWICE(x) \\\n  ((x) * 2)\n\n// Expands to\n((2) * 2)\n```",
            "TWICE"
        ),
        shown("#define TWICE(x)", "")
    );
    assert_eq!(
        text("### namespace `shop`\n\n---\n```cpp\nnamespace shop {}\n```", "shop"),
        shown("namespace shop", "")
    );
}

/// The arguments for each file of a project.
fn arguments(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let files: BTreeMap<String, String> = files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect();
    let commands: Value = serde_json::from_str(&Commands::of(&files, &Build::default()).description(Path::new("/work/new"))).unwrap();
    let commands = commands.as_array().unwrap().iter().map(|command| {
        assert_eq!(command["directory"], "/work/new");
        let arguments = command["arguments"].as_array().unwrap().iter().map(|word| word.as_str().unwrap());
        (command["file"].as_str().unwrap().to_string(), arguments.collect::<Vec<_>>().join(" "))
    });
    commands.collect()
}

/// The folder with the most includes comes first. A file in the folder of the include needs none. A
/// file of the project never hides a header of the system: `math.h` is in a folder that the compiler reads after the folders of the system.
#[test]
fn the_commands_of_a_project() {
    let found = arguments(&[
        ("include/kit/box.h", "#include <vector>\n"),
        (
            "src/a.cc",
            "#include \"kit/box.h\"\n#  include \"src/math.h\"\n#include <math.h>\n#include \"kit/box.h\"\n",
        ),
        ("src/b.c", "// include \"b.h\"\n#include \"near.h\"\n"),
        ("src/near.h", ""),
        ("src/math.h", ""),
    ]);
    let folders = "-iquote include -iquote . -idirafter src";
    let command = |language, standard, path| format!("clang -x {language} -std={standard} -ferror-limit=0 -w {folders} -- {path}");
    let wanted = [
        ("include/kit/box.h", command("c++-header", "gnu++23", "include/kit/box.h")),
        ("src/a.cc", command("c++", "gnu++23", "src/a.cc")),
        ("src/b.c", command("c", "gnu17", "src/b.c")),
        ("src/math.h", command("c++-header", "gnu++23", "src/math.h")),
        ("src/near.h", command("c++-header", "gnu++23", "src/near.h")),
    ];
    assert_eq!(found, wanted.map(|(path, command)| (path.to_string(), command)).into());
    let found = arguments(&[("-DA=b/a.c", ""), ("a.h", "")]);
    assert_eq!(found["a.h"], "clang -x c-header -std=gnu17 -ferror-limit=0 -w -- a.h");
    assert_eq!(found["-DA=b/a.c"], "clang -x c -std=gnu17 -ferror-limit=0 -w -- -DA=b/a.c");
}

/// The headers of the compiler are in the folder of the server.
#[test]
fn the_folders_of_the_headers() {
    let home = tempfile::tempdir().unwrap();
    let headers = home.path().join("lib/clang/23/include");
    std::fs::create_dir_all(&headers).unwrap();
    let roots = Headers::of(&home.path().join("bin/clangd")).roots();
    assert_eq!((&roots[0].folder, roots[0].shown.as_str()), (&headers, "/clang"));
    let shown = |program: &str| Headers::of(Path::new(program)).roots().iter().any(|root| root.shown == "/clang");
    assert!(!shown("/missing/bin/clangd"));
}
