//! Each statement kind next to each other kind: an edit gives a statement the end that it needs.
//!
//! JavaScript with no `;` and Python have statements that end with a line, with a `;`, and with a
//! block. An edit that puts one in the place of an other one, or between two others, must keep
//! the end of each statement, and it must add none after a block.

use super::Case;

/// The statements of a language and the file around them: `{}` stands for the statements.
struct Kinds {
    path: &'static str,
    frame: (&'static str, &'static str),
    indent: &'static str,
    /// A statement that no other one is a part of.
    near: &'static str,
    statements: &'static [&'static str],
}

const SCRIPT: &[&str] = &[
    "f(1)",
    "f(2);",
    "function g(a) { return 1 }",
    "class A { m() { return 1 } }",
    "if (a) { b() }",
    "if (c) d()",
    "try { t() } catch { u() }",
    "const q = 1",
    "let r = { a: 1 };",
    "const s = () => {\n  v()\n}",
    "do { w() } while (x)",
    "{ k() }",
    "switch (y) { case 1: z() }",
    "h(1)\nh(2)",
];

const MODULE: &[&str] = &[
    "export const a = 1",
    "export function b() { return 1 }",
    "export default { c: 1 };",
    "import d from 'd'",
    "import { e } from 'e';",
    "type F = { a: 1 }",
    "interface G { a: 1 }",
    "enum H { A, B }",
    "declare const i: A",
    "namespace J { export const n = 1 }",
    "k(1)",
    "export type L = A",
];

const MEMBERS: &[&str] = &[
    "a() { return 1 }",
    "b = 1",
    "c = 2;",
    "static { d() }",
    "get e() { return 1 }",
    "f = () => { g() }",
    "abstract h(): A",
    "i(a: A): B;",
    "private readonly j: A",
    "constructor(private a: A) { super() }",
];

const PYTHON: &[&str] = &[
    "f(1)",
    "f(2);",
    "f(3); g(4)",
    "def g(a):\n    return 1",
    "def h(): pass",
    "class A:\n    x = 1",
    "if a:\n    b()",
    "try:\n    t()\nexcept E:\n    u()",
    "q = 1",
    "import i",
    "@d\ndef k():\n    pass",
    "with a as c:\n    w()",
    "match y:\n    case 1:\n        z()",
    "h(1)\nh(2)",
];

const KINDS: &[Kinds] = &[
    Kinds {
        path: "a.js",
        frame: ("", ""),
        indent: "",
        near: ";[n].n()",
        statements: SCRIPT,
    },
    Kinds {
        path: "a.js",
        frame: ("function z() {\n", "}\n"),
        indent: "  ",
        near: "n(0)",
        statements: SCRIPT,
    },
    Kinds {
        path: "a.ts",
        frame: ("", ""),
        indent: "",
        near: "n(0)",
        statements: MODULE,
    },
    Kinds {
        path: "a.ts",
        frame: ("abstract class Z {\n", "}\n"),
        indent: "  ",
        near: "n() {}",
        statements: MEMBERS,
    },
    Kinds {
        path: "a.py",
        frame: ("", ""),
        indent: "",
        near: "n(0)",
        statements: PYTHON,
    },
    Kinds {
        path: "a.py",
        frame: ("def z():\n", ""),
        indent: "    ",
        near: "n(0)",
        statements: PYTHON,
    },
];

impl Kinds {
    /// The file that holds some statements.
    fn file(&self, statements: &[&str]) -> String {
        let lines = statements.iter().flat_map(|statement| statement.lines());
        let body: String = lines.flat_map(|line| [self.indent, line, "\n"]).collect();
        format!("=== {}\n{}{body}{}", self.path, self.frame.0, self.frame.1)
    }

    /// Panics with each pair of two kinds for which the check does not accept the edit of `edit`:
    /// the old statements, the new statements, and the intent text.
    fn accept(edit: impl Fn(&Kinds, &str, &str) -> (Vec<String>, Vec<String>, String)) {
        let pairs = |all: &'static Kinds| {
            all.statements
                .iter()
                .flat_map(move |a| all.statements.iter().filter(move |b| a != *b).map(move |b| (all, *a, *b)))
        };
        let bad = KINDS.iter().flat_map(pairs).filter_map(|(all, a, b)| {
            let (old, new, intent) = edit(all, a, b);
            let file = |statements: &[String]| all.file(&statements.iter().map(String::as_str).collect::<Vec<_>>());
            let (accepted, report) = Case::check((&file(&old), &file(&new)), &intent);
            (!accepted).then(|| format!("#### {intent}\n{}\n{report}", file(&old)))
        });
        let bad: Vec<String> = bad.collect();
        assert!(bad.is_empty(), "{} edits fail\n{}", bad.len(), bad.join("\n"));
    }
}

fn own(parts: &[&str]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

#[test]
fn a_statement_takes_the_place_of_each_other_kind() {
    Kinds::accept(|all, a, b| (own(&[a, all.near]), own(&[b, all.near]), format!("replace {{\n{a}\n}} => {{\n{b}\n}}")));
    Kinds::accept(|_, a, b| (own(&[a]), own(&[b]), format!("replace {{\n{a}\n}} => {{\n{b}\n}}")));
}

#[test]
fn a_new_statement_goes_after_and_before_each_other_kind() {
    Kinds::accept(|_, a, b| (own(&[a]), own(&[a, b]), format!("add {{\n{b}\n}}")));
    Kinds::accept(|all, a, b| (own(&[a, all.near]), own(&[b, a, all.near]), format!("add {{\n{b}\n}}")));
}

#[test]
fn a_statement_goes_away_next_to_each_other_kind() {
    Kinds::accept(|_, a, b| (own(&[a, b]), own(&[a]), format!("remove {{\n{b}\n}}")));
    Kinds::accept(|_, a, b| (own(&[b, a]), own(&[a]), format!("remove {{\n{b}\n}}")));
}

#[test]
fn a_statement_moves_over_each_other_kind() {
    Kinds::accept(|all, a, b| {
        (
            own(&[a, b, all.near]),
            own(&[b, a, all.near]),
            format!("move {{\n{a}\n}} to after {{\n{b}\n}}"),
        )
    });
    Kinds::accept(|_, a, b| (own(&[a, b]), own(&[b, a]), format!("move {{\n{b}\n}} to before {{\n{a}\n}}")));
}

/// Controls: an edit that leaves out or changes one statement is not accepted.
#[test]
fn a_wrong_statement_is_not_accepted_next_to_a_block() {
    let all = &KINDS[1];
    let (old, new) = (all.file(&["if (a) { b() }", "n(0)"]), all.file(&["f(1)", "n(0)"]));
    let accepted = |intent: &str| Case::check((&old, &new), intent).0;
    assert!(accepted("replace { if (a) { b() } } => { f(1) }"));
    assert!(!accepted("replace { if (a) { b() } } => { f(2) }"));
    assert!(!accepted("replace { if (a) { b() } } => { f(1); f(1) }"));
    assert!(!accepted("remove { if (a) { b() } }"));
    assert!(!accepted(""));
}
