//! The names and the modules of Go. The tests with the real server do nothing when it is missing
//! (see [`collect`]).

use super::super::Facts;
use super::super::hover::Hover;
use super::super::tests::servers::{collect, collect_with, required};
use super::super::tool::Tool as _;
use super::Go;

const MANIFEST: &str = "module a.b/shop\n\ngo 1.24\n";

/// The columns after `é` are different in bytes and in the units of the server.
#[test]
fn the_facts_of_a_go_project() {
    let kit = "// Package kit has a box.\npackage kit\n\n// Box holds a size.\ntype Box struct{ Size int }\n\n\
               // Get gives the size.\nfunc (b *Box) Get() int { return b.Size }\n";
    let main = "package main\n\nimport (\n\t\"os\"\n\t\"unsafe\"\n\n\t\"a.b/shop/kit\"\n\tother \"c.d/other\"\n)\n\n\
                func main() {\n\té, box := \"é\", &kit.Box{Size: 1}\n\tos.Exit(len(é) + box.Get())\n\tother.Run(unsafe.Pointer(box))\n}\n";
    let old = "package main\n\nimport \"a.b/shop/kit\"\n\nfunc main() { gone := kit.Box{}; gone.Get() }\n";
    let files = |main| [("go.mod", MANIFEST), ("kit/kit.go", kit), ("main.go", main)];
    let Some(facts) = collect::<Go>(&files(old), &files(main), &["main.go"]) else {
        return;
    };
    let names = &facts.files["main.go"];
    let wanted = [
        "4:2 = package os",
        "5:2 = package unsafe",
        "7:11 = package kit",
        "8:1 = import other \"c.d/other\"",
        "8:12 = import other \"c.d/other\"",
        "11:5 = gopls main.go main().",
        "12:1 = var é string",
        "12:5 = var box *kit.Box",
        "12:19 package kit",
        "12:23 gopls kit/kit.go Box#",
        "12:27 gopls kit/kit.go Box#Size.",
        "13:1 package os",
        "13:4 gopls /go/os/proc.go Exit().",
        "13:9 gopls /go/builtin/builtin.go len().",
        "13:13 var é string",
        "13:19 var box *kit.Box",
        "13:23 gopls kit/kit.go Box#Get().",
        "14:1 import other \"c.d/other\"",
        "14:11 package unsafe",
        "14:18 gopls /go/unsafe/unsafe.go Pointer#",
        "14:26 var box *kit.Box",
    ];
    assert_eq!(facts.meanings(names), wanted);
    assert_eq!(Facts::types(names), [("string", "/go/builtin/builtin.go"), ("Box", "kit/kit.go")]);
    assert_eq!(facts.signature("Box#Get()."), "func (b *Box) Get() int");
    assert_eq!(facts.signature("Box#Size."), "field Size int");
    let class = facts.symbols.iter().find(|symbol| symbol.id.ends_with("Box#")).unwrap();
    assert_eq!(class.docs.as_deref(), Some("Box holds a size."));
    assert!(facts.library.files["/go/os/proc.go"].text.contains("func Exit(code int)"));
    let limit = facts.limit.as_deref().unwrap();
    assert!(limit.contains("A type from such a package shows as `invalid type`."), "{limit}");

    let old = facts.meanings(&facts.old_files["main.go"]);
    assert!(old.contains(&"5:38 gopls kit/kit.go Box#Get().".to_string()), "{old:?}");
}

/// The program `go` gets the modules from the public proxy. The name of the module has a large
/// letter, and the two trees have two versions of it.
#[test]
fn the_types_of_the_modules_of_a_project() {
    let manifest = |version: &str| format!("{MANIFEST}\nrequire github.com/BurntSushi/toml {version}\n");
    let sums = "github.com/BurntSushi/toml v1.3.0 h1:Ws8e5YmnrGEHzZEzg0YvK/7COGYtTC5PbaH9oSSbgfA=\n\
                github.com/BurntSushi/toml v1.3.0/go.mod h1:CxXYINrC8qIiEnFrOxCa7Jy5BFHlXnUU2pbicEuybxQ=\n\
                github.com/BurntSushi/toml v1.4.0 h1:kuoIxZQy2WRRk1pttg9asf+WVv6tWQuBNVmK8+nqPr0=\n\
                github.com/BurntSushi/toml v1.4.0/go.mod h1:ukJfTF/6rtPPRCnwkur4qwRxa8vTRFBF0uk2lLoLwho=\n";
    let main = "package main\n\nimport \"github.com/BurntSushi/toml\"\n\nfunc main() { data := toml.MetaData{}; data.Keys() }\n";
    let (old, new) = (manifest("v1.3.0"), manifest("v1.4.0"));
    let changed = format!("{main}\nfunc more() {{}}\n");
    let old = [("go.mod", old.as_str()), ("go.sum", sums), ("main.go", &changed)];
    let new = [("go.mod", new.as_str()), ("go.sum", sums), ("main.go", main)];
    let Some(facts) = collect::<Go>(&old, &new, &["main.go"]) else {
        return;
    };
    let end = "Semilla did not get the packages: this command runs no code of the project.";
    assert!(facts.limit.as_ref().is_some_and(|limit| limit.ends_with(end)), "{:?}", facts.limit);

    let facts = collect_with::<Go>(&old, &new, &["main.go"], true).unwrap();
    if facts.is_partial && !required() {
        eprintln!("go did not get the modules: {:?}", facts.limit);
        return;
    }
    assert_eq!(facts.limit, None);
    let names = |names: Vec<String>| names.into_iter().skip(1).filter(|name| name.contains("/packages/")).collect::<Vec<_>>();
    let wanted = |version: &str| {
        let file = |file: &str| format!("/packages/github.com/BurntSushi/toml@{version}/{file}");
        [
            format!("5:27 gopls {} MetaData#", file("meta.go")),
            format!("5:44 gopls {} MetaData#Keys().", file("meta.go")),
        ]
    };
    assert_eq!(names(facts.meanings(&facts.files["main.go"])), wanted("v1.4.0"));
    assert_eq!(names(facts.meanings(&facts.old_files["main.go"])), wanted("v1.3.0"));
    assert!(facts.library.files.contains_key("/packages/github.com/BurntSushi/toml@v1.4.0/meta.go"));
}

#[test]
fn the_text_about_a_go_name() {
    let hover = Hover::new(
        "```go\ntype Row struct { // size=32 (0x20)\n\tName string // The name.\n}\n```\n\n---\n\nRow is a row.\n\n\n\
         ```go\nfunc (r *Row) Total() int\n```\n",
    );
    assert_eq!(Go::signature(&hover, "Row"), "type Row struct {\n\tName string // The name.\n}");
    assert_eq!(Go::documentation(&hover), Some("Row is a row."));
    let hover = Hover::new("```go\nfield Count int // size=8, offset=16 (0x10)\n```\n");
    assert_eq!(
        (Go::signature(&hover, "Count").as_str(), Go::documentation(&hover)),
        ("field Count int", None)
    );
}
