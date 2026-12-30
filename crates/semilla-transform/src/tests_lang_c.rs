//! Each kind of statement on C and C++ code.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "a run takes the end of its last statement",
        old: "=== a.c\nint f(int a) {\n  if (a)\n    return 1;\n  return 0;\n}\n",
        new: "=== a.c\nstatic int g(int a, int d) {\n  if (a)\n    return 1;\n  return 0;\n}\n",
        intent: "replace { int f($..p) { $..b } } => { static int g($..p, int d) { $..b } }",
    },
    Case {
        name: "a run that NEW writes two times",
        old: "=== a.c\nvoid f(int a) {\n  if (a) {\n    x(a);\n  }\n}\n",
        new: "=== a.c\nvoid f(int a) {\n  if (a) {\n    if (b) {\n      x(a);\n    } else {\n      x(a);\n    }\n  }\n}\n",
        intent: "replace { if (a) { $..d } } => { if (a) { if (b) { $..d } else { $..d } } }",
    },
    Case {
        name: "a run with its `;` in NEW",
        old: "=== a.c\nvoid f(int a) {\n  if (a) {\n    x();\n  }\n}\n",
        new: "=== a.c\nvoid f(int a) {\n  if (a) {\n    x();\n    y();\n  }\n}\n",
        intent: "replace { if (a) { $..c } } => { if (a) { $..c; y(); } }",
    },
    Case {
        name: "a run inside a copy",
        old: "=== a.c\nvoid f(int a) {\n  if (a) {\n    x();\n  }\n}\n",
        new: "=== a.c\nvoid f(int a) {\n  if (a) {\n    x();\n  }\n}\nvoid g(int a) {\n  y();\n  if (a) {\n    x();\n  }\n}\n",
        intent: "copy fn f to g { replace { if (a) { $..c } } => { y(); if (a) { $..c } } }",
    },
    Case {
        name: "remove the last parameter",
        old: "=== a.c\nint f(int a, int b) {\n  return g(a, b);\n}\n",
        new: "=== a.c\nint f(int a) {\n  return g(a);\n}\n",
        intent: "remove { int b } remove { b }",
    },
    Case {
        name: "change base classes",
        old: "=== a.cc\nclass A : public B, public C {};\n",
        new: "=== a.cc\nclass A : public B, private D {};\n",
        intent: "remove { public C } add { private D } after { public B }",
    },
    Case {
        name: "add an initializer",
        old: "=== a.cc\nA::A() : a(1) {}\nB::B() : a(1), b(2) {}\n",
        new: "=== a.cc\nA::A() : a(1), b(2) {}\nB::B() : a(1) {}\n",
        intent: "in fn A::A { add { b(2) } after { a(1) } } in fn B::B { remove { b(2) } }",
    },
    Case {
        name: "change the captures of a lambda",
        old: "=== a.cc\nvoid f() {\n  auto g = [a, b](int c) { return c; };\n}\n",
        new: "=== a.cc\nvoid f() {\n  auto g = [&d, a](int c) { return c; };\n}\n",
        intent: "remove { b } add { &d } before { a }",
    },
    Case {
        name: "replace",
        old: "=== a.c\nint f(int x) {\n  return g(x, 1);\n}\n",
        new: "=== a.c\nint f(int x) {\n  return g(x, 2);\n}\n",
        intent: "replace { g(x, 1) } => { g(x, 2) }",
    },
    Case {
        name: "rewrite",
        old: "=== a.c\nvoid f(void) {\n  free(a);\n  free(b->c);\n}\n",
        new: "=== a.c\nvoid f(void) {\n  drop(&a);\n  drop(&b->c);\n}\n",
        intent: "rewrite { free($a) } => { drop(&$a) }",
    },
    Case {
        name: "add fn",
        old: "=== a.c\n#include <a.h>\n\nint f(void);\n",
        new: "=== a.c\n#include <a.h>\n\nint f(void);\n\n/* Why. */\nstatic const char *g(struct a *b, int c[2], ...) {\n  return b->d;\n}\n",
        intent: "add fn g",
    },
    Case {
        name: "replace fn with a prototype",
        old: "=== a.c\nint f(int a);\n\nint f(int a) {\n  return a;\n}\n",
        new: "=== a.c\nint f(int a);\n\nint f(int a) {\n  return a + 1;\n}\n",
        intent: "in fn f { replace { return a; } => { return a + 1; } }",
    },
    Case {
        name: "remove fn with a prototype",
        old: "=== a.h\nint f(int a);\n=== a.c\nint f(int a) {\n  return a;\n}\nint g;\n",
        new: "=== a.h\nint f(int a);\n=== a.c\nint g;\n",
        intent: "remove fn f",
    },
    Case {
        name: "inline fn with a prototype in a class",
        old: "=== a.cc\nclass A {\n  void f();\n  void g();\n};\nvoid A::f() {\n  a();\n  b();\n}\nvoid A::g() {\n  f();\n}\n",
        new: "=== a.cc\nclass A {\n  void g();\n};\nvoid A::g() {\n  a();\n  b();\n}\n",
        intent: "remove { void f(); } inline fn f into { f(); }",
    },
    Case {
        name: "extract with a prototype in a class",
        old: "=== a.cc\nclass A {\n  void g();\n};\nvoid A::g() {\n  a();\n  b();\n}\n",
        new: "=== a.cc\nclass A {\n  void g();\n  void f();\n};\nvoid A::g() {\n  f();\n}\nvoid A::f() {\n  a();\n  b();\n}\n",
        intent: "add { void f(); } move { a(); b(); } => { f(); } to fn f",
    },
    Case {
        name: "move into a function with a prototype",
        old: "=== a.h\nint f(int a);\nint g(int a);\n=== a.c\nint f(int a) {\n  b(a);\n  return a;\n}\nint g(int a) {\n  return a;\n}\n",
        new: "=== a.h\nint f(int a);\nint g(int a);\n=== a.c\nint f(int a) {\n  return a;\n}\nint g(int a) {\n  b(a);\n  return a;\n}\n",
        intent: "in fn f { move { b(a); } to fn g }",
    },
    Case {
        name: "methods of one name",
        old: "=== a.cc\nint A::f() {\n  return 1;\n}\nint n::B<T>::f() {\n  return 1;\n}\nint f() {\n  return 1;\n}\nA::~A() { a(); }\n",
        new: "=== a.cc\nint A::f() {\n  return 2;\n}\nint n::B<T>::f() {\n  return 3;\n}\nint f() {\n  return 1;\n}\nA::~A() { b(); }\n",
        intent: "in fn A::f { replace { 1 } => { 2 } } in fn n::B::f { replace { 1 } => { 3 } } in fn A::~A { replace { a() } => { b() } }",
    },
    Case {
        name: "extract from a method with a twin",
        old: "=== a.cc\nvoid A::f() {\n  x();\n}\nvoid B::f() {\n  a();\n  b();\n}\nvoid B::g() {}\n",
        new: "=== a.cc\nvoid A::f() {\n  x();\n}\nvoid B::f() {\n  h();\n}\nvoid B::h() {\n  a();\n  b();\n}\nvoid B::g() {}\n",
        intent: "move { a(); b(); } => { h(); } to fn B::h",
    },
    Case {
        name: "remove fn",
        old: "=== a.c\nint f(void) { return 1; }\n\nint g(void) { return 2; }\n",
        new: "=== a.c\nint g(void) { return 2; }\n",
        intent: "remove fn f",
    },
    Case {
        name: "rename",
        old: "=== a.c\nstatic int f(void) { return 1; }\n\nint g(void) { return f(); }\n",
        new: "=== a.c\nstatic int h(void) { return 1; }\n\nint g(void) { return h(); }\n",
        intent: "rename fn f => h",
    },
    Case {
        name: "move fn",
        old: "=== a.c\nint f(void) { return a(); }\n\nint g(void) { return b(); }\n",
        new: "=== a.c\nint g(void) { return b(); }\n\nint f(void) { return a(); }\n",
        intent: "move { int f(void) … } to after { int g(void) … }",
    },
    Case {
        name: "add struct",
        old: "=== a.c\nint a;\n",
        new: "=== a.c\nint a;\n\nstruct b {\n  int c;\n  union { int d; float e; } f;\n  unsigned g : 3;\n};\n",
        intent: "add struct b",
    },
    Case {
        name: "add field",
        old: "=== a.c\nstruct a {\n  int b;\n};\n",
        new: "=== a.c\nstruct a {\n  int b;\n  char *c;\n};\n",
        intent: "in struct a { add { char *c; } }",
    },
    Case {
        name: "remove field",
        old: "=== a.c\nstruct a {\n  int b;\n  char *c;\n};\n",
        new: "=== a.c\nstruct a {\n  int b;\n};\n",
        intent: "remove field c in struct a",
    },
    Case {
        name: "enum",
        old: "=== a.c\nenum a {\n  B,\n  C\n};\n",
        new: "=== a.c\nenum a {\n  B,\n  D = 4,\n  C\n};\n",
        intent: "in enum a { add { D = 4 } after { B } }",
    },
    Case {
        name: "typedef",
        old: "=== a.c\ntypedef int a;\n",
        new: "=== a.c\ntypedef int a;\ntypedef void (*b)(int, char *);\n",
        intent: "add type b",
    },
    Case {
        name: "add var",
        old: "=== a.c\nint a = 1;\n",
        new: "=== a.c\nint a = 1;\nstatic const int b[] = {1, 2};\n",
        intent: "add var b",
    },
    Case {
        name: "include",
        old: "=== a.c\n#include <a.h>\n",
        new: "=== a.c\n#include <a.h>\n#include \"b/c.h\"\n",
        intent: "add { #include \"b/c.h\" }",
    },
    Case {
        name: "define",
        old: "=== a.c\n#define A 1\n",
        new: "=== a.c\n#define A 1\n#define B(x) ((x) + A)\n",
        intent: "add macro B",
    },
    Case {
        name: "change a define",
        old: "=== a.c\n#define A(x) ((x) + 1)\nint a = A(2);\n",
        new: "=== a.c\n#define A(x) ((x) + 3)\nint a = A(2);\n",
        intent: "in macro A { replace { 1 } => { 3 } }",
    },
    Case {
        name: "add if",
        old: "=== a.c\nint a;\nint b;\n",
        new: "=== a.c\nint a;\n#ifdef C\nint b;\n#endif\n",
        intent: "add { #ifdef C } before { int b; } add { #endif } after { int b; }",
    },
    Case {
        name: "wrap with a directive",
        old: "=== a.c\nvoid f(void) {\n  a();\n  b();\n}\n",
        new: "=== a.c\nvoid f(void) {\n#if A > 1\n  a();\n#else\n  c();\n#endif\n  b();\n}\n",
        intent: "wrap { a(); } => {\n#if A > 1\n…\n#else\nc();\n#endif\n}",
    },
    Case {
        name: "replace before a directive",
        old: "=== a.c\nvoid f(void) {\n#if A\n  a();\n#else\n  b();\n#endif\n}\n",
        new: "=== a.c\nvoid f(void) {\n#if A\n  while (c) a();\n#else\n  return;\n#endif\n}\n",
        intent: "replace { a(); } => { while (c) a(); } replace { b(); } => { return; }",
    },
    Case {
        name: "add statement",
        old: "=== a.c\nint f(int *a) {\n  return *a;\n}\n",
        new: "=== a.c\nint f(int *a) {\n  if (!a)\n    goto end;\n  return *a;\nend:\n  return 0;\n}\n",
        intent: "in fn f { add { if (!a) goto end; } before { return *a; } add { end: return 0; } after { return *a; } }",
    },
    Case {
        name: "wrap",
        old: "=== a.c\nvoid f(void) {\n  a();\n}\n",
        new: "=== a.c\nvoid f(void) {\n  while (b--) {\n    a();\n  }\n}\n",
        intent: "wrap { a(); } => { while (b--) { … } }",
    },
    Case {
        name: "switch case",
        old: "=== a.c\nvoid f(int x) {\n  switch (x) {\n  case 1:\n    a();\n    break;\n  default:\n    b();\n  }\n}\n",
        new: "=== a.c\nvoid f(int x) {\n  switch (x) {\n  case 1:\n    a(2);\n    break;\n  default:\n    b();\n  }\n}\n",
        intent: "in arm { 1 } { replace { a(); } => { a(2); } }",
    },
    Case {
        name: "macro in a declaration",
        old: "=== a.c\nAPI(char *) f(void);\n",
        new: "=== a.c\nAPI(char *) f(void);\nAPI(int) g(char *a);\n",
        intent: "add fn g",
    },
    Case {
        name: "doc",
        old: "=== a.c\n/** Gets a. */\nint f(void);\n",
        new: "=== a.c\n/** Gets b. */\nint f(void);\n",
        intent: "doc fn f",
    },
    Case {
        name: "comment",
        old: "=== a.c\nvoid f(void) {\n  a(); /* one */\n}\n",
        new: "=== a.c\nvoid f(void) {\n  a(); /* two */\n}\n",
        intent: "comment \"one\" => \"/* two */\"",
    },
    Case {
        name: "class",
        old: "=== a.cc\nnamespace a {\nint b;\n}\n",
        new: "=== a.cc\nnamespace a {\nint b;\n\ntemplate <typename T>\nclass C final : public D<T>, private E {\n public:\n  explicit C(int f) : g_(f) {}\n  ~C() override = default;\n  T get() const noexcept { return g_; }\n\n private:\n  T g_ = 1;\n};\n}\n",
        intent: "in namespace a { add class C }",
    },
    Case {
        name: "add member",
        old: "=== a.cc\nclass A {\n public:\n  int f();\n\n private:\n  int b_;\n};\n",
        new: "=== a.cc\nclass A {\n public:\n  int f();\n  bool empty() const { return b_ == 0; }\n\n private:\n  int b_;\n};\n",
        intent: "in class A { add fn empty }",
    },
    Case {
        name: "replace a method",
        old: "=== a.cc\nint A::f() const {\n  return 1;\n}\n",
        new: "=== a.cc\nint A::f() const {\n  return 2;\n}\n",
        intent: "in fn f { replace { 1 } => { 2 } }",
    },
    Case {
        name: "operator",
        old: "=== a.cc\nstruct A {\n  int b;\n};\n",
        new: "=== a.cc\nstruct A {\n  int b;\n  bool operator==(const A& c) const { return b == c.b; }\n};\n",
        intent: "in struct A { add { bool operator==(const A& c) const { return b == c.b; } } }",
    },
    Case {
        name: "lambda",
        old: "=== a.cc\nauto f = [&](int a) { return a + b; };\n",
        new: "=== a.cc\nauto f = [&](int a) { return a - b; };\n",
        intent: "replace { a + b } => { a - b }",
    },
    Case {
        name: "range loop",
        old: "=== a.cc\nvoid f() {\n  for (int i = 0; i < a.size(); ++i) g(a[i]);\n}\n",
        new: "=== a.cc\nvoid f() {\n  for (const auto& b : a) g(b);\n}\n",
        intent: "replace fn f",
    },
    Case {
        name: "try",
        old: "=== a.cc\nvoid f() {\n  a();\n}\n",
        new: "=== a.cc\nvoid f() {\n  try {\n    a();\n  } catch (const B& e) {\n    c(e);\n  }\n}\n",
        intent: "wrap { a(); } => { try { … } catch (const B& e) { c(e); } }",
    },
    Case {
        name: "using",
        old: "=== a.cc\nusing a::b;\n",
        new: "=== a.cc\nusing a::b;\nusing c = std::vector<int>;\n",
        intent: "add type c",
    },
    Case {
        name: "raw string",
        old: "=== a.cc\nauto a = R\"x(b\n)\")x\";\n",
        new: "=== a.cc\nauto a = R\"x(c\n)\")x\";\n",
        intent: "replace { R\"x(b\n)\")x\" } => { R\"x(c\n)\")x\" }",
    },
    Case {
        name: "template",
        old: "=== a.cc\ntemplate <typename T, typename U = int>\nT f(U a) { return T(a); }\n",
        new: "=== a.cc\ntemplate <typename T, typename U = long>\nT f(U a) { return T(a); }\n",
        intent: "replace { typename U = int } => { typename U = long }",
    },
];

