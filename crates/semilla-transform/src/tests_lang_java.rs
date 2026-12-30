//! Each kind of statement on Java code.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "remove the last parameters",
        old: "=== a.java\nclass A {\n  void f(int a, int b, int c) {}\n}\n",
        new: "=== a.java\nclass A {\n  void f(int a) {}\n}\n",
        intent: "rewrite { int b } => { } remove { int c }",
    },
    Case {
        name: "remove each argument",
        old: "=== a.java\nclass A {\n  void f() {\n    g(a, h(1));\n  }\n}\n",
        new: "=== a.java\nclass A {\n  void f() {\n    g();\n  }\n}\n",
        intent: "remove { a } remove { h(1) }",
    },
    Case {
        name: "add and remove interfaces",
        old: "=== a.java\nclass A implements B, C {\n  void f() throws D, E {}\n}\n",
        new: "=== a.java\nclass A implements B, F {\n  void f() throws G, D {}\n}\n",
        intent: "remove { C } add { F } after { B } remove { E } add { G } before { D }",
    },
    Case {
        name: "remove the first interface",
        old: "=== a.java\ninterface A extends B, C {}\n",
        new: "=== a.java\ninterface A extends C {}\n",
        intent: "remove { B }",
    },
    Case {
        name: "replace",
        old: "=== A.java\nclass A {\n  int f(int x) {\n    return g(x, 1);\n  }\n}\n",
        new: "=== A.java\nclass A {\n  int f(int x) {\n    return g(x, 2);\n  }\n}\n",
        intent: "replace { g(x, 1) } => { g(x, 2) }",
    },
    Case {
        name: "rewrite",
        old: "=== A.java\nclass A {\n  void f() {\n    assertEquals(1, a());\n    assertEquals(2, b());\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f() {\n    assertThat(a()).isEqualTo(1);\n    assertThat(b()).isEqualTo(2);\n  }\n}\n",
        intent: "rewrite { assertEquals($a, $b) } => { assertThat($b).isEqualTo($a) }",
    },
    Case {
        name: "add class",
        old: "=== A.java\npackage a;\n\nclass A {}\n",
        new: "=== A.java\npackage a;\n\nclass A {}\n\n/** Why. */\n@Deprecated\npublic final class B<T extends C> extends D<T> implements E, F {\n  private int g = 1;\n\n  B() {\n    super();\n  }\n}\n",
        intent: "add class B",
    },
    Case {
        name: "add method",
        old: "=== A.java\nclass A {\n  int b;\n}\n",
        new: "=== A.java\nclass A {\n  int b;\n\n  /** Gets. */\n  @Override\n  public <T> T get(final String k, int... v) throws IOException {\n    return null;\n  }\n}\n",
        intent: "in class A { add fn get }",
    },
    Case {
        name: "add constructor",
        old: "=== A.java\nclass A {\n  int b;\n}\n",
        new: "=== A.java\nclass A {\n  int b;\n\n  A(int b) {\n    this.b = b;\n  }\n}\n",
        intent: "in class A { add fn A }",
    },
    Case {
        name: "remove method",
        old: "=== A.java\nclass A {\n  void f() {}\n\n  void g() {}\n}\n",
        new: "=== A.java\nclass A {\n  void g() {}\n}\n",
        intent: "remove fn f",
    },
    Case {
        name: "rename",
        old: "=== A.java\nclass A {\n  void f() {}\n\n  void g() {\n    f();\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void h() {}\n\n  void g() {\n    h();\n  }\n}\n",
        intent: "rename fn f => h",
    },
    Case {
        name: "move method",
        old: "=== A.java\nclass A {\n  void f() {\n    a();\n  }\n\n  void g() {}\n}\n",
        new: "=== A.java\nclass A {\n  void g() {}\n\n  void f() {\n    a();\n  }\n}\n",
        intent: "move { void f() … } to after { void g() {} }",
    },
    Case {
        name: "add field",
        old: "=== A.java\nclass A {\n  int b;\n}\n",
        new: "=== A.java\nclass A {\n  int b;\n  static final List<String> C = new ArrayList<>();\n}\n",
        intent: "in class A { add { static final List<String> C = new ArrayList<>(); } }",
    },
    Case {
        name: "remove field",
        old: "=== A.java\nclass A {\n  int b;\n  int c = 1;\n}\n",
        new: "=== A.java\nclass A {\n  int b;\n}\n",
        intent: "remove field c in class A",
    },
    Case {
        name: "interface",
        old: "=== A.java\ninterface A {\n  int f();\n}\n",
        new: "=== A.java\ninterface A {\n  int f();\n\n  default int g() {\n    return 1;\n  }\n}\n",
        intent: "in interface A { add fn g }",
    },
    Case {
        name: "enum",
        old: "=== A.java\nenum E {\n  A,\n  B;\n\n  int f() {\n    return 1;\n  }\n}\n",
        new: "=== A.java\nenum E {\n  A,\n  C(2),\n  B;\n\n  int f() {\n    return 1;\n  }\n}\n",
        intent: "in enum E { add { C(2) } after { A } }",
    },
    Case {
        name: "record",
        old: "=== A.java\nclass A {}\n",
        new: "=== A.java\nclass A {}\n\nrecord B(int c, String d) {\n  B {\n    check(c);\n  }\n}\n",
        intent: "add class B",
    },
    Case {
        name: "import",
        old: "=== A.java\nimport a.B;\n\nclass A {}\n",
        new: "=== A.java\nimport a.B;\nimport static c.D.e;\n\nclass A {}\n",
        intent: "add { import static c.D.e; }",
    },
    Case {
        name: "annotation",
        old: "=== A.java\nclass A {\n  void f() {}\n}\n",
        new: "=== A.java\nclass A {\n  @Test(timeout = 1)\n  void f() {}\n}\n",
        intent: "in class A { add { @Test(timeout = 1) } before { void f() {} } }",
    },
    Case {
        name: "add statement",
        old: "=== A.java\nclass A {\n  void f() {\n    a();\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f() {\n    if (b == null) {\n      throw new C(\"d\");\n    }\n    a();\n  }\n}\n",
        intent: "in fn f { add { if (b == null) { throw new C(\"d\"); } } before { a(); } }",
    },
    Case {
        name: "wrap",
        old: "=== A.java\nclass A {\n  void f() {\n    a();\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f() {\n    try {\n      a();\n    } catch (B | C e) {\n      d(e);\n    }\n  }\n}\n",
        intent: "wrap { a(); } => { try { … } catch (B | C e) { d(e); } }",
    },
    Case {
        name: "switch case",
        old: "=== A.java\nclass A {\n  void f(int x) {\n    switch (x) {\n      case 1:\n        a();\n        break;\n      default:\n        b();\n    }\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f(int x) {\n    switch (x) {\n      case 1:\n        a(2);\n        break;\n      default:\n        b();\n    }\n  }\n}\n",
        intent: "in arm { 1 } { replace { a(); } => { a(2); } }",
    },
    Case {
        name: "switch arrow",
        old: "=== A.java\nclass A {\n  int f(int x) {\n    return switch (x) {\n      case 1 -> 2;\n      default -> 3;\n    };\n  }\n}\n",
        new: "=== A.java\nclass A {\n  int f(int x) {\n    return switch (x) {\n      case 1 -> 2;\n      case 4 -> 5;\n      default -> 3;\n    };\n  }\n}\n",
        intent: "add { case 4 -> 5; }",
    },
    Case {
        name: "lambda",
        old: "=== A.java\nclass A {\n  Runnable a = () -> b();\n}\n",
        new: "=== A.java\nclass A {\n  Runnable a = () -> c();\n}\n",
        intent: "replace { b() } => { c() }",
    },
    Case {
        name: "move a statement to a hole",
        old: "=== A.java\nclass A {\n  void f(boolean a) {\n    if (a) {\n      g();\n      b();\n    }\n    c();\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f(boolean a) {\n    if (a) {\n      g();\n    }\n    c();\n    if (!a) b();\n  }\n}\n",
        intent: "add { if (!a) $b } { move { b(); } to $b }",
    },
    Case {
        name: "move to a variable",
        old: "=== A.java\nclass A {\n  void f() {\n    g(h(1));\n  }\n}\n",
        new: "=== A.java\nclass A {\n  void f() {\n    var x = h(1);\n    g(x);\n  }\n}\n",
        intent: "move { h(1) } => { x } to let x",
    },
    Case {
        name: "doc",
        old: "=== A.java\nclass A {\n  /** Gets a. */\n  void f() {}\n}\n",
        new: "=== A.java\nclass A {\n  /** Gets b. */\n  void f() {}\n}\n",
        intent: "doc fn f",
    },
    Case {
        name: "comment",
        old: "=== A.java\nclass A {\n  // one\n  void f() {}\n}\n",
        new: "=== A.java\nclass A {\n  // two\n  void f() {}\n}\n",
        intent: "comment \"one\" => \"// two\"",
    },
    Case {
        name: "text block",
        old: "=== A.java\nclass A {\n  String a = \"\"\"\n      b\n      \"\"\";\n}\n",
        new: "=== A.java\nclass A {\n  String a = \"\"\"\n      c\n      \"\"\";\n}\n",
        intent: "replace { String a = \"\"\"\n      b\n      \"\"\"; } => { String a = \"\"\"\n      c\n      \"\"\"; }",
    },
];

#[test]
fn each_statement_is_accepted() {
    Case::accept(CASES);
}
