//! The code of C and C++ that no grammar reads: the macros, and the lines of the preprocessor.

use crate::lang::{Lang, marks};
use crate::rs::{SyntaxKind, SyntaxNode};

/// The tree of a source with no syntax error. Each byte of the source is in one token.
fn tree(text: &str) -> SyntaxNode {
    let marked = marks::mark(Lang::Cpp, text);
    assert_eq!(marks::strip(&marked), text);
    let parsed = Lang::Cpp.parse(&marked);
    assert_eq!(parsed.errors, Vec::new(), "{text}");
    assert_eq!(parsed.root.text().to_string(), marked);
    parsed.root
}

/// The text of each item of a file, on one line.
fn items(text: &str) -> Vec<String> {
    let line = |node: SyntaxNode| marks::strip(&node.text().to_string()).split_whitespace().collect::<Vec<_>>().join(" ");
    tree(text).children().map(line).collect()
}

#[test]
fn a_macro_belongs_to_the_declaration_on_its_line() {
    assert_eq!(items("API(char *) name(int a);\nint b;\n"), ["API(char *) name(int a);", "int b;"]);
    assert_eq!(
        items("API_EXPORT int f(void) {\n  return 1;\n}\n"),
        ["API_EXPORT int f(void) { return 1; }"]
    );
}

#[test]
fn a_macro_on_its_own_line_is_a_statement() {
    assert_eq!(
        items("BEGIN_NAMESPACE\nnamespace a {\nint b;\n}\nEND_NAMESPACE\n"),
        ["BEGIN_NAMESPACE", "namespace a { int b; }", "END_NAMESPACE"]
    );
}

#[test]
fn a_macro_can_give_the_elements_of_a_list() {
    let shape = |text: &str| {
        let strings = tree(text)
            .descendants_with_tokens()
            .filter(|part| part.kind() == SyntaxKind::STRING)
            .count();
        (items(text).len(), strings)
    };
    let after_directive = "int l[] = {\n  F(a),\n#define F(b) c\nOTHERS\n#undef F\n  G(b),\n  \"c\",\n};\n";
    assert_eq!(shape("int l[] = {\n  F(a),\nOTHERS\n#undef F\n  G(b),\n  \"c\",\n};\n"), (1, 1));
    assert_eq!(shape(after_directive), (1, 1));
}

#[test]
fn the_lines_of_a_directive_between_items_are_items() {
    assert_eq!(
        items("#ifdef A\nint b;\n#else\nint c;\n#endif\n"),
        ["#ifdef A", "int b;", "#else", "int c;", "#endif"]
    );
}

#[test]
fn a_directive_in_a_statement_keeps_the_statement_whole() {
    let branches = "int f(int a) {\n#ifdef B\n  if (a) {\n#else\n  if (!a) {\n#endif\n    g();\n  }\n  return 0;\n}\n";
    let list = "enum a {\n  B,\n#ifdef C\n  D,\n#endif\n  E\n};\n";
    assert_eq!([items(branches).len(), items(list).len()], [1, 1]);
}

/// An edit can put a directive after other code on one line: the mark at the end of a line stands
/// for the line break.
#[test]
fn a_directive_ends_with_its_mark() {
    let marked = format!("#include <a.h>{} #define B(c) (c + 1){} int d;", marks::END, marks::END);
    let parsed = Lang::C.parse(&marked);
    assert_eq!(parsed.errors, Vec::new());
    let kinds: Vec<SyntaxKind> = parsed.root.children().map(|node| node.kind()).collect();
    assert_eq!(kinds, [SyntaxKind::USE, SyntaxKind::MACRO_RULES, SyntaxKind::STATIC]);
}

#[test]
fn a_pointer_to_a_member_is_code() {
    let calls = ["(a->*b)(c);", "a->*(b->c)(d);", "a.*(b.c)(d);", "int d = a-- > *(b);"];
    for call in calls {
        assert_eq!(items(&format!("void f() {{ {call} }}\n")).len(), 1);
    }
}

/// The body of the macro has the `;`, and no other statement can leave it out.
#[test]
fn a_macro_as_a_statement_needs_no_end() {
    assert_eq!(items("void f() {\n  if (a) LOG(b)\n  for_each(c, d) { e(); }\n}\n").len(), 1);
    let errors = |text: &str| Lang::C.parse(&marks::mark(Lang::C, text)).errors.len();
    assert_eq!(errors("void f() { a = 1 }\n"), 1);
}

#[test]
fn a_body_of_one_statement_is_a_block() {
    let bodies = [
        "for (;;) a();",
        "for (int b : c) a();",
        "if (b) a(); else c();",
        "while (b) a();",
        "do a(); while (b);",
    ];
    let blocks = |body: &str| {
        tree(&format!("void f() {{ {body} }}\n"))
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::BLOCK_EXPR)
            .count()
    };
    assert_eq!(bodies.map(blocks), [2, 2, 3, 2, 2]);
}

#[test]
fn an_include_names_a_file() {
    let name = |text: &str| text[Lang::C.import_name(text).unwrap()].to_string();
    assert_eq!(name("\"kit/box.h\""), "box.h");
    assert_eq!(name("\"box.h\""), "box.h");
    assert_eq!(name("<sys/stat.h>"), "stat.h");
    assert_eq!(name("<vector>"), "vector");
}

#[test]
fn a_header_of_the_standard_library_has_no_extension() {
    assert_eq!(Lang::of_path("/include/c++/14/vector"), Some(Lang::Cpp));
    assert_eq!(Lang::of_path("/include/c++/14/bits/stl_vector.h"), Some(Lang::Cpp));
    assert_eq!(Lang::of_path("Makefile"), None);
}
