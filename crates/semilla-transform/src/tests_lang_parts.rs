//! A new file whose parts are in more than one statement, and the place of an added node. An empty line
//! parts a comment from the code below it, so the comment belongs to no element.

use super::Case;

const CASES: &[Case] = &[
    Case {
        name: "a new file `c` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.c\n/*\n * One.\n */\n\n#include <stdio.h>\n\nint f(void) { return 1; }\n\n// Two\n// lines.\n\nint g(void) { return 1; }\n\n/* End. */\n",
        intent: "add file \"a.c\" file \"a.c\" { add fn g }",
    },
    Case {
        name: "a new file `rs` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.rs\n// One.\n// Two.\n\nuse b;\n\nfn f() {}\n\n// Three.\n\nfn g() {}\n// End.\n",
        intent: "add file \"a.rs\" file \"a.rs\" { add fn g }",
    },
    Case {
        name: "a new file `go` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.go\n// One.\n// Two.\n\npackage a\n\nfunc f() {}\n\n// Three.\n\nfunc g() {}\n",
        intent: "add file \"a.go\" file \"a.go\" { add fn g }",
    },
    Case {
        name: "a new file `ts` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.ts\n/** One.\n * Two. */\n\nimport { b } from 'b';\n\nfunction f() {}\n\n/** Three. */\n\n/** Four. */\nfunction g() {}\n",
        intent: "add file \"a.ts\" file \"a.ts\" { add fn g }",
    },
    Case {
        name: "a new file `py` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.py\n# One.\n# Two.\n\nimport b\n\ndef f():\n    pass\n\n# Three.\n\ndef g():\n    pass\n",
        intent: "add file \"a.py\" file \"a.py\" { add fn g }",
    },
    Case {
        name: "a new file `java` in two parts",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.java\n/*\n * One.\n */\n\npackage a;\n\nclass F {}\n\n// Two\n// lines.\n\nclass G {}\n",
        intent: "add file \"a.java\" file \"a.java\" { add class G }",
    },
    Case {
        name: "a run of statements takes the comments inside it",
        old: "=== b.rs\nfn x() {}\n",
        new: "=== b.rs\nfn x() {}\n=== a.c\n#include <a.h>\n\nint f(void) { return 1; }\n\n// The rest.\n\nint g(void) { return 2; }\nint h(void) { return 3; }\n",
        intent: "add file \"a.c\" file \"a.c\" { add { int f(void) { return 1; } … int g(void) { return 2; } } }",
    },
    Case {
        name: "a comment that goes into moved code",
        old: "=== a.ts\nconst h = 1\nexport const g = 2\n",
        new: "=== a.ts\nexport const g = 2\n=== b.ts\n// No imports here.\n\n// The first value.\nconst h = 1\n\nexport const k = 3\n",
        intent: "add file \"b.ts\" file \"a.ts\" { move { const h = 1 } to file \"b.ts\" { add comment \"// No imports here.\\n\\n// The first value.\" before { const h = 1 } } }",
    },
    Case {
        name: "a comment that goes into copied code",
        old: "=== a.c\n/* A. */\n\n/* B. */\n\nint f(void) { return 1; }\n",
        new: "=== a.c\n/* A. */\n\n/* B. */\n\nint f(void) { return 1; }\n=== b.c\n/* A. */\n\n/* B. */\n\nint f(void) { return 1; }\n",
        intent: "file \"a.c\" { copy fn f to f in file \"b.c\" { add comment \"/* A. */\\n\\n/* B. */\" before { int f(void) { … } } } } add file \"b.c\"",
    },
];

const PARTED: &[Case] = &[
    Case {
        name: "two nodes above a doc",
        old: "=== a.js\nvar a = 1\n\n/**\n * Exports.\n */\n\nmodule.exports = f\n",
        new: "=== a.js\nvar a = 1\nvar h = 3\nvar g = 4\n\n/**\n * Exports.\n */\n\nmodule.exports = f\n",
        intent: "add { var h = 3 } add { var g = 4 }",
    },
    Case {
        name: "the first node, above a doc",
        old: "=== a.js\n/**\n * Exports.\n */\n\nmodule.exports = f\n",
        new: "=== a.js\nvar g = 4\n\n/**\n * Exports.\n */\n\nmodule.exports = f\n",
        intent: "add { var g = 4 }",
    },
    Case {
        name: "a node below a doc",
        old: "=== a.js\nvar a = 1\n\n/**\n * Exports.\n */\n\nmodule.exports = f\n",
        new: "=== a.js\nvar a = 1\n\n/**\n * Exports.\n */\n\nvar g = 4\n\nmodule.exports = f\n",
        intent: "add { var g = 4 }",
    },
    Case {
        name: "a node next to one of two methods with one name",
        old: "=== a.js\ncreate({\n  set: (a) => a\n})\nother({\n  set: (a, b) => b\n})\n",
        new: "=== a.js\ncreate({\n  set: (a) => a,\n  has: (a) => 1\n})\nother({\n  set: (a, b) => b\n})\n",
        intent: "add { has: (a) => 1 }",
    },
    Case {
        name: "a comment and a node after one of two items with one name",
        old: "=== a.hpp\ntemplate<typename T>\nT& get(V& v) { return a(v); }\n\ntemplate<typename T>\nT&& get(V&& v) { return b(v); }\n",
        new: "=== a.hpp\ntemplate<typename T>\nT& get(V& v) { return a(v); }\n\ntemplate<typename T>\nT&& get(V&& v) { return b(v); }\n\n// New.\n\nint k;\n",
        intent: "add comment \"// New.\" after { template<…> T&& get(V&& v) … } add { int k; } after { template<…> T&& get(V&& v) … }",
    },
    Case {
        name: "a comment and a node before one item",
        old: "=== a.c\nint a;\n\nint f(void) { return 1; }\n",
        new: "=== a.c\nint a;\n\nint k;\n\n// New.\nint f(void) { return 1; }\n",
        intent: "add comment \"// New.\" before { int f(void) { … } } add { int k; } before { int f(void) { … } }",
    },
    Case {
        name: "two nodes above a comment",
        old: "=== a.go\npackage a\n\nvar a = 1\n\n// The rest.\n\nfunc f() {}\n",
        new: "=== a.go\npackage a\n\nvar a = 1\nvar b = 2\nvar c = 3\n\n// The rest.\n\nfunc f() {}\n",
        intent: "add { var b = 2 } add { var c = 3 }",
    },
    Case {
        name: "two nodes above a comment in Rust",
        old: "=== a.rs\nconst A: u8 = 1;\n\n// The rest.\n\nfn f() {}\n",
        new: "=== a.rs\nconst A: u8 = 1;\nconst B: u8 = 2;\nconst C: u8 = 3;\n\n// The rest.\n\nfn f() {}\n",
        intent: "add const B add const C",
    },
];

/// The new tree says on which side of a comment an added node goes, when an empty line parts the
/// comment from the nodes. A neighbor with the name of an other one has the same code.
#[test]
fn an_added_node_goes_to_its_place_next_to_a_comment_or_an_equal_name() {
    Case::accept(PARTED);
}

#[test]
fn a_new_file_in_parts_keeps_the_comments_between_its_elements() {
    Case::accept(CASES);
}
