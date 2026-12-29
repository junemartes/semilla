//! What each word of a file defines.

use super::trees::tree;
use crate::facts::outline::{Defined, Outline};

/// Each word that defines something, and the end of its symbol text.
fn outline(name: &str, text: &str) -> Vec<(String, String)> {
    let folder = tree(&[(name, text)]);
    let outline = Outline::read(&folder.path().join(name)).unwrap();
    let words = outline.syntax.all_words().iter().filter_map(|range| {
        let found = match outline.defined(range.start().into())? {
            Defined::Item(end) => end.clone(),
            Defined::Field(end) => format!("field {end}"),
            Defined::Variable => "variable".to_string(),
            Defined::Import(text) => format!("import: {text}"),
            Defined::Alias(text) => format!("alias: {text}"),
        };
        Some((text[usize::from(range.start())..usize::from(range.end())].to_string(), found))
    });
    words.collect()
}

#[track_caller]
fn defines(name: &str, text: &str, wanted: &[(&str, &str)]) {
    let wanted: Vec<(String, String)> = wanted.iter().map(|(word, end)| ((*word).to_string(), (*end).to_string())).collect();
    assert_eq!(outline(name, text), wanted);
}

#[test]
fn the_items_and_the_variables_of_typescript() {
    defines(
        "a.ts",
        "import { one as two } from 'kit'\nexport class Box<T> {\n  size = 1\n  get(at: T) { let x = at; return this.size }\n}\n",
        &[
            ("one", "import: import { one as two } from 'kit'"),
            ("two", "import: import { one as two } from 'kit'"),
            ("Box", "Box#"),
            ("T", "variable"),
            ("size", "Box#size."),
            ("get", "Box#get()."),
            ("at", "variable"),
            ("x", "variable"),
            ("size", "field Box#size."),
        ],
    );
    defines(
        "a.ts",
        "interface Row { id: number }\nenum E { A }\ntype Id = string\nnamespace N { export const a = 1 }\n",
        &[
            ("Row", "Row#"),
            ("id", "Row#id."),
            ("E", "E#"),
            ("A", "E#A."),
            ("Id", "Id#"),
            ("N", "N/"),
            ("a", "N/a."),
        ],
    );
}

/// A file with no name for an item cannot tell two of them apart: `b.get` and `c.get` here.
#[test]
fn an_item_in_an_expression_with_no_name_is_a_variable() {
    let method = |text: &str| outline("a.js", text).into_iter().find(|(word, _)| word == "get").unwrap().1;
    assert_eq!(method("const api = { get() {} }\n"), "api.get().");
    assert_eq!(method("run({ get() {} })\n"), "variable");
    assert_eq!(method("run(() => { function get() {} })\n"), "variable");
}

#[test]
fn the_items_and_the_variables_of_python() {
    defines(
        "a.py",
        "import os.path\nLIMIT = 1\nclass Box:\n    size: int = 0\n    def __init__(self, a):\n        self.a = a\n        b = a\n",
        &[
            ("os", "import: import os.path"),
            ("path", "import: import os.path"),
            ("LIMIT", "LIMIT."),
            ("Box", "Box#"),
            ("size", "Box#size."),
            ("__init__", "Box#__init__()."),
            ("self", "variable"),
            ("a", "variable"),
            ("a", "field Box#a."),
            ("b", "variable"),
        ],
    );
}

/// The import of a package has only a string, and a method is not in the text of its type.
#[test]
fn the_items_and_the_variables_of_go() {
    defines(
        "a.go",
        "package shop\n\nimport (\n\t\"a.b/kit/v2\"\n\tf \"fmt\"\n)\n\ntype Box[T any] struct{ Size, Rest T }\n\n\
         func (b *Box[T]) Get(at int) (out T) {\n\tx := at\n\treturn b.Size\n}\n",
        &[
            ("kit", "import: import \"a.b/kit/v2\""),
            ("f", "alias: import f \"fmt\""),
            ("fmt", "import: import f \"fmt\""),
            ("Box", "Box#"),
            ("T", "variable"),
            ("Size", "Box#Size."),
            ("Rest", "Box#Rest."),
            ("b", "variable"),
            ("Get", "Box#Get()."),
            ("at", "variable"),
            ("out", "variable"),
            ("x", "variable"),
        ],
    );
}

