//! The names and the project of Java. The tests with the real server do nothing when it is missing
//! (see [`collect`]).

use std::collections::BTreeMap;

use super::super::Facts;
use super::super::hover::Hover;
use super::super::tests::servers::collect;
use super::super::tool::Tool as _;
use super::Java;
use super::project::Roots;

const BOX: &str = "package shop;\n\n/** A box. */\npublic record Box(int size) {\n    /** Makes a box. */\n    \
                   public static Box of(int size) { return new Box(size); }\n    \
                   public static Box of(String text) { return new Box(text.length()); }\n}\n";

/// The library has a type `javax.tools.Tool`, and the server gives it for `org.missing.Tool`. The
/// columns after `é` are different in bytes and in the units of the server.
#[test]
fn the_facts_of_a_java_project() {
    let main = "package app;\n\nimport java.util.List;\nimport java.util.Map;\nimport org.missing.Tool;\nimport shop.Box;\n\n\
                class Main {\n    private final List<Box> rows;\n    Main(List<Box> rows) { this.rows = rows; }\n    \
                int total(Map<String, Integer> counts) {\n        String é = \"é\"; var first = Box.of(é);\n        \
                for (var entry : counts.entrySet()) { rows.add(Box.of(entry.getValue())); }\n        \
                class Own {} Tool tool = new Tool(); new Own();\n        return first.size() + tool.run();\n    }\n}\n";
    let old = "package app;\n\nimport shop.Box;\n\nclass Main {\n    int gone() { return Box.of(1).size(); }\n}\n";
    let files = |main| [("kit/src/main/java/shop/Box.java", BOX), ("app/Main.java", main)];
    let Some(facts) = collect::<Java>(&files(old), &files(main), &["app/Main.java"]) else {
        return;
    };
    let names = &facts.files["app/Main.java"];
    let wanted = [
        "3:7 = java",
        "3:12 = java.util",
        "3:17 jdtls /java/java.base/java/util/List.java List#",
        "4:7 = java",
        "4:12 = java.util",
        "4:17 jdtls /java/java.base/java/util/Map.java Map#",
        "5:7 = org",
        "5:11 = import org.missing.Tool;",
        "5:19 = import org.missing.Tool;",
        "6:7 = shop",
        "6:12 jdtls kit/src/main/java/shop/Box.java Box#",
        "8:6 = jdtls app/Main.java Main#",
        "9:18 jdtls /java/java.base/java/util/List.java List#",
        "9:23 jdtls kit/src/main/java/shop/Box.java Box#",
        "9:28 = jdtls app/Main.java Main#rows.",
        "10:4 = jdtls app/Main.java Main#Main(List<Box>).",
        "10:9 jdtls /java/java.base/java/util/List.java List#",
        "10:14 jdtls kit/src/main/java/shop/Box.java Box#",
        "10:19 = List<Box> rows",
        "10:32 jdtls app/Main.java Main#rows.",
        "10:39 List<Box> rows",
        "11:8 = jdtls app/Main.java Main#total(Map<String,Integer>).",
        "11:14 jdtls /java/java.base/java/util/Map.java Map#",
        "11:18 jdtls /java/java.base/java/lang/String.java String#",
        "11:26 jdtls /java/java.base/java/lang/Integer.java Integer#",
        "11:35 = Map<String, Integer> counts",
        "12:8 jdtls /java/java.base/java/lang/String.java String#",
        "12:15 = String é",
        "12:26 jdtls kit/src/main/java/shop/Box.java Box#",
        "12:30 = Box first",
        "12:38 jdtls kit/src/main/java/shop/Box.java Box#",
        "12:42 jdtls kit/src/main/java/shop/Box.java Box#of(String).",
        "12:45 String é",
        "13:17 = Entry<String, Integer> entry",
        "13:25 Map<String, Integer> counts",
        "13:32 jdtls /java/java.base/java/util/Map.java Map#entrySet().",
        "13:46 jdtls app/Main.java Main#rows.",
        "13:51 jdtls /java/java.base/java/util/List.java List#add(E).",
        "13:55 jdtls kit/src/main/java/shop/Box.java Box#",
        "13:59 jdtls kit/src/main/java/shop/Box.java Box#of(int).",
        "13:62 Entry<String, Integer> entry",
        "13:68 jdtls /java/java.base/java/util/Map.java Map#Entry#getValue().",
        "14:14 = jdtls app/Main.java Main#total(Map<String,Integer>).Own#",
        "14:21 import org.missing.Tool;",
        "14:26 = Tool tool",
        "14:37 import org.missing.Tool;",
        "14:49 jdtls app/Main.java Main#total(Map<String,Integer>).Own#",
        "15:15 Box first",
        "15:21 jdtls kit/src/main/java/shop/Box.java Box#size.",
        "15:30 Tool tool",
    ];
    assert_eq!(facts.meanings(names), wanted);
    let types = [
        ("List", "/java/java.base/java/util/List.java"),
        ("Map", "/java/java.base/java/util/Map.java"),
        ("String", "/java/java.base/java/lang/String.java"),
        ("Box", "kit/src/main/java/shop/Box.java"),
        ("Entry", "/java/java.base/java/util/Map.java"),
    ];
    assert_eq!(Facts::types(names), types);
    assert_eq!(facts.signature("Box#of(String)."), "Box shop.Box.of(String text)");
    let class = facts.symbols.iter().find(|symbol| symbol.id.ends_with("Box.java Box#")).unwrap();
    assert_eq!(class.docs.as_deref(), Some("A box."));
    assert!(
        facts.library.files["/java/java.base/java/util/List.java"]
            .text
            .contains("interface List<E>")
    );
    assert_eq!(facts.limit.as_deref(), Some(<Java as super::Described>::UNKNOWN_IMPORT));

    let old = facts.meanings(&facts.old_files["app/Main.java"]);
    let wanted = [
        "6:28 jdtls kit/src/main/java/shop/Box.java Box#of(int).",
        "6:34 jdtls kit/src/main/java/shop/Box.java Box#size.",
    ];
    assert_eq!(old[old.len() - 2..], wanted);
}

