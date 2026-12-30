//! Each kind of statement on Python code.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "semicolon before a block",
        old: "=== a.py\ndef f():\n    if a:\n        b()\n",
        new: "=== a.py\ndef f():\n    g(2);\n    if a:\n        b()\n",
        intent: "add { g(2); }",
    },
    Case {
        name: "add equal statement",
        old: "=== a.py\ndef f():\n    g(1)\n",
        new: "=== a.py\ndef f():\n    g(1)\ng(1)\n",
        intent: "add { g(1) }",
    },
    Case {
        name: "replace",
        old: "=== a.py\ndef f(x):\n    return g(x, 1)\n",
        new: "=== a.py\ndef f(x):\n    return g(x, 2)\n",
        intent: "replace { g(x, 1) } => { g(x, 2) }",
    },
    Case {
        name: "rewrite",
        old: "=== a.py\ndef f(x):\n    a(x).unwrap()\n    return b(x).unwrap()\n",
        new: "=== a.py\ndef f(x):\n    a(x)\n    return b(x)\n",
        intent: "rewrite { $a.unwrap() } => { $a }",
    },
    Case {
        name: "rewrite except",
        old: "=== a.py\ndef f():\n    g(1)\ndef h():\n    g(1)\n",
        new: "=== a.py\ndef f():\n    g(2)\ndef h():\n    g(1)\n",
        intent: "rewrite { g(1) } => { g(2) } except in fn h",
    },
    Case {
        name: "add fn",
        old: "=== a.py\ndef f():\n    pass\n",
        new: "=== a.py\ndef f():\n    pass\n\n\ndef g():\n    return 1\n",
        intent: "add fn g",
    },
    Case {
        name: "add fn between",
        old: "=== a.py\ndef f():\n    pass\n\ndef h():\n    pass\n",
        new: "=== a.py\ndef f():\n    pass\n\n@cached\ndef g(a, *b, c=1, **d) -> int:\n    # Why.\n    return 1\n\ndef h():\n    pass\n",
        intent: "add fn g after { def f … }",
    },
    Case {
        name: "add class",
        old: "=== a.py\nimport os\n",
        new: "=== a.py\nimport os\n\nclass A(B):\n    \"\"\"Doc.\"\"\"\n\n    x: int = 1\n\n    def f(self):\n        pass\n",
        intent: "add class A",
    },
    Case {
        name: "add method",
        old: "=== a.py\nclass A:\n    def f(self):\n        pass\n",
        new: "=== a.py\nclass A:\n    def f(self):\n        pass\n\n    async def g(self):\n        await self.f()\n",
        intent: "in class A { add fn g }",
    },
    Case {
        name: "remove fn",
        old: "=== a.py\ndef f():\n    pass\n\ndef g():\n    pass\n",
        new: "=== a.py\ndef g():\n    pass\n",
        intent: "remove fn f",
    },
    Case {
        name: "remove class",
        old: "=== a.py\nclass A:\n    pass\n\nclass B:\n    pass\n",
        new: "=== a.py\nclass B:\n    pass\n",
        intent: "remove class A",
    },
    Case {
        name: "remove statement",
        old: "=== a.py\ndef f():\n    a()\n    b()\n    c()\n",
        new: "=== a.py\ndef f():\n    a()\n    c()\n",
        intent: "remove { b() }",
    },
    Case {
        name: "remove last statement",
        old: "=== a.py\ndef f():\n    a()\n    b()\n",
        new: "=== a.py\ndef f():\n    a()\n",
        intent: "remove { b() }",
    },
    Case {
        name: "replace fn",
        old: "=== a.py\ndef f():\n    return 1\n",
        new: "=== a.py\ndef f():\n    for x in y:\n        print(x)\n    raise Z\n",
        intent: "replace fn f",
    },
    Case {
        name: "block to statement",
        old: "=== a.py\ndef f():\n    if x:\n        a()\n    b()\n",
        new: "=== a.py\ndef f():\n    c()\n    b()\n",
        intent: "replace { if x: a() } => { c() }",
    },
    Case {
        name: "wrap",
        old: "=== a.py\ndef f():\n    a()\n    b()\n",
        new: "=== a.py\ndef f():\n    if x:\n        a()\n    b()\n",
        intent: "wrap { a() } => { if x: … }",
    },
    Case {
        name: "wrap two",
        old: "=== a.py\ndef f():\n    a()\n    b()\n",
        new: "=== a.py\ndef f():\n    with x as y:\n        a()\n        b()\n",
        intent: "wrap { a()\n b() } => { with x as y: … }",
    },
    Case {
        name: "wrap try",
        old: "=== a.py\ndef f():\n    a()\n    b()\n",
        new: "=== a.py\ndef f():\n    try:\n        a()\n    except E as e:\n        log(e)\n    b()\n",
        intent: "wrap { a() } => { try:\n    …\nexcept E as e:\n    log(e)\n}",
    },
    Case {
        name: "unwrap",
        old: "=== a.py\ndef f():\n    if x:\n        a()\n        b()\n    c()\n",
        new: "=== a.py\ndef f():\n    a()\n    b()\n    c()\n",
        intent: "replace { if x: $..s } => { $..s }",
    },
    Case {
        name: "change condition",
        old: "=== a.py\ndef f():\n    if x:\n        a()\n        b()\n    c()\n",
        new: "=== a.py\ndef f():\n    if not x:\n        a()\n        b()\n    c()\n",
        intent: "replace { if x: $..s } => { if not x: $..s }",
    },
    Case {
        name: "add else",
        old: "=== a.py\ndef f():\n    if x:\n        a()\n    c()\n",
        new: "=== a.py\ndef f():\n    if x:\n        a()\n    else:\n        b()\n    c()\n",
        intent: "replace { if x: $..s } => { if x:\n    $..s\nelse:\n    b()\n}",
    },
    Case {
        name: "move fn",
        old: "=== a.py\ndef f():\n    pass\n\ndef g():\n    pass\n",
        new: "=== a.py\ndef g():\n    pass\n\ndef f():\n    pass\n",
        intent: "move { def f … } to after { def g … }",
    },
    Case {
        name: "move statement",
        old: "=== a.py\ndef f():\n    a()\n    b()\n    c()\n",
        new: "=== a.py\ndef f():\n    b()\n    c()\n    a()\n",
        intent: "move { a() } to after { c() }",
    },
    Case {
        name: "move to file",
        old: "=== a.py\ndef f(x):\n    return x + 1\n\ndef g():\n    pass\n=== b.py\nimport os\n",
        new: "=== a.py\ndef g():\n    pass\n=== b.py\nimport os\n\ndef f(x):\n    return x + 1\n",
        intent: "file \"a.py\" { move { def f … } to file \"b.py\" }",
    },
    Case {
        name: "move to new file",
        old: "=== a.py\ndef f(x):\n    return x + 1\n\ndef g():\n    pass\n",
        new: "=== a.py\ndef g():\n    pass\n=== b.py\nimport os\n\ndef f(x):\n    return x + 1\n",
        intent: "file \"a.py\" { move { def f … } to file \"b.py\" } add file \"b.py\"",
    },
    Case {
        name: "move method to class",
        old: "=== a.py\nclass A:\n    def f(self):\n        return 1\n\n    def g(self):\n        return 2\n\nclass B:\n    x = 1\n",
        new: "=== a.py\nclass A:\n    def g(self):\n        return 2\n\nclass B:\n    x = 1\n\n    def f(self):\n        return 1\n",
        intent: "move { def f … } to after { x = 1 }",
    },
    Case {
        name: "copy",
        old: "=== a.py\ndef f(x):\n    a(x)\n    b(x)\n    return 1\n",
        new: "=== a.py\ndef f(x):\n    a(x)\n    b(x)\n    return 1\n\ndef g(x):\n    a(x)\n    b(x)\n    return 2\n",
        intent: "copy fn f to g { replace { 1 } => { 2 } }",
    },
    Case {
        name: "extract",
        old: "=== a.py\ndef f(x):\n    s = 0\n    for y in x:\n        s += y\n    return s\n",
        new: "=== a.py\ndef f(x):\n    return total(x)\n\ndef total(x):\n    s = 0\n    for y in x:\n        s += y\n    return s\n",
        intent: "move { s = 0 … return s } => { return total(x) } to fn total",
    },
    Case {
        name: "inline fn",
        old: "=== a.py\ndef f(x):\n    a(x)\n    b(x)\n\ndef g(x):\n    f(x)\n    c()\n",
        new: "=== a.py\ndef g(x):\n    a(x)\n    b(x)\n    c()\n",
        intent: "inline fn f into { f(x) }",
    },
    Case {
        name: "inline let",
        old: "=== a.py\ndef f(x):\n    a = g(x)\n    return h(a)\n",
        new: "=== a.py\ndef f(x):\n    return h(g(x))\n",
        intent: "inline let a",
    },
    Case {
        name: "extract let",
        old: "=== a.py\ndef f(x):\n    return h(g(x))\n",
        new: "=== a.py\ndef f(x):\n    a = g(x)\n    return h(a)\n",
        intent: "move { g(x) } => { a } to let a",
    },
    Case {
        name: "rename",
        old: "=== a.py\ndef f(x):\n    return f(x)\n",
        new: "=== a.py\ndef g(x):\n    return g(x)\n",
        intent: "rename f => g",
    },
    Case {
        name: "rename fn",
        old: "=== a.py\ndef f(x):\n    return f(x)\n",
        new: "=== a.py\ndef g(x):\n    return g(x)\n",
        intent: "rename fn f => g",
    },
    Case {
        name: "rename fn next to a module of the same name",
        old: "=== a.py\nfrom b._f import _f\nfrom ._f import g\nfrom _f import h\n\n_f(g, h)\n=== b/_f.py\ndef _f(x):\n    return x\n",
        new: "=== a.py\nfrom b._f import f\nfrom ._f import g\nfrom _f import h\n\nf(g, h)\n=== b/_f.py\ndef f(x):\n    return x\n",
        intent: "rename fn _f => f",
    },
    Case {
        name: "rename mod in the path of an import",
        old: "=== a.py\nfrom b.f import g\nfrom .f import i\nfrom b import f\n\ni.f(g)\n=== b/f.py\ndef g(x):\n    return x\n",
        new: "=== a.py\nfrom b.h import g\nfrom .h import i\nfrom b import h\n\ni.f(g)\n=== b/h.py\ndef g(x):\n    return x\n",
        intent: "rename mod f => h file \"b/f.py\" => \"b/h.py\"",
    },
    Case {
        name: "rename local",
        old: "=== a.py\ndef f(x):\n    v = 1\n    return v\n",
        new: "=== a.py\ndef f(x):\n    w = 1\n    return w\n",
        intent: "rename local v => w",
    },
    Case {
        name: "rename class",
        old: "=== a.py\nclass A:\n    pass\n\nx = A()\n",
        new: "=== a.py\nclass B:\n    pass\n\nx = B()\n",
        intent: "rename class A => B",
    },
    Case {
        name: "rename field",
        old: "=== a.py\nclass A:\n    n: int\n\n    def f(self):\n        return self.n\n",
        new: "=== a.py\nclass A:\n    m: int\n\n    def f(self):\n        return self.m\n",
        intent: "rename field n => m",
    },
    Case {
        name: "text",
        old: "=== a.py\n# It has 20 bits.\nx = \"20 bits\"\n",
        new: "=== a.py\n# It has 26 bits.\nx = \"26 bits\"\n",
        intent: "text \"20 bits\" => \"26 bits\"",
    },
    Case {
        name: "comment",
        old: "=== a.py\n# One.\nx = 1\n",
        new: "=== a.py\n# Two.\nx = 1\n",
        intent: "comment \"One\" => \"# Two.\"",
    },
    Case {
        name: "add comment",
        old: "=== a.py\nx = 1\ny = 2\n",
        new: "=== a.py\nx = 1\n# Why.\ny = 2\n",
        intent: "add comment \"# Why.\" before { y = 2 }",
    },
    Case {
        name: "remove comment",
        old: "=== a.py\nx = 1\n# Why.\ny = 2\n",
        new: "=== a.py\nx = 1\ny = 2\n",
        intent: "comment \"Why\" => \"\"",
    },
    Case {
        name: "move comment",
        old: "=== a.py\n# Why.\nx = 1\ny = 2\n",
        new: "=== a.py\nx = 1\n# Why.\ny = 2\n",
        intent: "move comment \"Why\" to before { y = 2 }",
    },
    Case {
        name: "doc fn",
        old: "=== a.py\ndef f():\n    \"\"\"One.\"\"\"\n    return 1\n",
        new: "=== a.py\ndef f():\n    \"\"\"Two.\n\n    More.\n    \"\"\"\n    return 1\n",
        intent: "doc fn f",
    },
    Case {
        name: "doc class",
        old: "=== a.py\nclass A:\n    x = 1\n",
        new: "=== a.py\nclass A:\n    \"\"\"Two.\"\"\"\n\n    x = 1\n",
        intent: "doc class A",
    },
    Case {
        name: "doc file",
        old: "=== a.py\n\"\"\"One.\"\"\"\nx = 1\n",
        new: "=== a.py\n\"\"\"Two.\"\"\"\nx = 1\n",
        intent: "doc file \"a.py\"",
    },
    Case {
        name: "add parameter",
        old: "=== a.py\ndef f(a):\n    pass\n",
        new: "=== a.py\ndef f(a, b=1):\n    pass\n",
        intent: "add { b=1 }",
    },
    Case {
        name: "add argument",
        old: "=== a.py\nf(a, c)\n",
        new: "=== a.py\nf(a, b=2, c)\n",
        intent: "add { b=2 } after { a }",
    },
    Case {
        name: "add field",
        old: "=== a.py\nclass A:\n    a: int\n    b: str = 'x'\n",
        new: "=== a.py\nclass A:\n    a: int\n    c: int\n    b: str = 'x'\n",
        intent: "in class A { add { c: int } }",
    },
    Case {
        name: "remove field",
        old: "=== a.py\nclass A:\n    a: int\n    c: int\n    b: str = 'x'\n",
        new: "=== a.py\nclass A:\n    a: int\n    b: str = 'x'\n",
        intent: "remove field c in class A",
    },
    Case {
        name: "add decorator",
        old: "=== a.py\ndef f():\n    pass\n",
        new: "=== a.py\n@cache\ndef f():\n    pass\n",
        intent: "add { @cache } before { def f … }",
    },
    Case {
        name: "remove decorator",
        old: "=== a.py\n@cache\n@other\ndef f():\n    pass\n",
        new: "=== a.py\n@other\ndef f():\n    pass\n",
        intent: "remove { @cache }",
    },
    Case {
        name: "import name",
        old: "=== a.py\nfrom a import b, c\n",
        new: "=== a.py\nfrom a import b, c, d\n",
        intent: "add { d } after { c }",
    },
    Case {
        name: "import name in use",
        old: "=== a.py\nfrom a import b, c\nfrom e import c\n",
        new: "=== a.py\nfrom a import b\nfrom e import c\n",
        intent: "in use a { remove { c } }",
    },
    Case {
        name: "import by text",
        old: "=== a.py\nfrom .a import b, c\n",
        new: "=== a.py\nfrom .a import c\n",
        intent: "in use { from .a import b } { remove { b } }",
    },
    Case {
        name: "add import",
        old: "=== a.py\nimport os\n\nx = 1\n",
        new: "=== a.py\nimport os\nimport sys\n\nx = 1\n",
        intent: "add { import sys }",
    },
    Case {
        name: "add base",
        old: "=== a.py\nclass A(B):\n    pass\n",
        new: "=== a.py\nclass A(B, C):\n    pass\n",
        intent: "add { C } after { B }",
    },
    Case {
        name: "dict entry",
        old: "=== a.py\nx = {'a': 1, 'b': 2}\n",
        new: "=== a.py\nx = {'a': 1, 'c': 3, 'b': 2}\n",
        intent: "add { 'c': 3 } after { 'a': 1 }",
    },
    Case {
        name: "add case",
        old: "=== a.py\ndef f(x):\n    match x:\n        case 1:\n            a()\n        case _:\n            b()\n",
        new: "=== a.py\ndef f(x):\n    match x:\n        case 1:\n            a()\n        case [y, z]:\n            c(y)\n        case _:\n            b()\n",
        intent: "add { case [y, z]: c(y) }",
    },
    Case {
        name: "in arm",
        old: "=== a.py\ndef f(x):\n    match x:\n        case 1:\n            a(1)\n        case _:\n            a(1)\n",
        new: "=== a.py\ndef f(x):\n    match x:\n        case 1:\n            a(2)\n        case _:\n            a(1)\n",
        intent: "in arm { 1 } { replace { a(1) } => { a(2) } }",
    },
    Case {
        name: "in let",
        old: "=== a.py\ndef f():\n    x = g(1)\n    y = g(1)\n",
        new: "=== a.py\ndef f():\n    x = g(2)\n    y = g(1)\n",
        intent: "in let x { replace { 1 } => { 2 } }",
    },
    Case {
        name: "in stmt",
        old: "=== a.py\ndef f():\n    x.a(g(1))\n    y.a(g(1))\n",
        new: "=== a.py\ndef f():\n    x.a(g(2))\n    y.a(g(1))\n",
        intent: "in stmt { x.a(…) } { replace { 1 } => { 2 } }",
    },
    Case {
        name: "move into hole",
        old: "=== a.py\ndef f():\n    a(x + 1)\n",
        new: "=== a.py\ndef f():\n    p = b(x + 1)\n    a(p)\n",
        intent: "replace { a(x + 1) } => { p = b($e)\na(p) } { move { x + 1 } to $e }",
    },
    Case {
        name: "f-string value",
        old: "=== a.py\nx = f\"a {b(1)} c\"\n",
        new: "=== a.py\nx = f\"a {b(2)} c\"\n",
        intent: "replace { 1 } => { 2 }",
    },
    Case {
        name: "add file",
        old: "=== a.py\nx = 1\n",
        new: "=== a.py\nx = 1\n=== b.py\ndef f():\n    if x:\n        y()\n",
        intent: "add file \"b.py\"",
    },
    Case {
        name: "remove file",
        old: "=== a.py\nx = 1\n=== b.py\ndef f():\n    pass\n",
        new: "=== a.py\nx = 1\n",
        intent: "remove file \"b.py\"",
    },
    Case {
        name: "move file",
        old: "=== a.py\nx = 1\ny = 2\n",
        new: "=== b.py\nx = 1\ny = 3\n",
        intent: "file \"a.py\" => \"b.py\" { replace { 2 } => { 3 } }",
    },
    Case {
        name: "global const",
        old: "=== a.py\nLIMIT = 3\n",
        new: "=== a.py\nLIMIT = 4\n",
        intent: "in const LIMIT { replace { 3 } => { 4 } }",
    },
    Case {
        name: "add const",
        old: "=== a.py\nLIMIT = 3\n",
        new: "=== a.py\nLIMIT = 3\nMORE = 4\n",
        intent: "add const MORE",
    },
    Case {
        name: "comprehension",
        old: "=== a.py\nx = [a for a in b]\n",
        new: "=== a.py\nx = [a for a in b if a]\n",
        intent: "replace { [a for a in b] } => { [a for a in b if a] }",
    },
    Case {
        name: "layout",
        old: "=== a.py\nx = f(a, b)\nif x: y()\n",
        new: "=== a.py\nx = f(\n    a,\n    b,\n)\nif x:\n    y()\n",
        intent: "",
    },
];

#[test]
fn the_check_accepts_each_statement_on_python() {
    Case::accept(CASES);
}

#[test]
fn no_wrong_file_on_python_is_accepted_and_no_answer_shows_a_mark() {
    Case::refuse(CASES);
}

#[test]
fn refine_writes_a_file_that_the_check_accepts_on_python() {
    Case::refine(CASES);
}