/// Two methods with one name have two symbols, and a part of a record is a member of it.
#[test]
fn the_items_and_the_variables_of_java() {
    defines(
        "A.java",
        "package a;\nimport b.C;\nrecord Box<T>(int size, T[] other) {\n  void put(C c, java.util.List<? extends T> all) { int x = 1; }\n  void put() {}\n}\n\
         enum E { ONE { void go() {} } }\nclass D { int a, b; D(int... a) { this.a = a[0]; } class In {} }\n",
        &[
            ("b", "import: import b.C;"),
            ("C", "import: import b.C;"),
            ("Box", "Box#"),
            ("T", "variable"),
            ("size", "Box#size."),
            ("other", "Box#other."),
            ("put", "Box#put(C,java.util.List<?extendsT>)."),
            ("c", "variable"),
            ("all", "variable"),
            ("x", "variable"),
            ("put", "Box#put()."),
            ("E", "E#"),
            ("ONE", "E#ONE."),
            ("go", "E#ONE.go()."),
            ("D", "D#"),
            ("a", "D#a."),
            ("b", "D#b."),
            ("D", "D#D(int...)."),
            ("a", "variable"),
            ("a", "field D#a."),
            ("In", "D#In#"),
        ],
    );
}

/// A name with its class before it is the name of the member.
#[test]
fn the_items_and_the_variables_of_cpp() {
    defines(
        "a.cc",
        "#include \"kit/box.h\"\n#define TWICE(x) ((x) * 2)\nnamespace shop {\nenum class Color { Red };\nstruct Node* head;\n\
         template <typename T> class Box {\n public:\n  explicit Box(int size) : size_(size) {}\n  ~Box();\n  int size() const;\n  bool operator==(const Box& other) const;\n  int size_, *rest[2];\n  static int count;\n};\n\
         template <typename T> int Box<T>::size() const { int x = 1; auto f = [](int y) { return y; }; return x; }\n\
         using Boxes = Box<int>;\nint area(const struct Point& p, int);\n}\n",
        &[
            ("box.h", "import: #include \"kit/box.h\""),
            ("TWICE", "TWICE!"),
            ("shop", "shop/"),
            ("Color", "shop/Color#"),
            ("Red", "shop/Color#Red."),
            ("head", "shop/head."),
            ("T", "variable"),
            ("Box", "shop/Box#"),
            ("Box", "shop/Box#Box()."),
            ("size", "variable"),
            ("~Box", "shop/Box#~Box()."),
            ("size", "shop/Box#size()."),
            ("operator==", "shop/Box#operator==()."),
            ("other", "variable"),
            ("size_", "shop/Box#size_."),
            ("rest", "shop/Box#rest."),
            ("count", "shop/Box#count."),
            ("T", "variable"),
            ("size", "shop/size()."),
            ("x", "variable"),
            ("f", "variable"),
            ("y", "variable"),
            ("Boxes", "shop/Boxes#"),
            ("area", "shop/area()."),
            ("p", "variable"),
        ],
    );
}

#[test]
fn the_items_and_the_variables_of_c() {
    defines(
        "a.c",
        "#include <stdio.h>\ntypedef struct node { int x; struct node *next; } node_t;\nstruct node *first;\nstatic int (*call)(int);\n\
         enum { ONE, TWO };\nextern int total;\nint run(struct node *at, char *names[]) { struct node own; int i; for (int j = 0; j < 1; j++) {} return 0; }\n\
         union word { int a; };\n",
        &[
            ("stdio.h", "import: #include <stdio.h>"),
            ("node", "node_t#node#"),
            ("x", "node_t#node#x."),
            ("next", "node_t#node#next."),
            ("node_t", "node_t#"),
            ("first", "first."),
            ("call", "call."),
            ("ONE", "ONE."),
            ("TWO", "TWO."),
            ("total", "total."),
            ("run", "run()."),
            ("at", "variable"),
            ("names", "variable"),
            ("own", "variable"),
            ("i", "variable"),
            ("j", "variable"),
            ("word", "word#"),
            ("a", "word#a."),
        ],
    );
}