/// The package and the folder of a file give a root. A file of an example has a wrong package.
#[test]
fn the_roots_of_a_java_project() {
    let files = [
        ("a/src/main/java/x/y/A.java", "/* text */\npackage x.y;\n"),
        ("a/src/main/java/module-info.java", "module x {}\n"),
        ("a/src/main/java/x/Wrong.java", "package z;\n"),
        ("Top.java", "class Top {}\n"),
        ("b & c/B.java", "package other;\n"),
    ];
    let files: BTreeMap<String, String> = files.map(|(path, text)| (path.to_string(), text.to_string())).into();
    let description = |files: &BTreeMap<String, String>| Roots::of(files).description().remove(1).1;
    let text = description(&files);
    let entries: Vec<&str> = text.lines().filter(|line| line.contains("\"src\"")).map(str::trim).collect();
    let wanted = [
        r#"<classpathentry kind="src" path="" excluding="**/module-info.java|.semilla-classes/|a/src/main/java/"/>"#,
        r#"<classpathentry kind="src" path="a/src/main/java" excluding="**/module-info.java|.semilla-classes/"/>"#,
    ];
    assert_eq!(entries, wanted);
    let text = description(&files.into_iter().filter(|(path, _)| path.starts_with('b')).collect());
    assert!(text.contains(r#"path="b &amp; c""#), "{text}");
}

#[test]
fn the_text_about_a_java_name() {
    let hover = |contents: &str| serde_json::from_str::<Hover>(&format!(r#"{{ "contents": {contents} }}"#)).unwrap();
    let method = hover(
        r#"[{ "language": "java", "value": "Box shop.Box.of(int size)" }, "Makes a [Box](jdt://contents/a/b.c/Box.java?=x#1). See [a page](https://a.b/c).", "Source: *[semilla](file:///t/Box.java#6)*"]"#,
    );
    assert_eq!(Java::signature(&method, "of"), "Box shop.Box.of(int size)");
    assert_eq!(Java::documentation(&method), Some("Makes a Box. See [a page](https://a.b/c)."));
    let variable = |text: &str| {
        let hover = hover(&format!(r#"[{{ "language": "java", "value": "{text}" }}, "Source: *semilla*"]"#));
        assert_eq!(Java::documentation(&hover), None);
        let text = Java::signature(&hover, "");
        (Java::names_a_type(&text), text)
    };
    assert_eq!(variable("List<T> rows - Shelf.add(T, int)"), (true, "List<T> rows".to_string()));
    let lambda = "String item - Shelf.names(...).() -> {...} Predicate.test(String)";
    assert_eq!(variable(lambda), (true, "String item".to_string()));
    assert_eq!(variable("int MAX = 10"), (false, "int MAX = 10".to_string()));
    assert!(
        [hover(r#""""#), hover("[]"), hover(r#"{ "kind": "markdown", "value": "" }"#)]
            .iter()
            .all(Hover::is_empty)
    );
}

#[test]
fn the_path_of_a_library_file() {
    let path = |address: &str| Java::library_path(address);
    let list = path("jdt://contents/java.base/java.util/List.java?=semilla/%5C/jdk%3Cjava.util%28List.class").unwrap();
    assert_eq!(list, "/java/java.base/java/util/List.java");
    assert_eq!(path("jdt://contents/a-1.jar/b/C.class?=x").unwrap(), "/java/a-1.jar/b/C.java");
    assert_eq!((path("jdt://contents/../b/C.class?=x"), path("file:///a/b/C.java")), (None, None));
}
