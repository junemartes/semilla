//! Each kind of statement on Go code.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "a doc of more lines",
        old: "=== a.go\npackage a\n\n// A.\nfunc f() {}\n",
        new: "=== a.go\npackage a\n\n// B.\n// C.\nfunc f() {}\n",
        intent: "doc fn f",
    },
    Case {
        name: "move a statement to a hole on its own line",
        old: "=== a.go\npackage a\n\nfunc g() {\n\tif x() {\n\t\ty()\n\t}\n\tz()\n}\n",
        new: "=== a.go\npackage a\n\nfunc g() {\n}\n\nfunc f() int {\n\tif x() {\n\t\ty()\n\t}\n\tz()\n\treturn 1\n}\n",
        intent: "add { func f() int { $a\n$b\nreturn 1 } } { move { if x() { … } } to $a move { z() } to $b }",
    },
    Case {
        name: "replace",
        old: "=== a.go\npackage a\n\nfunc f(x int) int {\n\treturn g(x, 1)\n}\n",
        new: "=== a.go\npackage a\n\nfunc f(x int) int {\n\treturn g(x, 2)\n}\n",
        intent: "replace { g(x, 1) } => { g(x, 2) }",
    },
    Case {
        name: "rewrite",
        old: "=== a.go\npackage a\n\nfunc f() {\n\tlog.Printf(\"a\", 1)\n\tlog.Printf(\"b\", 2)\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\tslog.Info(\"a\", 1)\n\tslog.Info(\"b\", 2)\n}\n",
        intent: "rewrite { log.Printf($a, $b) } => { slog.Info($a, $b) }",
    },
    Case {
        name: "add fn",
        old: "=== a.go\npackage a\n\nfunc f() {}\n",
        new: "=== a.go\npackage a\n\nfunc f() {}\n\n// g adds.\nfunc g[T any](a, b T, c ...int) (n int, err error) {\n\treturn 1, nil\n}\n",
        intent: "add fn g",
    },
    Case {
        name: "add method",
        old: "=== a.go\npackage a\n\ntype A struct{}\n",
        new: "=== a.go\npackage a\n\ntype A struct{}\n\nfunc (a *A) Get(k string) int { return a.m[k] }\n",
        intent: "add fn Get",
    },
    Case {
        name: "remove fn",
        old: "=== a.go\npackage a\n\nfunc f() {}\n\nfunc g() {}\n",
        new: "=== a.go\npackage a\n\nfunc g() {}\n",
        intent: "remove fn f",
    },
    Case {
        name: "rename",
        old: "=== a.go\npackage a\n\nfunc f() int { return 1 }\n\nvar x = f()\n",
        new: "=== a.go\npackage a\n\nfunc h() int { return 1 }\n\nvar x = h()\n",
        intent: "rename fn f => h",
    },
    Case {
        name: "rename at a variadic parameter",
        old: "=== a.go\npackage a\n\ntype A interface{}\n\nfunc f(b ...A) A { return b[0] }\n",
        new: "=== a.go\npackage a\n\ntype B interface{}\n\nfunc f(b ...B) B { return b[0] }\n",
        intent: "rename interface A => B",
    },
    Case {
        name: "methods of one name",
        old: "=== a.go\npackage a\n\nfunc (a *A) f() int {\n\treturn 1\n}\n\nfunc (b B[T]) f() int {\n\treturn 1\n}\n",
        new: "=== a.go\npackage a\n\nfunc (a *A) f() int {\n\treturn 2\n}\n\nfunc (b B[T]) f() int {\n\treturn 3\n}\n\nfunc (c C) f() int {\n\treturn 4\n}\n",
        intent: "in fn A.f { replace { 1 } => { 2 } } in fn B.f { replace { 1 } => { 3 } } add fn C.f",
    },
    Case {
        name: "move fn",
        old: "=== a.go\npackage a\n\nfunc f() { a() }\n\nfunc g() { b() }\n",
        new: "=== a.go\npackage a\n\nfunc g() { b() }\n\nfunc f() { a() }\n",
        intent: "move { func f() … } to after { func g() … }",
    },
    Case {
        name: "add struct",
        old: "=== a.go\npackage a\n\nvar x int\n",
        new: "=== a.go\npackage a\n\nvar x int\n\n// A is a point.\ntype A struct {\n\tB\n\tc, d int `json:\"c\"`\n}\n",
        intent: "add struct A",
    },
    Case {
        name: "add field",
        old: "=== a.go\npackage a\n\ntype A struct {\n\tb int\n}\n",
        new: "=== a.go\npackage a\n\ntype A struct {\n\tb int\n\t// c is why.\n\t// And more.\n\tc *C\n}\n",
        intent: "in struct A { add {\n// c is why.\n// And more.\nc *C\n} }",
    },
    Case {
        name: "remove field",
        old: "=== a.go\npackage a\n\ntype A struct {\n\tb int\n\tc string\n}\n",
        new: "=== a.go\npackage a\n\ntype A struct {\n\tb int\n}\n",
        intent: "remove field c in struct A",
    },
    Case {
        name: "add interface",
        old: "=== a.go\npackage a\n\ntype A int\n",
        new: "=== a.go\npackage a\n\ntype A int\n\ntype B interface {\n\tC\n\tGet(k string) (int, error)\n}\n",
        intent: "add interface B",
    },
    Case {
        name: "add to interface",
        old: "=== a.go\npackage a\n\ntype B interface {\n\tGet(k string) int\n}\n",
        new: "=== a.go\npackage a\n\ntype B interface {\n\tGet(k string) int\n\tSet(k string, v int)\n}\n",
        intent: "in interface B { add fn Set }",
    },
    Case {
        name: "import group",
        old: "=== a.go\npackage a\n\nimport (\n\t\"fmt\"\n)\n",
        new: "=== a.go\npackage a\n\nimport (\n\t\"errors\"\n\t\"fmt\"\n)\n",
        intent: "add { \"errors\" }",
    },
    Case {
        name: "const iota",
        old: "=== a.go\npackage a\n\nconst (\n\tA = iota\n\tB\n)\n",
        new: "=== a.go\npackage a\n\nconst (\n\tA = iota\n\tC\n\tB\n)\n",
        intent: "add { C } after { A = iota }",
    },
    Case {
        name: "add var",
        old: "=== a.go\npackage a\n\nvar x = 1\n",
        new: "=== a.go\npackage a\n\nvar x = 1\nvar y map[string]int\n",
        intent: "add var y",
    },
    Case {
        name: "add if err",
        old: "=== a.go\npackage a\n\nfunc f() error {\n\ta, err := g()\n\treturn h(a)\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() error {\n\ta, err := g()\n\tif err != nil {\n\t\treturn err\n\t}\n\treturn h(a)\n}\n",
        intent: "in fn f { add { if err != nil { return err } } after { a, err := g() } }",
    },
    Case {
        name: "wrap",
        old: "=== a.go\npackage a\n\nfunc f() {\n\ta()\n\tb()\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\tif c {\n\t\ta()\n\t}\n\tb()\n}\n",
        intent: "wrap { a() } => { if c { … } }",
    },
    Case {
        name: "move to a variable",
        old: "=== a.go\npackage a\n\nfunc f() {\n\tg(h(1))\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\tx := h(1)\n\tg(x)\n}\n",
        intent: "move { h(1) } => { x } to let x",
    },
    Case {
        name: "switch case",
        old: "=== a.go\npackage a\n\nfunc f(x int) {\n\tswitch x {\n\tcase 1:\n\t\ta()\n\tdefault:\n\t\tb()\n\t}\n}\n",
        new: "=== a.go\npackage a\n\nfunc f(x int) {\n\tswitch x {\n\tcase 1:\n\t\ta(2)\n\tdefault:\n\t\tb()\n\t}\n}\n",
        intent: "in arm { 1 } { replace { a() } => { a(2) } }",
    },
    Case {
        name: "add case",
        old: "=== a.go\npackage a\n\nfunc f(x int) {\n\tswitch x {\n\tcase 1:\n\t\ta()\n\t}\n}\n",
        new: "=== a.go\npackage a\n\nfunc f(x int) {\n\tswitch x {\n\tcase 1:\n\t\ta()\n\tcase 2:\n\t\tb()\n\t}\n}\n",
        intent: "add { case 2: b() }",
    },
    Case {
        name: "range and defer",
        old: "=== a.go\npackage a\n\nfunc f(x []int) {\n\tfor _, a := range x {\n\t\tdefer g(a)\n\t}\n}\n",
        new: "=== a.go\npackage a\n\nfunc f(x []int) {\n\tfor i := range x {\n\t\tgo g(x[i])\n\t}\n}\n",
        intent: "in fn f { replace { _, a := range x } => { i := range x } replace { defer g(a) } => { go g(x[i]) } }",
    },
    Case {
        name: "select",
        old: "=== a.go\npackage a\n\nfunc f() {\n\tselect {\n\tcase a := <-c:\n\t\tg(a)\n\t}\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\tselect {\n\tcase a := <-c:\n\t\tg(a)\n\tcase <-d:\n\t\treturn\n\t}\n}\n",
        intent: "add { case <-d: return }",
    },
    Case {
        name: "literal",
        old: "=== a.go\npackage a\n\nvar x = A{b: 1, c: []int{1, 2}}\n",
        new: "=== a.go\npackage a\n\nvar x = A{b: 1, d: 3, c: []int{1, 2}}\n",
        intent: "add { d: 3 } after { b: 1 }",
    },
    Case {
        name: "doc",
        old: "=== a.go\npackage a\n\n// f is a.\nfunc f() {}\n",
        new: "=== a.go\npackage a\n\n// f is b.\nfunc f() {}\n",
        intent: "doc fn f",
    },
    Case {
        name: "comment",
        old: "=== a.go\npackage a\n\nfunc f() {\n\t// one\n\ta()\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\t// two\n\ta()\n}\n",
        intent: "comment \"one\" => \"// two\"",
    },
    Case {
        name: "a run whose last statement ends at a line break",
        old: "=== a.go\npackage a\n\nfunc f() {\n\tif a {\n\t\tb()\n\t\treturn\n\t}\n\tc()\n}\n",
        new: "=== a.go\npackage a\n\nfunc f() {\n\tif d {\n\t\tif a {\n\t\t\tb()\n\t\t\treturn\n\t\t} else {\n\t\t\te()\n\t\t}\n\t}\n\tc()\n}\n",
        intent: "replace { if a { $..b } } => { if d { if a { $..b } else { e() } } }",
    },
    Case {
        name: "raw string",
        old: "=== a.go\npackage a\n\nvar x = `a\nb`\n",
        new: "=== a.go\npackage a\n\nvar x = `a\nc`\n",
        intent: "replace { `a\nb` } => { `a\nc` }",
    },
];

#[test]
fn each_statement_is_accepted() {
    Case::accept(CASES);
}

/// A `;` that the compiler of Go adds is no change, and a line break in a raw string is one.
#[test]
fn the_layout_is_no_change() {
    let file = |text: &str| format!("=== a.go\npackage a\n\n{text}");
    let equal = |old: &str, new: &str| Case::check((&file(old), &file(new)), "").0;
    assert!(equal("func f() { a(); b() }\n", "func f() {\n\ta()\n\tb()\n}\n"));
    assert!(equal("var x = f(a,\n\tb)\n", "var x = f(a, b)\n"));
    assert!(!equal("var x = `a\nb`\n", "var x = `a b`\n"));
    assert!(!equal("func f() {\n\ta()\n\tb()\n}\n", "func f() {\n\tb()\n\ta()\n}\n"));
}