#[test]
fn each_statement_is_accepted() {
    Case::accept(CASES);
}

/// A line break ends a directive, and it is no change at each other place.
#[test]
fn the_line_break_of_a_directive_is_code() {
    let equal = |old: &str, new: &str| Case::check((&format!("=== a.c\n{old}"), &format!("=== a.c\n{new}")), "").0;
    assert!(equal("int f(int a,\n      int b);\n", "int f(int a, int b);\n"));
    assert!(equal("#define A(x) \\\n  (x)\n", "#define A(x) (x)\n"));
    assert!(!equal("#define A 1\nint b;\n", "#define A 1 int b;\n"));
    assert!(!equal("#ifdef A\nint b;\n#endif\n", "int b;\n"));
}

/// The branches of a `#if` that open one block two times are tokens of the function.
#[test]
fn a_change_in_a_branch_of_a_directive_is_seen() {
    let file = |value: u8| {
        format!("=== a.c\nint f(int a) {{\n#ifdef B\n  if (a) {{\n#else\n  if (a > {value}) {{\n#endif\n    g();\n  }}\n  return 0;\n}}\n")
    };
    assert!(!Case::check((&file(1), &file(2)), "").0);
    let (accepted, report) = Case::check((&file(1), &file(2)), "in fn f { replace { 1 } => { 2 } }");
    assert!(accepted, "{report}");
}
