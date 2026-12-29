//! Statements that name a node: a field, a method that is a property, a name with other signs, and a
//! whole statement or type with no `;`.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "add a field of Java",
        old: "=== a.java\nclass A {\n  int a = 1;\n}\n",
        new: "=== a.java\nclass A {\n  int a = 1;\n  final int b = f();\n}\n",
        intent: "in class A { add field b }",
    },
    Case {
        name: "add a field of TypeScript",
        old: "=== a.ts\nclass A {\n  a = 1;\n}\n",
        new: "=== a.ts\nclass A {\n  a = 1;\n  b: number = f();\n}\n",
        intent: "in class A { add field b }",
    },
    Case {
        name: "add a field and a variant of Rust",
        old: "=== a.rs\nstruct A {\n    a: u8,\n}\nenum B {\n    C,\n}\n",
        new: "=== a.rs\nstruct A {\n    a: u8,\n    b: u8,\n}\nenum B {\n    C,\n    D,\n}\n",
        intent: "add field b in struct A add variant D",
    },
    Case {
        name: "add a field and a variant of C",
        old: "=== a.c\nstruct A {\n  int a;\n};\nenum B { C };\n",
        new: "=== a.c\nstruct A {\n  int a;\n  int *b;\n};\nenum B { C, D };\n",
        intent: "add field b in struct A add variant D",
    },
    Case {
        name: "add a field of Go",
        old: "=== a.go\npackage a\n\ntype A struct {\n	a int\n}\n",
        new: "=== a.go\npackage a\n\ntype A struct {\n	a int\n	b int\n}\n",
        intent: "add field b in struct A",
    },
    Case {
        name: "a method that is a property of an object",
        old: "=== a.js\nX.prototype = {\n  append: function (a) {\n    b(a);\n  },\n  c: function (a) {\n    b(a);\n  }\n};\n",
        new: "=== a.js\nX.prototype = {\n  append: function (a) {\n    d(a);\n  },\n  e: () => 1\n};\n",
        intent: "in fn append { replace { b(a) } => { d(a) } } remove fn c add fn e",
    },
    Case {
        name: "a method with a name in brackets",
        old: "=== a.js\nclass A {\n  [kFoo.a](a) {\n    b(a);\n  }\n  [kBar](a) {\n    b(a);\n  }\n}\n",
        new: "=== a.js\nclass A {\n  [kFoo.a](a) {\n    c(a);\n  }\n}\n",
        intent: "in fn [kFoo.a] { replace { b(a) } => { c(a) } } remove fn [kBar]",
    },
    Case {
        name: "add a call with no end",
        old: "=== a.js\nf(1);\n",
        new: "=== a.js\nf(1);\ntest('x', f);\n",
        intent: "add { test('x', …) }",
    },
    Case {
        name: "add a struct in a class of C++",
        old: "=== a.cpp\nclass A {\n  int a;\n};\n",
        new: "=== a.cpp\nclass A {\n  int a;\n  struct T {\n    int b;\n  };\n};\n",
        intent: "add struct T",
    },
    Case {
        name: "a name that starts with two dollars",
        old: "=== a.js\nf(1);\n",
        new: "=== a.js\nf(1);\nvar $$it = $b;\n",
        intent: "add { var $$$$it = $$b; }",
    },
    Case {
        name: "a file of JavaScript that becomes TypeScript",
        old: "=== a.js\nfunction f(a) {\n  var b = a;\n  return b;\n}\n",
        new: "=== a.ts\nfunction f(a: number): number {\n  const b = a;\n  return b;\n}\n",
        intent: "file \"a.js\" => \"a.ts\" { replace { function f(a) { $..b } } => { function f(a: number): number { $..b } } replace { var b = a; } => { const b = a; } }",
    },
];

#[test]
fn a_statement_names_each_node_that_the_languages_can_name() {
    Case::accept(CASES);
}
